//! Connection, authentication, host keys and tunnels against an in-process
//! russh server.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use common::*;
use russh::MethodKind;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use trinect_ssh::{Attempt, Config, Connection, Direction, Error, Link};

#[tokio::test]
async fn password_auth_and_tunnel() {
    let port = start_server("host_a", ALL_METHODS).await;
    let echo = start_echo().await;
    let dir = TempDir::new("password");
    let config = Config { password: Some(PASSWORD.into()), ..config(port, &dir) };
    let connection = Connection::open(&config, accept_all()).await.unwrap();
    assert_echo(&connection, echo).await;
    // Channels are independent: a second tunnel on the same connection.
    assert_echo(&connection, echo).await;
}

#[tokio::test]
async fn keyboard_interactive_when_password_is_disabled() {
    let port = start_server("host_a", &[MethodKind::PublicKey, MethodKind::KeyboardInteractive]).await;
    let dir = TempDir::new("kbd");
    let config = Config { password: Some(PASSWORD.into()), ..config(port, &dir) };
    Connection::open(&config, accept_all()).await.unwrap();
}

#[tokio::test]
async fn wrong_password_lists_what_was_tried() {
    let port = start_server("host_a", ALL_METHODS).await;
    let dir = TempDir::new("wrong");
    let config = Config { password: Some("errada".into()), ..config(port, &dir) };
    let error = Connection::open(&config, accept_all()).await.err().unwrap();
    let Error::AuthFailed { tried, .. } = &error else { panic!("{error}") };
    assert_eq!(tried, &[Attempt::PasswordRefused, Attempt::KeyboardInteractiveRefused]);
}

#[tokio::test]
async fn key_files_of_each_type() {
    let port = start_server("host_a", ALL_METHODS).await;
    let dir = TempDir::new("keys");
    for (name, passphrase) in [
        ("id_ed25519", None),
        ("id_ed25519_pass", Some(PASSPHRASE)),
        ("id_rsa", None),
        ("id_rsa_pem", None),
        ("id_ecdsa_pass", Some(PASSPHRASE)),
    ] {
        let config = Config {
            key_file: Some(fixture(name)),
            key_passphrase: passphrase.map(String::from),
            ..config(port, &dir)
        };
        if let Err(error) = Connection::open(&config, accept_all()).await {
            panic!("{name}: {error}");
        }
    }
}

#[tokio::test]
async fn encrypted_key_without_passphrase_asks_for_it() {
    let port = start_server("host_a", ALL_METHODS).await;
    let dir = TempDir::new("needs-pass");
    let config = Config { key_file: Some(fixture("id_ed25519_pass")), ..config(port, &dir) };
    let error = Connection::open(&config, accept_all()).await.err().unwrap();
    assert!(matches!(error, Error::KeyNeedsPassphrase), "{error}");
}

#[tokio::test]
async fn a_missing_key_file_falls_back_to_the_password() {
    let port = start_server("host_a", ALL_METHODS).await;
    let dir = TempDir::new("missing-key");
    let missing = dir.0.join("id_de_outra_maquina");
    let with_password =
        Config { key_file: Some(missing.clone()), password: Some(PASSWORD.into()), ..config(port, &dir) };
    Connection::open(&with_password, accept_all()).await.unwrap();

    let key_only = Config { key_file: Some(missing), ..config(port, &dir) };
    let error = Connection::open(&key_only, accept_all()).await.err().unwrap();
    let Error::AuthFailed { tried, .. } = &error else { panic!("{error}") };
    assert!(
        matches!(&tried[..], [Attempt::KeyUnreadable { path, .. }] if path.ends_with("id_de_outra_maquina")),
        "{tried:?}"
    );
}

#[tokio::test]
async fn host_key_is_asked_once_and_refused_when_it_changes() {
    let dir = TempDir::new("host-key");
    let asked = Arc::new(AtomicUsize::new(0));

    let port = start_server("host_a", ALL_METHODS).await;
    let config = Config { password: Some(PASSWORD.into()), ..config(port, &dir) };
    let refused = Connection::open(&config, prompt(false, Arc::clone(&asked))).await.err().unwrap();
    assert!(matches!(refused, Error::HostKeyRejected(_)), "{refused}");
    Connection::open(&config, prompt(true, Arc::clone(&asked))).await.unwrap();
    Connection::open(&config, prompt(true, Arc::clone(&asked))).await.unwrap();
    assert_eq!(asked.load(Ordering::Relaxed), 2);
    let recorded = std::fs::read_to_string(&config.known_hosts).unwrap();
    assert!(recorded.trim_start().starts_with(&format!("[127.0.0.1]:{port} ssh-ed25519 ")), "{recorded}");

    // Another server answering on the same host and port.
    let other_port = start_server("host_b", ALL_METHODS).await;
    std::fs::write(&config.known_hosts, recorded.replace(&format!(":{port} "), &format!(":{other_port} ")))
        .unwrap();
    let config = Config { port: other_port, ..config };
    let changed = Connection::open(&config, prompt(true, Arc::clone(&asked))).await.err().unwrap();
    assert!(matches!(changed, Error::HostKeyChanged { .. }), "{changed}");
    assert_eq!(asked.load(Ordering::Relaxed), 2);
}

/// accept-new: only the first key goes in without a question; a changed
/// one is refused all the same.
#[tokio::test]
async fn a_new_host_key_is_recorded_without_asking_and_a_changed_one_refused() {
    let dir = TempDir::new("accept-new");
    let asked = Arc::new(AtomicUsize::new(0));

    let port = start_server("host_a", ALL_METHODS).await;
    let config = Config { password: Some(PASSWORD.into()), accept_new_host_keys: true, ..config(port, &dir) };
    Connection::open(&config, prompt(false, Arc::clone(&asked))).await.unwrap();
    let recorded = std::fs::read_to_string(&config.known_hosts).unwrap();
    assert!(recorded.trim_start().starts_with(&format!("[127.0.0.1]:{port} ssh-ed25519 ")), "{recorded}");

    let other_port = start_server("host_b", ALL_METHODS).await;
    let moved = recorded.replace(&format!(":{port} "), &format!(":{other_port} "));
    std::fs::write(&config.known_hosts, &moved).unwrap();
    let config = Config { port: other_port, ..config };
    let changed = Connection::open(&config, prompt(true, Arc::clone(&asked))).await.err().unwrap();
    assert!(matches!(changed, Error::HostKeyChanged { .. }), "{changed}");
    assert_eq!(asked.load(Ordering::Relaxed), 0);
    assert_eq!(std::fs::read_to_string(&config.known_hosts).unwrap(), moved, "the recorded key stays");
}

/// A host the system `ssh` knows by another key, never opened by Trinect:
/// accept-new does not record the offered key on its own, the user is asked.
#[tokio::test]
async fn accept_new_asks_when_the_system_ssh_knows_another_key() {
    let dir = TempDir::new("accept-new-system");
    let asked = Arc::new(AtomicUsize::new(0));
    let port = start_server("host_a", ALL_METHODS).await;
    let system = dir.0.join("system_known_hosts");
    let other_key = std::fs::read_to_string(fixture("host_b.pub")).unwrap();
    std::fs::write(&system, format!("[127.0.0.1]:{port} {other_key}")).unwrap();
    let config = Config {
        password: Some(PASSWORD.into()),
        system_known_hosts: Some(system),
        accept_new_host_keys: true,
        ..config(port, &dir)
    };

    let refused = Connection::open(&config, prompt(false, Arc::clone(&asked))).await.err().unwrap();
    assert!(matches!(refused, Error::HostKeyRejected(_)), "{refused}");
    assert_eq!(asked.load(Ordering::Relaxed), 1);
    assert!(!config.known_hosts.exists(), "nothing recorded");

    Connection::open(&config, prompt(true, Arc::clone(&asked))).await.unwrap();
    assert_eq!(asked.load(Ordering::Relaxed), 2);
    let recorded = std::fs::read_to_string(&config.known_hosts).unwrap();
    assert!(recorded.contains(&format!("[127.0.0.1]:{port} ssh-ed25519 ")), "{recorded}");
}

/// The wall opens several machines at once: each unknown host key waits in
/// the app's queue, past the connect timeout, until its turn is answered.
#[tokio::test]
async fn two_host_key_questions_wait_their_turn() {
    let dir = TempDir::new("two-questions");
    let (tx, mut questions) = tokio::sync::mpsc::unbounded_channel();
    let queued: trinect_ssh::HostKeyPrompt = Arc::new(move |question| {
        let (reply, answer) = tokio::sync::oneshot::channel();
        tx.send((question, reply)).unwrap();
        Box::pin(async move { answer.await.unwrap_or(false) })
    });
    let open = |host_key: &'static str| {
        let (dir, queued) = (dir.0.clone(), Arc::clone(&queued));
        tokio::spawn(async move {
            let port = start_server(host_key, ALL_METHODS).await;
            let config = Config {
                password: Some(PASSWORD.into()),
                port,
                use_agent: false,
                known_hosts: dir.join(format!("known_hosts_{host_key}")),
                system_known_hosts: None,
                connect_timeout: Duration::from_millis(300),
                ..Config::new("127.0.0.1", USER).unwrap()
            };
            Connection::open(&config, queued).await.map(drop)
        })
    };
    let (first, second) = (open("host_a"), open("host_b"));
    let (_, first_reply) = questions.recv().await.unwrap();
    let (_, second_reply) = questions.recv().await.unwrap();
    // Both are asked before either is answered; the second waits longer
    // than the connect timeout.
    tokio::time::sleep(Duration::from_millis(500)).await;
    first_reply.send(true).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    second_reply.send(true).unwrap();
    first.await.unwrap().unwrap();
    second.await.unwrap().unwrap();
}

#[tokio::test]
async fn host_key_trusted_by_the_system_ssh_is_not_asked() {
    let dir = TempDir::new("system-known-hosts");
    let asked = Arc::new(AtomicUsize::new(0));
    let port = start_server("host_a", ALL_METHODS).await;
    let system = dir.0.join("system_known_hosts");
    let config = Config {
        password: Some(PASSWORD.into()),
        system_known_hosts: Some(system.clone()),
        ..config(port, &dir)
    };
    let line = |name: &str| {
        let key = std::fs::read_to_string(fixture(&format!("{name}.pub"))).unwrap();
        format!("[127.0.0.1]:{port} {key}")
    };

    // Another key for the host in the system file does not vouch for this one.
    std::fs::write(&system, line("host_b")).unwrap();
    let refused = Connection::open(&config, prompt(false, Arc::clone(&asked))).await.err().unwrap();
    assert!(matches!(refused, Error::HostKeyRejected(_)), "{refused}");
    assert_eq!(asked.load(Ordering::Relaxed), 1);

    std::fs::write(&system, line("host_a")).unwrap();
    Connection::open(&config, prompt(false, Arc::clone(&asked))).await.unwrap();
    assert_eq!(asked.load(Ordering::Relaxed), 1);
    // Recorded in Trinect's own file, which then catches a change.
    let recorded = std::fs::read_to_string(&config.known_hosts).unwrap();
    assert!(recorded.contains(&format!("[127.0.0.1]:{port} ssh-ed25519 ")), "{recorded}");
    assert_eq!(std::fs::read_to_string(&system).unwrap(), line("host_a"), "the system file is only read");
}

#[tokio::test]
async fn link_reuses_and_replaces_the_connection() {
    let port = start_server("host_a", ALL_METHODS).await;
    let echo = start_echo().await;
    let dir = TempDir::new("link");
    let config = Config { password: Some(PASSWORD.into()), ..config(port, &dir) };
    let link = Link::new(config, accept_all());

    let first = link.connection().await.unwrap();
    let again = link.connection().await.unwrap();
    assert!(first.same_as(&again));
    let mut tunnel = link.tunnel("127.0.0.1", echo, Duration::from_secs(1)).await.unwrap();
    tunnel.write_all(b"x").await.unwrap();
    let mut byte = [0u8; 1];
    tunnel.read_exact(&mut byte).await.unwrap();

    first.close().await;
    // The session task ends shortly after the disconnect is sent.
    tokio::time::timeout(Duration::from_secs(2), async {
        while !first.is_closed() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let replaced = link.connection().await.unwrap();
    assert!(!replaced.same_as(&first));
    assert_echo(&replaced, echo).await;
}

#[tokio::test]
async fn link_keeps_a_responsive_connection_when_the_target_hangs() {
    let port = start_server("host_a", ALL_METHODS).await;
    let echo = start_echo().await;
    let dir = TempDir::new("link-hang");
    let config = Config { password: Some(PASSWORD.into()), ..config(port, &dir) };
    let link = Link::new(config, accept_all());

    let first = link.connection().await.unwrap();
    for _ in 0..3 {
        let error = link.tunnel("127.0.0.1", HANGING_PORT, Duration::from_millis(300)).await.err().unwrap();
        assert!(matches!(error, Error::Timeout(_)), "{error}");
        assert!(error.is_retryable());
    }
    assert!(link.connection().await.unwrap().same_as(&first));
    let mut tunnel = link.tunnel("127.0.0.1", echo, Duration::from_secs(1)).await.unwrap();
    tunnel.write_all(b"x").await.unwrap();
    tunnel.read_exact(&mut [0u8; 1]).await.unwrap();
}

/// Forwards to `target`. Once `frozen` is set, the first connection stops
/// passing bytes, like a link that died silently; later ones still pass.
async fn freezing_proxy(target: u16) -> (u16, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let frozen = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&frozen);
    tokio::spawn(async move {
        let mut first = true;
        loop {
            let (client, _) = listener.accept().await.unwrap();
            let server = TcpStream::connect(("127.0.0.1", target)).await.unwrap();
            let freezes = first.then(|| Arc::clone(&flag));
            first = false;
            let (client_read, client_write) = client.into_split();
            let (server_read, server_write) = server.into_split();
            tokio::spawn(pipe(client_read, server_write, freezes.clone()));
            tokio::spawn(pipe(server_read, client_write, freezes));
        }
    });
    (port, frozen)
}

async fn pipe(mut from: OwnedReadHalf, mut to: OwnedWriteHalf, frozen: Option<Arc<AtomicBool>>) {
    let mut buffer = [0u8; 4096];
    while let Ok(read @ 1..) = from.read(&mut buffer).await {
        if frozen.as_ref().is_some_and(|frozen| frozen.load(Ordering::SeqCst)) {
            std::future::pending::<()>().await;
        }
        if to.write_all(&buffer[..read]).await.is_err() {
            break;
        }
    }
}

#[tokio::test]
async fn replaced_connection_still_times_out_a_hanging_target() {
    let (port, frozen) = freezing_proxy(start_server("host_a", ALL_METHODS).await).await;
    let dir = TempDir::new("link-hang-replaced");
    let config = Config { password: Some(PASSWORD.into()), ..config(port, &dir) };
    let link = Link::new(config, accept_all());

    let first = link.connection().await.unwrap();
    // The keepalive goes unanswered, so the link replaces the connection
    // and asks the hanging target again.
    frozen.store(true, Ordering::SeqCst);
    let tunnel = link.tunnel("127.0.0.1", HANGING_PORT, Duration::from_millis(300));
    let error = tokio::time::timeout(Duration::from_secs(10), tunnel).await.unwrap().err().unwrap();
    assert!(matches!(error, Error::Timeout(_)), "{error}");
    assert!(!link.connection().await.unwrap().same_as(&first));
}

/// Forwards to `target`; while `paused` is set no byte passes either way,
/// and they all pass once it is cleared, like a link that stalls.
async fn pausing_proxy(target: u16) -> (u16, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let paused = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&paused);
    tokio::spawn(async move {
        loop {
            let (client, _) = listener.accept().await.unwrap();
            let server = TcpStream::connect(("127.0.0.1", target)).await.unwrap();
            let (client_read, client_write) = client.into_split();
            let (server_read, server_write) = server.into_split();
            tokio::spawn(stalling_pipe(client_read, server_write, Arc::clone(&flag)));
            tokio::spawn(stalling_pipe(server_read, client_write, Arc::clone(&flag)));
        }
    });
    (port, paused)
}

async fn stalling_pipe(mut from: OwnedReadHalf, mut to: OwnedWriteHalf, paused: Arc<AtomicBool>) {
    let mut buffer = [0u8; 4096];
    while let Ok(read @ 1..) = from.read(&mut buffer).await {
        while paused.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        if to.write_all(&buffer[..read]).await.is_err() {
            break;
        }
    }
}

#[tokio::test]
async fn a_few_silent_seconds_keep_the_connection() {
    let (port, paused) = pausing_proxy(start_server("host_a", ALL_METHODS).await).await;
    let echo = start_echo().await;
    let dir = TempDir::new("stall");
    let config = Config { password: Some(PASSWORD.into()), ..config(port, &dir) };
    let connection = Connection::open(&config, accept_all()).await.unwrap();

    // `docker pause` of the server for 4 s ended the connection, and with
    // it every shell of the session.
    paused.store(true, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(!connection.is_closed());
    paused.store(false, Ordering::SeqCst);
    assert_echo(&connection, echo).await;
    assert!(!connection.is_closed());
}

#[tokio::test]
async fn silent_server_times_out() {
    // Accepts TCP and never sends the SSH banner, like a frozen host.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let _held = listener.accept().await;
        std::future::pending::<()>().await;
    });
    let dir = TempDir::new("silent");
    let config = Config { connect_timeout: Duration::from_millis(300), ..config(port, &dir) };
    let error = Connection::open(&config, accept_all()).await.err().unwrap();
    assert!(matches!(error, Error::Timeout(_)), "{error}");
}

#[tokio::test]
async fn host_key_question_is_not_cut_by_the_timeout() {
    let port = start_server("host_a", ALL_METHODS).await;
    let dir = TempDir::new("slow-answer");
    let config = Config {
        password: Some(PASSWORD.into()),
        connect_timeout: Duration::from_millis(200),
        ..config(port, &dir)
    };
    let slow: trinect_ssh::HostKeyPrompt = Arc::new(|_| {
        Box::pin(async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            true
        })
    });
    Connection::open(&config, slow).await.unwrap();
}

// The jump itself is covered against OpenSSH in tests/jump.rs: the
// in-process russh server garbles a second SSH handshake run through its
// direct-tcpip channel.
#[tokio::test]
async fn local_forward_carries_sockets_until_dropped() {
    let port = start_server("host_a", ALL_METHODS).await;
    let echo = start_echo().await;
    let dir = TempDir::new("forward");
    let config = Config { password: Some(PASSWORD.into()), ..config(port, &dir) };
    let connection = Connection::open(&config, accept_all()).await.unwrap();

    let listen = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
    let forward = connection.forward(Direction::Local, listen, "127.0.0.1", echo).await.unwrap();
    assert!(matches!(
        connection.forward(Direction::Local, listen, "127.0.0.1", echo).await,
        Err(Error::PortInUse(busy)) if busy == listen
    ));
    let mut socket = TcpStream::connect(("127.0.0.1", listen)).await.unwrap();
    socket.write_all(b"ping").await.unwrap();
    let mut reply = [0u8; 4];
    socket.read_exact(&mut reply).await.unwrap();
    assert_eq!(&reply, b"ping");
    drop(forward);
    tokio::task::yield_now().await;
    assert!(TcpStream::connect(("127.0.0.1", listen)).await.is_err());
}

#[tokio::test]
async fn forward_on_a_replaced_connection_is_stale_and_starts_again() {
    let port = start_server("host_a", ALL_METHODS).await;
    let echo = start_echo().await;
    let dir = TempDir::new("forward-stale");
    let config = Config { password: Some(PASSWORD.into()), ..config(port, &dir) };
    let link = Link::new(config, accept_all());

    let first = link.connection().await.unwrap();
    let listen = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
    let forward = first.forward(Direction::Local, listen, "127.0.0.1", echo).await.unwrap();
    assert!(!forward.is_stale(&link));

    first.close().await;
    tokio::time::timeout(Duration::from_secs(2), async {
        while !first.is_closed() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    // The Ports dialog showed it as active while it refused every socket.
    assert!(forward.is_stale(&link));
    forward.stop().await;

    let fresh = link.connection().await.unwrap();
    let again = fresh.forward(Direction::Local, listen, "127.0.0.1", echo).await.unwrap();
    assert!(!again.is_stale(&link));
    let mut socket = TcpStream::connect(("127.0.0.1", listen)).await.unwrap();
    socket.write_all(b"ping").await.unwrap();
    let mut reply = [0u8; 4];
    socket.read_exact(&mut reply).await.unwrap();
    assert_eq!(&reply, b"ping");
}
