//! Async RFB (VNC) client, independent of any GUI toolkit.
//!
//! Implements RFB 3.3, 3.7 and 3.8 as described in RFC 6143.

mod auth;
mod client;
mod encoding;
mod files;
mod framebuffer;
pub mod keysym;
mod ra2;
mod vencrypt;

pub use client::{
    Config, Error, Event, Input, ReconnectPolicy, ServerKey, ServerKeyCheck, Session, Transport,
    accepted_minor, connect, connect_with_reconnect, is_proprietary_security, is_supported_security,
};
pub use encoding::cursor::Cursor;
pub use encoding::{Encoding, encoding_name};
pub use files::{Channel, FileError, FileEvent, RemoteEntry, TransferId, free_name};
pub use framebuffer::{Changes, Framebuffer, Rect, Screen};
pub use vencrypt::TlsConfig;
