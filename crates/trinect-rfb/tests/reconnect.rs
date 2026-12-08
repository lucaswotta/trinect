//! Reconnection through an in-memory link that simulates the network going
//! down and coming back: established connections stop delivering data, as
//! on a dead link, and new dials are refused until the network returns.
//! The clock is paused, so the measured times are those the client's
//! timers produce, whatever the load on the machine.

use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use trinect_rfb::{Config, Event, ReconnectPolicy, connect_with_reconnect};

/// Minimal RFB 3.8 server, security None, 4x4 screen. Answers every
/// non-incremental update request with one Raw pixel.
async fn serve_rfb(mut stream: DuplexStream) -> std::io::Result<()> {
    stream.write_all(b"RFB 003.008\n").await?;
    let mut version = [0u8; 12];
    stream.read_exact(&mut version).await?;
    stream.write_all(&[1, 1]).await?;
    stream.read_u8().await?;
    stream.write_all(&0u32.to_be_bytes()).await?;
    stream.read_u8().await?;
    let mut init = vec![0, 4, 0, 4, 32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0];
    init.extend_from_slice(&4u32.to_be_bytes());
    init.extend_from_slice(b"fake");
    stream.write_all(&init).await?;
    loop {
        match stream.read_u8().await? {
            0 => drop(stream.read_exact(&mut [0u8; 19]).await?),
            2 => {
                stream.read_u8().await?;
                let count = stream.read_u16().await?;
                stream.read_exact(&mut vec![0u8; usize::from(count) * 4]).await?;
            }
            3 => {
                let mut request = [0u8; 9];
                stream.read_exact(&mut request).await?;
                if request[0] == 0 {
                    let mut update = vec![0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0];
                    update.extend_from_slice(&[0x10, 0x20, 0x30, 0]);
                    stream.write_all(&update).await?;
                }
            }
            4 => drop(stream.read_exact(&mut [0u8; 7]).await?),
            5 => drop(stream.read_exact(&mut [0u8; 5]).await?),
            other => panic!("unexpected client message {other}"),
        }
    }
}

/// Copies bytes, holding them while the network is down.
async fn pump(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    mut up: watch::Receiver<bool>,
) {
    let mut buffer = vec![0u8; 16 * 1024];
    loop {
        let Ok(read) = from.read(&mut buffer).await else { return };
        if read == 0 || up.wait_for(|up| *up).await.is_err() || to.write_all(&buffer[..read]).await.is_err() {
            return;
        }
    }
}

/// Connects to a fresh server through the link, or refuses while the
/// network is down.
fn dial(up: &watch::Receiver<bool>) -> std::io::Result<DuplexStream> {
    if !*up.borrow() {
        return Err(std::io::ErrorKind::ConnectionRefused.into());
    }
    let (client, client_link) = tokio::io::duplex(64 * 1024);
    let (server_link, server) = tokio::io::duplex(64 * 1024);
    tokio::spawn(serve_rfb(server));
    let (client_read, client_write) = tokio::io::split(client_link);
    let (server_read, server_write) = tokio::io::split(server_link);
    tokio::spawn(pump(client_read, server_write, up.clone()));
    tokio::spawn(pump(server_read, client_write, up.clone()));
    Ok(client)
}

async fn next_matching(events: &mut mpsc::UnboundedReceiver<Event>, wanted: fn(&Event) -> bool) -> Event {
    loop {
        let event = events.recv().await.expect("session alive");
        if wanted(&event) {
            return event;
        }
    }
}

#[tokio::test(start_paused = true)]
async fn reconnects_within_two_seconds_after_the_network_returns() {
    let (up_tx, up_rx) = watch::channel(true);
    let policy = ReconnectPolicy { dead_after: Duration::from_millis(900), ..ReconnectPolicy::default() };
    let (tx, mut events) = mpsc::unbounded_channel();
    let session = connect_with_reconnect(
        move || std::future::ready(dial(&up_rx)),
        Config::default(),
        policy,
        move |event| {
            let _ = tx.send(event);
        },
    )
    .await
    .unwrap();

    next_matching(&mut events, |event| matches!(event, Event::FramebufferUpdated)).await;
    up_tx.send(false).unwrap();
    let dropped = Instant::now();
    let first = next_matching(&mut events, |event| matches!(event, Event::Reconnecting { .. })).await;
    let detected = dropped.elapsed();
    // The watchdog checks every 100 ms and counts the silence in whole
    // milliseconds.
    let tick = Duration::from_millis(100);
    let rounding = Duration::from_millis(1);
    assert!(
        detected + rounding >= policy.dead_after && detected <= policy.dead_after + tick,
        "dead link noticed after {detected:?}"
    );
    let Event::Reconnecting { attempt: 1, delay, .. } = first else { panic!("{first:?}") };

    // A short drop: several attempts fail. Every attempt is recorded with
    // the instant it was announced, so the instant of the next dial is known.
    let mut pending = (Instant::now(), delay);
    let mut attempts = 1;
    let restore_at = Instant::now() + Duration::from_millis(1500);
    while let Ok(event) = tokio::time::timeout_at(restore_at, events.recv()).await {
        if let Some(Event::Reconnecting { attempt, delay, .. }) = event {
            attempts += 1;
            assert_eq!(attempt, attempts);
            pending = (Instant::now(), delay);
        }
    }
    assert!(attempts > 1, "only {attempts} attempt while the network was down");
    up_tx.send(true).unwrap();
    let restored = Instant::now();
    let reconnected = loop {
        match events.recv().await.expect("session alive") {
            Event::Reconnecting { delay, .. } => pending = (Instant::now(), delay),
            Event::Reconnected { .. } => break Instant::now(),
            _ => {}
        }
    };
    // The dial scheduled before the network came back is the one that
    // succeeds, and the backoff has not grown past 2 s by then. Tokio fires
    // a sleep on the next millisecond tick.
    let scheduled = pending.0 + pending.1;
    assert!(
        reconnected >= scheduled && reconnected <= scheduled + rounding,
        "reconnected {:?} after the scheduled dial",
        reconnected.saturating_duration_since(scheduled)
    );
    let elapsed = reconnected - restored;
    assert!(elapsed < Duration::from_secs(2), "reconnected {elapsed:?} after the network returned");

    next_matching(&mut events, |event| matches!(event, Event::FramebufferUpdated)).await;
    assert_eq!(
        session.framebuffer.lock().unwrap().region_rgba(trinect_rfb::Rect {
            x: 0,
            y: 0,
            width: 1,
            height: 1
        }),
        [0x30, 0x20, 0x10, 0xff]
    );
}
