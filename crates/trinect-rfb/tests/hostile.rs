//! Hostile and edge-case server streams. Every input must end in an update
//! or `Error::Protocol` (an I/O error once the bytes run out), never in a
//! panic of the session task.

use std::time::Duration;

use tokio::sync::mpsc;
use trinect_rfb::{Config, Error, Event, Rect, Session, connect};

/// RFB 3.8, security None, ServerInit of `width` x `height`, then
/// `messages`.
fn stream(width: u16, height: u16, messages: &[u8]) -> Vec<u8> {
    let mut bytes = b"RFB 003.008\n".to_vec();
    bytes.extend([1, 1]);
    bytes.extend(0u32.to_be_bytes());
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
    bytes.extend(4u32.to_be_bytes());
    bytes.extend(b"test");
    bytes.extend(messages);
    bytes
}

fn rect_header(x: u16, y: u16, width: u16, height: u16, encoding: i32) -> Vec<u8> {
    [x, y, width, height].iter().flat_map(|value| value.to_be_bytes()).chain(encoding.to_be_bytes()).collect()
}

/// A FramebufferUpdate with one Raw blue pixel at (1, 1), which shows the
/// session went on after what came before it.
fn blue_pixel() -> Vec<u8> {
    let mut update = vec![0, 0, 0, 1];
    update.extend(rect_header(1, 1, 1, 1, 0));
    update.extend([0xff, 0, 0, 0]);
    update
}

/// Feeds `bytes` as the whole server side and returns the session, if the
/// handshake passed, with every event up to the end.
async fn replay(bytes: Vec<u8>, config: Config) -> (Result<Session, Error>, Vec<Event>) {
    let stream = tokio::io::join(std::io::Cursor::new(bytes), tokio::io::sink());
    let (tx, mut rx) = mpsc::unbounded_channel();
    let session = match connect(stream, config, move |event| {
        let _ = tx.send(event);
    })
    .await
    {
        Ok(session) => session,
        Err(error) => return (Err(error), Vec::new()),
    };
    let mut events = Vec::new();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("the session ends once the bytes run out")
            .expect("the session reports how it ended");
        let ended = matches!(event, Event::Disconnected(_));
        events.push(event);
        if ended {
            break;
        }
    }
    (Ok(session), events)
}

fn ending(events: &[Event]) -> &Error {
    match events.last() {
        Some(Event::Disconnected(Some(error))) => error,
        other => panic!("ended with {other:?}"),
    }
}

/// Out of bytes is how a well-formed stream ends.
fn ran_out(error: &Error) -> bool {
    matches!(error, Error::Io(error) if error.kind() == std::io::ErrorKind::UnexpectedEof)
}

/// The session went on to the blue pixel, or refused the rectangle with a
/// protocol error; either way no panic.
fn blue_or_refused(session: &Session, events: &[Event], name: &str) {
    let error = ending(events);
    if ran_out(error) {
        let fb = session.framebuffer.lock().unwrap();
        assert_eq!(fb.region_rgba(Rect { x: 1, y: 1, width: 1, height: 1 }), [0, 0, 0xff, 0xff], "{name}");
    } else {
        assert!(
            matches!(error, Error::Protocol(reason) if !reason.contains("panicked")),
            "{name}: {error:?}"
        );
    }
}

#[tokio::test]
async fn zero_height_rectangles_end_well() {
    let cases: [(&str, i32, Vec<u8>); 9] = [
        ("Raw", 0, vec![]),
        ("CopyRect", 1, vec![0, 0, 0, 0]),
        ("Hextile", 5, vec![]),
        ("ZRLE", 16, 0u32.to_be_bytes().to_vec()),
        ("Tight fill", 7, vec![0x80, 1, 2, 3]),
        ("Tight copy", 7, vec![0x00]),
        ("Tight palette", 7, vec![0x40, 1, 1, 1, 2, 3, 4, 5, 6]),
        ("Tight gradient", 7, vec![0x40, 2]),
        ("Tight JPEG", 7, vec![0x90, 0]),
    ];
    for (name, encoding, body) in cases {
        for (width, height) in [(1, 0), (0, 1), (0, 0)] {
            let mut messages = vec![0, 0, 0, 1];
            messages.extend(rect_header(0, 0, width, height, encoding));
            messages.extend(&body);
            messages.extend(blue_pixel());
            let (session, events) = replay(stream(2, 2, &messages), Config::default()).await;
            blue_or_refused(&session.unwrap(), &events, &format!("{name} {width}x{height}"));
        }
    }
}

#[tokio::test]
async fn empty_cursor_hides_the_shape() {
    let mut messages = vec![0, 0, 0, 1];
    messages.extend(rect_header(0, 0, 0, 0, -239));
    messages.extend(blue_pixel());
    let (session, events) = replay(stream(2, 2, &messages), Config::default()).await;
    let session = session.unwrap();
    assert!(events.iter().any(|event| matches!(event, Event::CursorChanged)));
    assert!(session.cursor.lock().unwrap().is_none());
    blue_or_refused(&session, &events, "Cursor 0x0");
}

#[tokio::test]
async fn unknown_message_type_is_a_protocol_error() {
    let (_, events) = replay(stream(2, 2, &[200]), Config::default()).await;
    assert!(matches!(ending(&events), Error::Protocol(reason) if reason.contains("200")), "{events:?}");
}

/// The client asks for true colour, so a colour map is read and ignored.
#[tokio::test]
async fn colour_map_entries_are_skipped() {
    let mut messages = vec![1, 0, 0, 0, 0, 2];
    messages.extend([0xaa; 12]);
    messages.extend(blue_pixel());
    let (session, events) = replay(stream(2, 2, &messages), Config::default()).await;
    let session = session.unwrap();
    assert!(ran_out(ending(&events)), "{events:?}");
    blue_or_refused(&session, &events, "SetColourMapEntries");
}

#[tokio::test]
async fn rectangle_count_past_the_data_runs_out() {
    let mut messages = vec![0, 0, 0xff, 0xff];
    messages.extend(rect_header(0, 0, 1, 1, 0));
    messages.extend([0, 0, 0, 0]);
    let (_, events) = replay(stream(2, 2, &messages), Config::default()).await;
    assert!(ran_out(ending(&events)), "{events:?}");
}

/// Recordings of real servers with random bytes changed: a cheap, fixed
/// sample of what the fuzz targets in `fuzz/` explore for minutes.
#[tokio::test]
async fn mutated_recordings_never_panic() {
    let seeds: [&[u8]; 7] = [
        include_bytes!("fixtures/x11vnc-hextile.bin"),
        include_bytes!("fixtures/x11vnc-zrle.bin"),
        include_bytes!("fixtures/x11vnc-tight.bin"),
        include_bytes!("fixtures/x11vnc-tight-jpeg.bin"),
        include_bytes!("fixtures/tigervnc-hextile.bin"),
        include_bytes!("fixtures/tigervnc-zrle.bin"),
        include_bytes!("fixtures/tigervnc-tight.bin"),
    ];
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for (seed_index, seed) in seeds.iter().enumerate() {
        let seed = &seed[..seed.len().min(16 * 1024)];
        for round in 0..40 {
            let mut bytes = seed.to_vec();
            // Past the handshake, mostly: a mutated ServerInit only tries
            // another screen size.
            let start = if round % 8 == 0 { 0 } else { 96.min(bytes.len()) };
            for _ in 0..1 + next() % 8 {
                let at = start + (next() as usize) % (bytes.len() - start).max(1);
                if let Some(byte) = bytes.get_mut(at) {
                    *byte = next() as u8;
                }
            }
            if round % 5 == 0 {
                bytes.truncate((next() as usize) % bytes.len().max(1));
            }
            let config = Config { password: Some("teste123".into()), ..Config::default() };
            let (_, events) = replay(bytes, config).await;
            if let Some(Event::Disconnected(Some(Error::Protocol(reason)))) = events.last() {
                assert!(!reason.contains("panicked"), "seed {seed_index}, round {round}: {reason}");
            }
        }
    }
}
