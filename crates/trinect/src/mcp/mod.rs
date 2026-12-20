//! MCP: an AI client opens and works the machines of the catalog through
//! the window already open, which shows everything it does.
//!
//! `trinect mcp` is the MCP server the client starts, speaking JSON-RPC on
//! its standard input and output (`server`). It holds no session: each
//! tool call goes to the window over a local channel of the user
//! (`channel`), which the window opens only while MCP is on in its
//! settings. The window runs the tools (`tools`) and answers.
//!
//! Passwords, keys and the vault stay in the window: no answer carries
//! them, only what the tool did.

mod app;
pub mod channel;
mod files;
mod screen;
pub mod server;
pub mod tools;

pub(crate) use app::{Ask, OpenWait, TextWait};
pub(crate) use screen::{Grant as ScreenGrant, Task};

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt};

/// The longest line either side reads: a screen capture in base64 fits,
/// and a peer that sends more is cut off.
pub const MAX_LINE: usize = 16 * 1024 * 1024;

/// Reads one line of up to `MAX_LINE` bytes, the newline left out; `None`
/// at the end of the stream.
pub async fn read_line(reader: &mut (impl AsyncBufRead + Unpin)) -> std::io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    let read = reader.take(MAX_LINE as u64 + 1).read_until(b'\n', &mut line).await?;
    if read == 0 {
        return Ok(None);
    }
    if line.last() == Some(&b'\n') {
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
    } else if line.len() > MAX_LINE {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(Some(line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lines_come_without_their_ending() {
        let mut input: &[u8] = b"{\"a\":1}\r\n{\"b\":2}\nlast";
        assert_eq!(read_line(&mut input).await.unwrap().as_deref(), Some(&b"{\"a\":1}"[..]));
        assert_eq!(read_line(&mut input).await.unwrap().as_deref(), Some(&b"{\"b\":2}"[..]));
        assert_eq!(read_line(&mut input).await.unwrap().as_deref(), Some(&b"last"[..]));
        assert_eq!(read_line(&mut input).await.unwrap(), None);
    }
}
