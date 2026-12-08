//! What the fuzz targets share: the fuzz input is what a VNC server sends,
//! after a prefix that steers the client to the code under test.

use std::sync::Arc;

use trinect_rfb::{Config, Error, Event, ServerKey, ServerKeyCheck, TlsConfig, connect};

const CA: &[u8] = include_bytes!("../../crates/trinect-rfb/tests/fixtures/tls/ca.pem");

/// Credentials, a CA and a key check that trusts every key, so every
/// security type gets past its first message.
pub fn config() -> Config {
    Config {
        username: Some("fuzz".into()),
        password: Some("fuzz".into()),
        tls: TlsConfig { server_name: Some("localhost".into()), ca_pem: Some(CA.to_vec()) },
        server_key_check: Some(ServerKeyCheck(Arc::new(|_: &ServerKey| true))),
        ..Config::default()
    }
}

/// RFB 3.8 offering `security`, as a server greets.
pub fn greeting(security: u8) -> Vec<u8> {
    let mut bytes = b"RFB 003.008\n".to_vec();
    bytes.extend([1, security]);
    bytes
}

/// A whole handshake with security None and a `width` x `height` screen.
pub fn server_init(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = greeting(1);
    bytes.extend(0u32.to_be_bytes());
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
    bytes.extend(4u32.to_be_bytes());
    bytes.extend(b"fuzz");
    bytes
}

/// Runs a session whose server sends `prefix` and then `data` and closes.
/// A panic in the handshake reaches the fuzzer as it is; one in the
/// session task arrives as a protocol error, turned back into a panic.
pub fn run(prefix: &[u8], data: &[u8], config: Config) {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().expect("runtime");
    let mut bytes = prefix.to_vec();
    bytes.extend_from_slice(data);
    runtime.block_on(async move {
        let stream = tokio::io::join(std::io::Cursor::new(bytes), tokio::io::sink());
        let (events_tx, mut events) = tokio::sync::mpsc::unbounded_channel();
        let on_event = move |event| {
            let _ = events_tx.send(event);
        };
        let Ok(session) = connect(stream, config, on_event).await else { return };
        while let Some(event) = events.recv().await {
            if let Event::Disconnected(error) = event {
                if let Some(Error::Protocol(reason)) = &error {
                    assert!(!reason.contains("panicked"), "{reason}");
                }
                break;
            }
        }
        drop(session);
    });
}
