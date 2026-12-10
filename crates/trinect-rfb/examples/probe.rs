//! Connects to a VNC server, waits for the first screen and prints what the
//! session negotiated and received.
//!
//! Usage: `probe [OPTIONS] HOST:PORT [PASSWORD]`
//!   --encoding NAME     raw, copyrect, hextile, zrle or tight; repeatable
//!   --quality N         Tight JPEG quality 0-9
//!   --user NAME         user for VeNCrypt Plain
//!   --ca FILE           PEM CA for VeNCrypt X509
//!   --server-name NAME  name checked against the X509 certificate
//!   --record FILE       save every byte received from the server
//!   --watch SECONDS     then keep the session open, reconnecting when the
//!                       link drops, and print each event with its time

use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use trinect_rfb::{Config, Encoding, Event, ReconnectPolicy, connect_with_reconnect, encoding_name};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = Config { shared: true, ..Config::default() };
    let mut record = None;
    let mut watch = None;
    let mut positional = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--encoding" => {
                let name = value()?;
                config.encodings.push(Encoding::from_name(&name).ok_or(format!("unknown encoding {name}"))?);
            }
            "--quality" => config.jpeg_quality = Some(value()?.parse()?),
            "--user" => config.username = Some(value()?),
            "--ca" => config.tls.ca_pem = Some(std::fs::read(value()?)?),
            "--server-name" => config.tls.server_name = Some(value()?),
            "--record" => record = Some(value()?),
            "--watch" => watch = Some(Duration::from_secs(value()?.parse()?)),
            _ => positional.push(arg),
        }
    }
    let mut positional = positional.into_iter();
    let target = positional.next().ok_or("usage: probe [OPTIONS] HOST:PORT [PASSWORD]")?;
    config.password = positional.next();

    let received = Arc::new(Mutex::new(Vec::new()));
    let recording = Arc::clone(&received);
    let dial = move || {
        let (target, received) = (target.clone(), Arc::clone(&recording));
        async move { Ok(Recorder { inner: TcpStream::connect(target).await?, received }) }
    };
    let (tx, mut events) = mpsc::unbounded_channel();
    let session = connect_with_reconnect(dial, config, ReconnectPolicy::default(), move |event| {
        let _ = tx.send(event);
    })
    .await?;

    // The first update may carry only pseudo-encodings (desktop size,
    // cursor); wait for one with pixels, whose encodings are non-negative.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !session.rect_counts().iter().any(|(code, _)| *code >= 0) {
        match tokio::time::timeout_at(deadline, events.recv()).await? {
            Some(Event::FramebufferUpdated | Event::CursorChanged | Event::Files(_)) => {}
            other => return Err(format!("expected a framebuffer update, got {other:?}").into()),
        }
    }
    // Servers often send the cursor shape and leftovers right after.
    tokio::time::sleep(Duration::from_millis(500)).await;

    {
        let fb = session.framebuffer.lock().expect("framebuffer lock poisoned");
        let non_black = fb.rgba().as_chunks::<4>().0.iter().filter(|px| px[..3] != [0, 0, 0]).count();
        println!(
            "name={} security={} size={}x{} non_black_pixels={non_black} screens={}",
            session.name,
            session.security,
            fb.width(),
            fb.height(),
            fb.screens().len()
        );
    }
    let counts: Vec<String> = session
        .rect_counts()
        .into_iter()
        .map(|(code, count)| format!("{}={count}", encoding_name(code)))
        .collect();
    println!("rects: {}", counts.join(" "));
    if let Some(cursor) = session.cursor.lock().expect("cursor lock poisoned").as_ref() {
        println!(
            "cursor={}x{} hotspot={},{}",
            cursor.width, cursor.height, cursor.hotspot_x, cursor.hotspot_y
        );
    }
    if let Some(duration) = watch {
        let started = std::time::Instant::now();
        let deadline = tokio::time::Instant::now() + duration;
        while let Ok(Some(event)) = tokio::time::timeout_at(deadline, events.recv()).await {
            if !matches!(event, Event::FramebufferUpdated | Event::CursorChanged) {
                let epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
                println!(
                    "{:>8.3}s (epoch {:.3}) {event:?}",
                    started.elapsed().as_secs_f64(),
                    epoch.as_secs_f64()
                );
            }
        }
    }
    if let Some(path) = record {
        let bytes = received.lock().expect("recording lock poisoned");
        std::fs::write(&path, &*bytes)?;
        println!("recorded {} bytes to {path}", bytes.len());
    }
    Ok(())
}

/// Keeps a copy of every byte read, to build replay fixtures for the tests.
struct Recorder {
    inner: TcpStream,
    received: Arc<Mutex<Vec<u8>>>,
}

impl AsyncRead for Recorder {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.inner).poll_read(cx, buf);
        let new_bytes = &buf.filled()[before..];
        self.received.lock().expect("recording lock poisoned").extend_from_slice(new_bytes);
        result
    }
}

impl AsyncWrite for Recorder {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
