//! A paused session asks for no frames, and asks for the whole screen once
//! it resumes. The clock is paused, so the idle stretches cost no time.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc;
use trinect_rfb::{Config, Event, ReconnectPolicy, connect_with_reconnect};

/// An update request as the server read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Request {
    incremental: bool,
    width: u16,
    height: u16,
}

/// Minimal RFB 3.8 server, security None, 4x4 screen. Answers every update
/// request, incremental or not, with one Raw pixel, as a screen that keeps
/// changing, and reports each request.
async fn serve_rfb(
    mut stream: DuplexStream,
    requests: mpsc::UnboundedSender<Request>,
) -> std::io::Result<()> {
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
                let size = |at: usize| u16::from_be_bytes([request[at], request[at + 1]]);
                let _ =
                    requests.send(Request { incremental: request[0] != 0, width: size(5), height: size(7) });
                let mut update = vec![0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0];
                update.extend_from_slice(&[0x10, 0x20, 0x30, 0]);
                stream.write_all(&update).await?;
            }
            4 => drop(stream.read_exact(&mut [0u8; 7]).await?),
            5 => drop(stream.read_exact(&mut [0u8; 5]).await?),
            other => panic!("unexpected client message {other}"),
        }
    }
}

fn drain(requests: &mut mpsc::UnboundedReceiver<Request>) -> Vec<Request> {
    std::iter::from_fn(|| requests.try_recv().ok()).collect()
}

#[tokio::test(start_paused = true)]
async fn a_paused_session_asks_for_no_frames_and_the_whole_screen_on_resume() {
    let (requests_tx, mut requests) = mpsc::unbounded_channel();
    let dial = move || {
        let (client, server) = tokio::io::duplex(64 * 1024);
        tokio::spawn(serve_rfb(server, requests_tx.clone()));
        std::future::ready(Ok::<_, std::io::Error>(client))
    };
    let (events_tx, mut events) = mpsc::unbounded_channel();
    let policy = ReconnectPolicy { dead_after: Duration::from_secs(3), ..ReconnectPolicy::default() };
    let session = connect_with_reconnect(dial, Config::default(), policy, move |event| {
        let _ = events_tx.send(event);
    })
    .await
    .unwrap();

    let mut updates = 0;
    while updates < 3 {
        if matches!(events.recv().await.expect("session alive"), Event::FramebufferUpdated) {
            updates += 1;
        }
    }
    session.set_paused(true);
    // The request already on its way is answered, then nothing more.
    tokio::time::sleep(Duration::from_millis(200)).await;
    drain(&mut requests);

    tokio::time::sleep(Duration::from_secs(2)).await;
    let while_paused = drain(&mut requests);
    // Only the watchdog's one-pixel probes keep the link checked.
    let probe = Request { incremental: false, width: 1, height: 1 };
    assert!(while_paused.iter().all(|request| *request == probe), "{while_paused:?}");
    assert!(!while_paused.is_empty(), "the link is still checked while paused");

    session.set_paused(false);
    // Frames flow again at once, so the clock no longer advances: read the
    // requests instead of waiting.
    let mut after = Vec::new();
    while !after.iter().any(|request: &Request| request.incremental) {
        after.push(requests.recv().await.expect("server alive"));
    }
    let screen = Request { incremental: false, width: 4, height: 4 };
    assert_eq!(after.iter().find(|request| **request != probe), Some(&screen), "{after:?}");
}
