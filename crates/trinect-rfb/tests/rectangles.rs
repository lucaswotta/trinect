//! Hostile or unusual rectangles from a scripted in-memory RFB server.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use trinect_rfb::{Config, Error, Event, Rect, Session, connect};

async fn read_n(server: &mut DuplexStream, n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    server.read_exact(&mut buf).await.unwrap();
    buf
}

/// RFB 3.8 with security None up to and including ServerInit.
async fn handshake(server: &mut DuplexStream, width: u16, height: u16) {
    server.write_all(b"RFB 003.008\n").await.unwrap();
    read_n(server, 12).await;
    server.write_all(&[1, 1]).await.unwrap();
    read_n(server, 1).await;
    server.write_all(&0u32.to_be_bytes()).await.unwrap();
    read_n(server, 1).await;
    let mut init = Vec::new();
    init.extend_from_slice(&width.to_be_bytes());
    init.extend_from_slice(&height.to_be_bytes());
    init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
    init.extend_from_slice(&4u32.to_be_bytes());
    init.extend_from_slice(b"test");
    server.write_all(&init).await.unwrap();
}

/// Connects to a server of `width` x `height` and returns it after the
/// client's SetPixelFormat, SetEncodings and first update request.
async fn open(width: u16, height: u16) -> (Session, DuplexStream, UnboundedReceiver<Event>) {
    let (client_io, mut server) = duplex(1 << 20);
    let (events_tx, events) = unbounded_channel();
    let server_task = tokio::spawn(async move {
        handshake(&mut server, width, height).await;
        let setup = read_n(&mut server, 24).await;
        read_n(&mut server, usize::from(u16::from_be_bytes([setup[22], setup[23]])) * 4).await;
        read_n(&mut server, 10).await;
        server
    });
    let session = connect(client_io, Config::default(), move |event| {
        let _ = events_tx.send(event);
    })
    .await
    .unwrap();
    (session, server_task.await.unwrap(), events)
}

fn rect_header(x: u16, y: u16, width: u16, height: u16, encoding: i32) -> Vec<u8> {
    [x, y, width, height].iter().flat_map(|value| value.to_be_bytes()).chain(encoding.to_be_bytes()).collect()
}

async fn next_event(events: &mut UnboundedReceiver<Event>) -> Event {
    tokio::time::timeout(Duration::from_secs(2), events.recv()).await.unwrap().unwrap()
}

/// A rectangle of width 0 used to panic in the decoders with the
/// framebuffer lock held, which closed the whole app.
#[tokio::test]
async fn zero_width_rectangles_are_ignored() {
    let cases: [(&str, i32, Vec<u8>); 5] = [
        ("Raw", 0, vec![]),
        ("Hextile", 5, vec![]),
        ("ZRLE", 16, 0u32.to_be_bytes().to_vec()),
        // Basic compression, explicit filter: palette of two, no data.
        ("Tight palette", 7, vec![0x40, 1, 1, 1, 2, 3, 4, 5, 6]),
        ("Tight gradient", 7, vec![0x40, 2]),
    ];
    for (name, encoding, body) in cases {
        let (session, mut server, mut events) = open(2, 2).await;
        let mut update = vec![0, 0, 0, 2];
        update.extend(rect_header(0, 0, 0, 1, encoding));
        update.extend(body);
        // A blue Raw pixel after it shows the session carried on.
        update.extend(rect_header(1, 1, 1, 1, 0));
        update.extend([0xff, 0, 0, 0]);
        server.write_all(&update).await.unwrap();

        let event = next_event(&mut events).await;
        assert!(matches!(event, Event::FramebufferUpdated), "{name}: {event:?}");
        let fb = session.framebuffer.lock().unwrap();
        assert_eq!(fb.region_rgba(Rect { x: 1, y: 1, width: 1, height: 1 }), [0, 0, 0xff, 0xff], "{name}");
    }
}

/// Waits for the session to end and returns why.
async fn disconnect_reason(events: &mut UnboundedReceiver<Event>) -> Error {
    loop {
        if let Event::Disconnected(Some(error)) = next_event(events).await {
            return error;
        }
    }
}

/// The server picks the framebuffer size; 65535x65535 asked for 17 GB.
#[tokio::test]
async fn oversized_server_init_is_refused() {
    let (client_io, mut server) = duplex(4096);
    tokio::spawn(async move {
        handshake(&mut server, u16::MAX, u16::MAX).await;
        // Keep the stream open until the client gives up.
        let _ = server.read_u8().await;
    });
    let error = connect(client_io, Config::default(), |_| {}).await.err().unwrap();
    assert!(matches!(&error, Error::Protocol(reason) if reason.contains("65535x65535")), "{error:?}");
}

#[tokio::test]
async fn oversized_desktop_size_ends_the_session() {
    let mut extended = rect_header(0, 0, u16::MAX, u16::MAX, -308);
    // One screen entry: id, x, y, width, height, flags.
    extended.extend([1, 0, 0, 0]);
    extended.extend([0u8; 16]);
    for (name, rect) in
        [("DesktopSize", rect_header(0, 0, u16::MAX, u16::MAX, -223)), ("ExtendedDesktopSize", extended)]
    {
        let (_session, mut server, mut events) = open(2, 2).await;
        let mut update = vec![0, 0, 0, 1];
        update.extend(rect);
        server.write_all(&update).await.unwrap();
        let error = disconnect_reason(&mut events).await;
        assert!(
            matches!(&error, Error::Protocol(reason) if reason.contains("too large")),
            "{name}: {error:?}"
        );
    }
}

/// The cursor used to allocate width x height x 4 bytes before reading.
#[tokio::test]
async fn oversized_cursor_ends_the_session() {
    let (_session, mut server, mut events) = open(2, 2).await;
    let mut update = vec![0, 0, 0, 1];
    update.extend(rect_header(0, 0, u16::MAX, u16::MAX, -239));
    server.write_all(&update).await.unwrap();
    let error = disconnect_reason(&mut events).await;
    assert!(matches!(&error, Error::Protocol(reason) if reason.contains("cursor")), "{error:?}");
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut compressor = flate2::Compress::new(flate2::Compression::best(), true);
    let mut out = Vec::with_capacity(data.len() / 100 + 1024);
    compressor.compress_vec(data, &mut out, flate2::FlushCompress::Sync).unwrap();
    out
}

/// 4 KB of zlib that inflates to 4 MB, against a 16x16 rectangle that
/// can use a few KB at most.
#[tokio::test]
async fn zlib_bomb_ends_the_session_before_inflating_it_all() {
    let bomb = zlib(&vec![0u8; 4 << 20]);
    let mut zrle = (bomb.len() as u32).to_be_bytes().to_vec();
    zrle.extend(&bomb);
    // Basic compression, stream 0, copy filter, three-byte compact length.
    let length = bomb.len();
    let mut tight =
        vec![0x00, (length & 0x7f) as u8 | 0x80, (length >> 7 & 0x7f) as u8 | 0x80, (length >> 14) as u8];
    tight.extend(&bomb);
    for (name, encoding, body) in [("ZRLE", 16, zrle), ("Tight", 7, tight)] {
        let (_session, mut server, mut events) = open(16, 16).await;
        let mut update = vec![0, 0, 0, 1];
        update.extend(rect_header(0, 0, 16, 16, encoding));
        update.extend(body);
        server.write_all(&update).await.unwrap();
        let error = disconnect_reason(&mut events).await;
        assert!(
            matches!(&error, Error::Protocol(reason) if reason.contains("inflates past")),
            "{name}: {error:?}"
        );
    }
}

/// A clipboard text over 1 MB used to end the session with a protocol
/// error; it is skipped and the session goes on.
#[tokio::test]
async fn oversized_cut_text_is_skipped() {
    let (session, mut server, mut events) = open(2, 2).await;
    let length = 2_000_000u32;
    let mut message = vec![3, 0, 0, 0];
    message.extend(length.to_be_bytes());
    message.resize(message.len() + length as usize, b'x');
    message.extend([3, 0, 0, 0]);
    message.extend(2u32.to_be_bytes());
    message.extend(b"ok");
    let mut update = vec![0, 0, 0, 1];
    update.extend(rect_header(1, 1, 1, 1, 0));
    update.extend([0xff, 0, 0, 0]);
    message.extend(update);
    let _server = tokio::spawn(async move {
        server.write_all(&message).await.unwrap();
        server
    });

    assert!(matches!(next_event(&mut events).await, Event::CutTextTooLong { length: 2_000_000 }));
    assert!(matches!(next_event(&mut events).await, Event::CutText(text) if text == "ok"));
    assert!(matches!(next_event(&mut events).await, Event::FramebufferUpdated));
    let fb = session.framebuffer.lock().unwrap();
    assert_eq!(fb.region_rgba(Rect { x: 1, y: 1, width: 1, height: 1 }), [0, 0, 0xff, 0xff]);
}
