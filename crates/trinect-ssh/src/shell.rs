//! Interactive shells on a PTY channel of a [`Connection`].

use std::sync::Arc;

use russh::client::Msg;
use russh::{ChannelMsg, ChannelReadHalf, ChannelWriteHalf, Pty};

use crate::{Connection, Error};

/// Terminal size in character cells and in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PtySize {
    pub cols: u32,
    pub rows: u32,
    pub width: u32,
    pub height: u32,
}

/// Backspace sends DEL, as in xterm and the Linux console; UTF-8 input lets
/// the line editor erase a multibyte character in one step.
const MODES: &[(Pty, u32)] = &[(Pty::VERASE, 0x7f), (Pty::IUTF8, 1)];

impl Connection {
    /// Opens a session channel with a PTY of type `term` and starts the
    /// user's login shell in it, with the variables of `env` the server
    /// accepts (OpenSSH takes `LANG` and `LC_*` by default).
    pub async fn shell(
        &self,
        term: &str,
        size: PtySize,
        env: &[(&str, &str)],
    ) -> Result<(ShellReader, ShellWriter), Error> {
        let channel = self.handle.channel_open_session().await?;
        let (reader, writer) = channel.split();
        let mut reader = ShellReader { reader, early: Vec::new(), exit_status: None };
        for (name, value) in env {
            // No reply: a refused variable is not a reason to fail.
            writer.set_env(false, *name, *value).await?;
        }
        writer.request_pty(true, term, size.cols, size.rows, size.width, size.height, MODES).await?;
        reader.expect_success("PTY").await?;
        writer.request_shell(true).await?;
        reader.expect_success("shell").await?;
        Ok((reader, ShellWriter(Arc::new(writer))))
    }
}

/// Output of the shell.
pub struct ShellReader {
    reader: ChannelReadHalf,
    /// Output that came before the server answered a request.
    early: Vec<u8>,
    exit_status: Option<u32>,
}

impl ShellReader {
    async fn expect_success(&mut self, what: &str) -> Result<(), Error> {
        loop {
            match self.reader.wait().await {
                Some(ChannelMsg::Success) => return Ok(()),
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                    self.early.extend_from_slice(&data);
                }
                Some(ChannelMsg::Failure | ChannelMsg::Close) | None => {
                    return Err(Error::Refused(what.to_string()));
                }
                Some(_) => {}
            }
        }
    }

    /// The next output bytes, stdout and stderr together as a terminal shows
    /// them; `None` once the channel closes.
    pub async fn read(&mut self) -> Option<Vec<u8>> {
        if !self.early.is_empty() {
            return Some(std::mem::take(&mut self.early));
        }
        loop {
            match self.reader.wait().await? {
                ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                    return Some(data.to_vec());
                }
                ChannelMsg::ExitStatus { exit_status } => self.exit_status = Some(exit_status),
                ChannelMsg::Close => return None,
                _ => {}
            }
        }
    }

    /// The shell's exit code, once the server sent it.
    pub fn exit_status(&self) -> Option<u32> {
        self.exit_status
    }
}

/// Input side of the shell; clones write to the same channel.
#[derive(Clone)]
pub struct ShellWriter(Arc<ChannelWriteHalf<Msg>>);

impl ShellWriter {
    pub async fn write(&self, bytes: &[u8]) -> Result<(), Error> {
        Ok(self.0.data_bytes(bytes.to_vec()).await?)
    }

    /// Sends `window-change`, which the server turns into SIGWINCH.
    pub async fn resize(&self, size: PtySize) -> Result<(), Error> {
        Ok(self.0.window_change(size.cols, size.rows, size.width, size.height).await?)
    }

    pub async fn close(&self) -> Result<(), Error> {
        Ok(self.0.close().await?)
    }
}
