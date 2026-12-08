//! A command run on its own channel, apart from any terminal.

use std::hash::{BuildHasher, RandomState};

use russh::{ChannelMsg, Pty};

use crate::{Connection, Error};

/// The output a command keeps: its last bytes. A `journalctl` or a `yes`
/// would otherwise grow until the timeout and slow the window that shows it.
pub const OUTPUT_LIMIT: usize = 256 * 1024;

/// What a command left: its exit status, when the server sent one, and the
/// last `OUTPUT_LIMIT` bytes of output and errors as they came, after the
/// `cut` bytes that did not fit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exec {
    pub code: Option<u32>,
    pub output: Vec<u8>,
    pub cut: usize,
}

impl Connection {
    /// Runs `command` and waits for it to end. With `sudo_password`, every
    /// `sudo` of the command gets a prompt of its own, a random marker that
    /// no output of the command can imitate, and the password goes only to
    /// that marker; a second prompt means it was refused, and the channel is
    /// closed instead of answering again. The channel then has a PTY so sudo
    /// can ask, with echo off so the password never shows in the output.
    pub async fn exec(&self, command: &str, sudo_password: Option<&str>) -> Result<Exec, Error> {
        let mut channel = self.handle.channel_open_session().await?;
        let marker = sudo_password.map(|_| marker());
        let command = match &marker {
            Some(marker) => with_prompt(command, marker),
            None => command.to_string(),
        };
        if sudo_password.is_some() {
            channel.request_pty(false, "dumb", 200, 24, 0, 0, &[(Pty::ECHO, 0)]).await?;
        }
        channel.exec(true, command).await?;
        let mut output = Output::default();
        let mut code = None;
        let mut asked = 0;
        // Output not yet written, as it may hold the start of a marker.
        let mut pending: Vec<u8> = Vec::new();
        while let Some(message) = channel.wait().await {
            match message {
                ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                    let (Some(password), Some(marker)) = (sudo_password, &marker) else {
                        output.push(&data);
                        continue;
                    };
                    pending.extend_from_slice(&data);
                    let mut refused = false;
                    while let Some(at) = find(&pending, marker.as_bytes()) {
                        output.push(&pending[..at]);
                        pending.drain(..at + marker.len());
                        asked += 1;
                        if asked > 1 {
                            refused = true;
                            break;
                        }
                        channel.data(format!("{password}\n").as_bytes()).await?;
                    }
                    if refused {
                        channel.close().await?;
                        break;
                    }
                    let safe = pending.len().saturating_sub(marker.len() - 1);
                    output.push(&pending[..safe]);
                    pending.drain(..safe);
                }
                ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
                ChannelMsg::Failure => return Err(Error::Refused("exec".to_string())),
                _ => {}
            }
        }
        output.push(&pending);
        Ok(output.into_exec(code))
    }
}

#[derive(Default)]
struct Output {
    bytes: Vec<u8>,
    cut: usize,
}

impl Output {
    fn push(&mut self, data: &[u8]) {
        self.bytes.extend_from_slice(data);
        // Drains only once the buffer doubles, so each byte moves once.
        if self.bytes.len() > 2 * OUTPUT_LIMIT {
            self.trim();
        }
    }

    fn trim(&mut self) {
        let extra = self.bytes.len().saturating_sub(OUTPUT_LIMIT);
        self.bytes.drain(..extra);
        self.cut += extra;
    }

    fn into_exec(mut self, code: Option<u32>) -> Exec {
        self.trim();
        Exec { code, output: self.bytes, cut: self.cut }
    }
}

/// A prompt for sudo that cannot be guessed: letters, digits, `-` and `:`
/// only, so it needs no quoting inside or outside the quotes of a command.
fn marker() -> String {
    // `RandomState` is seeded from the system's random source.
    format!("TRINECT-SUDO-{:016x}:", RandomState::new().hash_one(std::process::id()))
}

fn separates(c: char) -> bool {
    c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | '\'' | '"' | '`')
}

/// `command` with `-p <marker>` after each `sudo` that starts a word, also
/// inside quotes as in `sh -c 'sudo id'`, and is followed by a space.
/// sudo uses that prompt in place of PAM's usual "Password:"; a PAM module
/// with a prompt of its own gets no answer and the command times out.
fn with_prompt(command: &str, marker: &str) -> String {
    let mut rewritten = String::with_capacity(command.len());
    let mut copied = 0;
    for (start, _) in command.char_indices() {
        let at_word = start == 0 || command[..start].chars().next_back().is_some_and(separates);
        let after = start + "sudo".len();
        if at_word
            && command[start..].starts_with("sudo")
            && command[after..].starts_with(char::is_whitespace)
        {
            rewritten.push_str(&command[copied..after]);
            rewritten.push_str(" -p ");
            rewritten.push_str(marker);
            copied = after;
        }
    }
    rewritten.push_str(&command[copied..]);
    rewritten
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_sudo_gets_the_marker_as_its_prompt() {
        let m = "TRINECT-SUDO-1:";
        assert_eq!(with_prompt("sudo apt update", m), "sudo -p TRINECT-SUDO-1: apt update");
        assert_eq!(
            with_prompt("cd /; sudo -n true && sh -c 'sudo id'", m),
            "cd /; sudo -p TRINECT-SUDO-1: -n true && sh -c 'sudo -p TRINECT-SUDO-1: id'"
        );
        for untouched in ["visudo -c", "sudo", "echo pseudo x", "sudoedit /etc/hosts"] {
            assert_eq!(with_prompt(untouched, m), untouched);
        }
    }

    #[test]
    fn the_marker_changes_and_needs_no_quoting() {
        let (a, b) = (marker(), marker());
        assert_ne!(a, b);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == ':'), "{a}");
    }

    #[test]
    fn the_output_keeps_its_last_bytes() {
        let mut output = Output::default();
        for _ in 0..5 {
            output.push(&[b'a'; OUTPUT_LIMIT]);
        }
        output.push(b"fim");
        let exec = output.into_exec(Some(0));
        assert_eq!(exec.output.len(), OUTPUT_LIMIT);
        assert!(exec.output.ends_with(b"afim"));
        assert_eq!(exec.cut, 4 * OUTPUT_LIMIT + 3);
    }
}
