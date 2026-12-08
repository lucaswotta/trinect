//! A command run on its own channel, apart from any terminal.

use std::hash::{BuildHasher, RandomState};
use std::sync::{Arc, Mutex};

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
    /// `sudo` the command starts gets a prompt of its own through
    /// `SUDO_PROMPT`, a random marker that
    /// no output of the command can imitate, and the password goes only to
    /// that marker; a second prompt means it was refused, and the channel is
    /// closed instead of answering again. The channel then has a PTY so sudo
    /// can ask, with echo off so the password never shows in the output.
    pub async fn exec(&self, command: &str, sudo_password: Option<&str>) -> Result<Exec, Error> {
        self.exec_into(command, sudo_password, &ExecOutput::default()).await
    }

    /// `exec`, writing the output into `output` as it comes, so a caller
    /// that drops the future at its timeout still has what arrived.
    pub async fn exec_into(
        &self,
        command: &str,
        sudo_password: Option<&str>,
        output: &ExecOutput,
    ) -> Result<Exec, Error> {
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
        Ok(output.exec(code))
    }
}

/// The output of a running command, shared with whoever waits on it.
#[derive(Clone, Default)]
pub struct ExecOutput(Arc<Mutex<Output>>);

impl ExecOutput {
    pub fn push(&self, data: &[u8]) {
        self.lock().push(data);
    }

    /// What came so far, as `exec` would give it with `code`.
    pub fn exec(&self, code: Option<u32>) -> Exec {
        let mut output = self.lock();
        output.trim();
        Exec { code, output: output.bytes.clone(), cut: output.cut }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Output> {
        self.0.lock().expect("exec output lock poisoned")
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
}

/// A prompt for sudo that cannot be guessed: letters, digits, `-` and `:`
/// only, so it needs no quoting inside or outside the quotes of a command.
fn marker() -> String {
    // `RandomState` is seeded from the system's random source.
    format!("TRINECT-SUDO-{:016x}:", RandomState::new().hash_one(std::process::id()))
}

/// `command` behind an export of `SUDO_PROMPT`, which every sudo it starts
/// uses in place of PAM's usual "Password:", also inside `sh -c`. The
/// command itself is left as typed: rewriting each `sudo` would also touch
/// the ones that are arguments or quoted text, as in `grep sudo log`. A PAM
/// module with a prompt of its own gets no answer and the command times out.
/// `export X=Y;` is understood by sh, bash, zsh and fish.
fn with_prompt(command: &str, marker: &str) -> String {
    format!("export SUDO_PROMPT={marker}; {command}")
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_is_left_as_typed() {
        let m = "TRINECT-SUDO-1:";
        for command in ["sudo grep sudo /var/log/auth.log", "echo \"sudo apt\"", "sh -c 'sudo id'"] {
            assert_eq!(with_prompt(command, m), format!("export SUDO_PROMPT={m}; {command}"));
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
        let output = ExecOutput::default();
        for _ in 0..5 {
            output.push(&[b'a'; OUTPUT_LIMIT]);
        }
        output.push(b"fim");
        let exec = output.exec(Some(0));
        assert_eq!(exec.output.len(), OUTPUT_LIMIT);
        assert!(exec.output.ends_with(b"afim"));
        assert_eq!(exec.cut, 4 * OUTPUT_LIMIT + 3);
    }
}
