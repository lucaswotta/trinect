//! Backoff, give-up and retry of `connect_with_reconnect` against scripted
//! in-memory servers on a paused clock, plus one real TCP server whose
//! accept queue nobody serves.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc;
use tokio::time::Instant;
use trinect_rfb::{Config, Error, Event, ReconnectPolicy, Session, connect_with_reconnect};

#[derive(Debug, Clone, Copy)]
enum Server {
    /// Sends one frame, then closes: a session that worked.
    OneFrameThenClose,
    /// Completes the handshake and never sends a frame.
    HandshakeOnly,
    /// Accepts the connection and never says anything.
    Silent,
    /// Rejects the VNC password.
    WrongPassword,
    /// The dialer itself refuses, as for a rejected SSH host key.
    DialDenied,
}

async fn read_client_message<S: AsyncRead + Unpin>(stream: &mut S) -> std::io::Result<Option<bool>> {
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
            return Ok(Some(request[0] == 0));
        }
        4 => drop(stream.read_exact(&mut [0u8; 7]).await?),
        5 => drop(stream.read_exact(&mut [0u8; 5]).await?),
        other => panic!("unexpected client message {other}"),
    }
    Ok(None)
}

async fn drain<S: AsyncRead + Unpin>(stream: &mut S) {
    let mut buffer = [0u8; 1024];
    while matches!(stream.read(&mut buffer).await, Ok(read) if read > 0) {}
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S, server: Server) -> std::io::Result<()> {
    if let Server::Silent = server {
        drain(&mut stream).await;
        return Ok(());
    }
    stream.write_all(b"RFB 003.008\n").await?;
    stream.read_exact(&mut [0u8; 12]).await?;
    if let Server::WrongPassword = server {
        stream.write_all(&[1, 2]).await?;
        stream.read_u8().await?;
        stream.write_all(&[7u8; 16]).await?;
        stream.read_exact(&mut [0u8; 16]).await?;
        stream.write_all(&1u32.to_be_bytes()).await?;
        stream.write_all(&9u32.to_be_bytes()).await?;
        stream.write_all(b"bad login").await?;
        drain(&mut stream).await;
        return Ok(());
    }
    stream.write_all(&[1, 1]).await?;
    stream.read_u8().await?;
    stream.write_all(&0u32.to_be_bytes()).await?;
    stream.read_u8().await?;
    let mut init = vec![0, 4, 0, 4, 32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0];
    init.extend_from_slice(&4u32.to_be_bytes());
    init.extend_from_slice(b"fake");
    stream.write_all(&init).await?;
    if let Server::HandshakeOnly = server {
        drain(&mut stream).await;
        return Ok(());
    }
    while read_client_message(&mut stream).await? != Some(true) {}
    let mut update = vec![0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0];
    update.extend_from_slice(&[0x10, 0x20, 0x30, 0]);
    stream.write_all(&update).await
}

/// Servers handed out in order to each dial, `Silent` once the script is
/// over, and the time of every dial.
#[derive(Clone, Default)]
struct Script {
    servers: Arc<Mutex<VecDeque<Server>>>,
    dials: Arc<Mutex<Vec<Instant>>>,
}

impl Script {
    fn new(servers: &[Server]) -> Self {
        let script = Self::default();
        script.push(servers);
        script
    }

    fn push(&self, servers: &[Server]) {
        self.servers.lock().unwrap().extend(servers);
    }

    fn dials(&self) -> Vec<Instant> {
        self.dials.lock().unwrap().clone()
    }

    fn dial(&self) -> std::io::Result<DuplexStream> {
        self.dials.lock().unwrap().push(Instant::now());
        let server = self.servers.lock().unwrap().pop_front().unwrap_or(Server::Silent);
        if let Server::DialDenied = server {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "host key rejected"));
        }
        let (client, server_end) = tokio::io::duplex(64 * 1024);
        tokio::spawn(serve(server_end, server));
        Ok(client)
    }
}

async fn start(
    script: &Script,
    config: Config,
    policy: ReconnectPolicy,
) -> (Session, mpsc::UnboundedReceiver<Event>) {
    let (tx, events) = mpsc::unbounded_channel();
    let dialer = script.clone();
    let session = connect_with_reconnect(
        move || std::future::ready(dialer.dial()),
        config,
        policy,
        move |event| {
            let _ = tx.send(event);
        },
    )
    .await
    .unwrap();
    (session, events)
}

async fn next_matching(events: &mut mpsc::UnboundedReceiver<Event>, wanted: fn(&Event) -> bool) -> Event {
    loop {
        let event = events.recv().await.expect("session task alive");
        if wanted(&event) {
            return event;
        }
    }
}

/// Wait the backoff allows after `failures` failures: the doubled delay,
/// shortened by up to half.
fn assert_backoff(gap: Duration, fixed: Duration, failures: u32, policy: &ReconnectPolicy) {
    let ceiling = (policy.first_delay * 2u32.pow(failures)).min(policy.max_delay);
    let waited = gap.checked_sub(fixed).unwrap_or_else(|| panic!("gap {gap:?} shorter than {fixed:?}"));
    assert!(
        waited >= ceiling / 2 && waited <= ceiling,
        "after {failures} failures waited {waited:?}, expected {:?}..={ceiling:?}",
        ceiling / 2
    );
}

#[tokio::test(start_paused = true)]
async fn backs_off_gives_up_and_resets_after_a_frame() {
    let policy = ReconnectPolicy::default();
    let script = Script::new(&[Server::OneFrameThenClose]);
    let (session, mut events) = start(&script, Config::default(), policy).await;

    let gave_up = next_matching(&mut events, |event| matches!(event, Event::GaveUp { .. })).await;
    let Event::GaveUp { failures, error } = gave_up else { unreachable!() };
    assert_eq!(failures, policy.max_failures);
    assert!(matches!(error, Error::Timeout), "{error}");

    let dials = script.dials();
    assert_eq!(dials.len() as u32, 1 + policy.max_failures);
    // The first session worked, so the first retry waits the shortest delay.
    assert_backoff(dials[1] - dials[0], Duration::ZERO, 0, &policy);
    for (failures, pair) in (1..).zip(dials[1..].windows(2)) {
        assert_backoff(pair[1] - pair[0], policy.attempt_timeout, failures, &policy);
    }
    let elapsed = *dials.last().unwrap() - dials[0];
    assert!(
        elapsed > Duration::from_secs(120) && elapsed < Duration::from_secs(240),
        "gave up after {elapsed:?}"
    );

    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(script.dials().len(), dials.len(), "dialed again after giving up");

    script.push(&[Server::OneFrameThenClose]);
    let retried_at = Instant::now();
    session.retry();
    next_matching(&mut events, |event| matches!(event, Event::Reconnected { .. })).await;
    // That session got a frame, so the next attempt waits the shortest delay
    // again; it reaches a silent server and fails.
    next_matching(&mut events, |event| matches!(event, Event::Reconnecting { attempt: 2, .. })).await;
    let after = script.dials();
    assert_eq!(after.len(), dials.len() + 2);
    assert_eq!(after[dials.len()], retried_at, "retry waited");
    assert_backoff(after[dials.len() + 1] - after[dials.len()], Duration::ZERO, 0, &policy);
}

#[tokio::test(start_paused = true)]
async fn handshake_without_a_frame_counts_as_a_failure() {
    let policy = ReconnectPolicy { max_failures: 3, ..ReconnectPolicy::default() };
    let script = Script::new(&[
        Server::OneFrameThenClose,
        Server::HandshakeOnly,
        Server::HandshakeOnly,
        Server::HandshakeOnly,
    ]);
    let (_session, mut events) = start(&script, Config::default(), policy).await;

    let gave_up = next_matching(&mut events, |event| matches!(event, Event::GaveUp { .. })).await;
    assert!(matches!(gave_up, Event::GaveUp { failures: 3, error: Error::Timeout }), "{gave_up:?}");
    let dials = script.dials();
    assert_eq!(dials.len(), 4);
    assert_backoff(dials[1] - dials[0], Duration::ZERO, 0, &policy);
    // Each handshake passes, then the watchdog gives up on the silence.
    for (failures, pair) in (1..).zip(dials[1..].windows(2)) {
        let gap = pair[1] - pair[0];
        let watchdog = policy.dead_after..policy.dead_after + Duration::from_millis(100);
        let waited = gap.saturating_sub(watchdog.start);
        let ceiling = policy.first_delay * 2u32.pow(failures);
        assert!(
            waited >= ceiling / 2 && waited <= ceiling + (watchdog.end - watchdog.start),
            "gap {gap:?} after {failures} failures"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn wrong_password_is_not_retried() {
    let script = Script::new(&[Server::OneFrameThenClose, Server::WrongPassword]);
    let config = Config { password: Some("secret".into()), ..Config::default() };
    let (_session, mut events) = start(&script, config, ReconnectPolicy::default()).await;

    let ended = next_matching(&mut events, |event| matches!(event, Event::Disconnected(_))).await;
    assert!(matches!(ended, Event::Disconnected(Some(Error::AuthFailed(_)))), "{ended:?}");
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(script.dials().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn refused_dial_is_not_retried() {
    let script = Script::new(&[Server::OneFrameThenClose, Server::DialDenied]);
    let (_session, mut events) = start(&script, Config::default(), ReconnectPolicy::default()).await;

    let ended = next_matching(&mut events, |event| matches!(event, Event::Disconnected(_))).await;
    assert!(
        matches!(&ended, Event::Disconnected(Some(Error::Io(error))) if error.kind() == std::io::ErrorKind::PermissionDenied),
        "{ended:?}"
    );
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(script.dials().len(), 2);
}

/// A real listener that never calls accept: the kernel completes the TCP
/// handshake and the RFB greeting never comes, as with a hung x11vnc.
#[tokio::test(flavor = "multi_thread")]
async fn server_that_never_accepts_is_given_up_on() {
    let backlog = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = backlog.local_addr().unwrap();
    let healthy = Script::new(&[Server::OneFrameThenClose]);
    let dials = Arc::new(Mutex::new(0u32));
    let counted = Arc::clone(&dials);
    let policy = ReconnectPolicy {
        first_delay: Duration::from_millis(10),
        max_delay: Duration::from_millis(40),
        max_failures: 3,
        attempt_timeout: Duration::from_millis(200),
        ..ReconnectPolicy::default()
    };
    let (tx, mut events) = mpsc::unbounded_channel();
    let _session = connect_with_reconnect(
        move || {
            let first = std::mem::replace(&mut *counted.lock().unwrap(), 1) == 0;
            let stream = first.then(|| healthy.dial());
            async move {
                let stream: Box<dyn trinect_rfb::Transport> = match stream {
                    Some(stream) => Box::new(stream?),
                    None => Box::new(tokio::net::TcpStream::connect(address).await?),
                };
                std::io::Result::Ok(stream)
            }
        },
        Config::default(),
        policy,
        move |event| {
            let _ = tx.send(event);
        },
    )
    .await
    .unwrap();

    let mut attempts = 0;
    let gave_up = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match events.recv().await.expect("session task alive") {
                Event::Reconnecting { .. } => attempts += 1,
                event @ Event::GaveUp { .. } => return event,
                _ => {}
            }
        }
    })
    .await
    .expect("gave up in time");
    assert!(matches!(gave_up, Event::GaveUp { failures: 3, error: Error::Timeout }), "{gave_up:?}");
    assert_eq!(attempts, 3);
    drop(backlog);
}
