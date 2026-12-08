//! In-process russh server and helpers shared by the integration tests. The
//! keys in `fixtures/keys` exist only for these tests; the protected ones use
//! the passphrase `frase de teste`.

#![allow(dead_code)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use russh::keys::PublicKey;
use russh::server::{self, Auth, ChannelOpenHandle, Msg, Session};
use russh::{Channel, ChannelId, MethodKind, MethodSet, Pty};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use trinect_ssh::{Config, Connection, HostKeyPrompt};

pub const USER: &str = "ops";
pub const PASSWORD: &str = "secret";
pub const PASSPHRASE: &str = "frase de teste";

/// Through the crate folder's parent, so the tests of `trinect`, which
/// include this module, find the keys too.
pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../trinect-ssh/tests/fixtures/keys").join(name)
}

pub fn public_key(name: &str) -> PublicKey {
    russh::keys::load_public_key(fixture(&format!("{name}.pub"))).unwrap()
}

#[derive(Clone)]
pub struct TestServer {
    authorized: Vec<PublicKey>,
    /// Whether the PTY of each channel echoes its input, as a terminal does
    /// unless the client turned `ECHO` off.
    echo: HashMap<ChannelId, bool>,
    /// The channels of a fake `sudo` and the prompt each one showed.
    sudo: HashMap<ChannelId, Sudo>,
}

#[derive(Clone)]
enum Sudo {
    /// Waits for the password after showing this prompt.
    Asking(String),
    /// Runs without asking, like `NOPASSWD`; any input shows as `stdin:`.
    Running,
}

impl server::Handler for TestServer {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(if user == USER && password == PASSWORD { Auth::Accept } else { Auth::reject() })
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        let known =
            self.authorized.iter().any(|authorized| authorized.key_data() == key.public_key.key_data());
        Ok(if user == USER && known { Auth::Accept } else { Auth::reject() })
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        user: &str,
        _submethods: &str,
        response: Option<server::Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        let Some(mut response) = response else {
            return Ok(Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: vec![("Password: ".into(), false)].into(),
            });
        };
        let answer = response.next();
        Ok(if user == USER && answer.as_deref() == Some(PASSWORD.as_bytes()) {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    /// Stands in for a login shell: reports the PTY and every size change,
    /// echoes input and exits with code 3 on `exit`.
    async fn pty_request(
        &mut self,
        channel: ChannelId,
        term: &str,
        cols: u32,
        rows: u32,
        _width: u32,
        _height: u32,
        modes: &[(Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.echo.insert(channel, !modes.contains(&(Pty::ECHO, 0)));
        session.channel_success(channel)?;
        session.data(channel, format!("pty {term} {cols}x{rows}\r\n").into_bytes())?;
        Ok(())
    }

    /// A script in place of a shell: `yes N` writes N bytes, `sudo x` asks
    /// for the password with the prompt of a leading `export SUDO_PROMPT=P; `
    /// and then prints `x`, and `sudo nopasswd x` prints `x` without asking,
    /// staying open a while to show any input it gets.
    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        let command = String::from_utf8_lossy(data).into_owned();
        let (prompt, command) = match command.strip_prefix("export SUDO_PROMPT=") {
            Some(rest) => {
                let (prompt, command) = rest.split_once("; ").unwrap();
                (prompt.to_string(), command.to_string())
            }
            None => ("Password: ".to_string(), command),
        };
        let handle = session.handle();
        if let Some(size) = command.strip_prefix("yes ") {
            let size: usize = size.parse().unwrap();
            tokio::spawn(async move {
                let mut left = size;
                while left > 0 {
                    let chunk = left.min(32 * 1024);
                    handle.data(channel, vec![b'y'; chunk]).await.unwrap();
                    left -= chunk;
                }
                finish(&handle, channel, 0).await;
            });
        } else if let Some(rest) = command.strip_prefix("sudo ") {
            if let Some(print) = rest.strip_prefix("nopasswd ") {
                self.sudo.insert(channel, Sudo::Running);
                session.data(channel, print.as_bytes().to_vec())?;
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    finish(&handle, channel, 0).await;
                });
            } else {
                self.sudo.insert(channel, Sudo::Asking(format!("{prompt}\n{rest}")));
                session.data(channel, prompt.as_bytes().to_vec())?;
            }
        } else {
            session.data(channel, command.into_bytes())?;
            session.exit_status_request(channel, 0)?;
            session.close(channel)?;
        }
        Ok(())
    }

    async fn shell_request(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        Ok(())
    }

    async fn window_change_request(
        &mut self,
        channel: ChannelId,
        cols: u32,
        rows: u32,
        _width: u32,
        _height: u32,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.data(channel, format!("size {cols}x{rows}\r\n").into_bytes())?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some(sudo) = self.sudo.get(&channel).cloned() {
            if self.echo.get(&channel).copied().unwrap_or(false) {
                session.data(channel, data.to_vec())?;
            }
            match sudo {
                Sudo::Running => session.data(channel, [b"stdin:", data].concat())?,
                Sudo::Asking(script) => {
                    let (prompt, print) = script.split_once('\n').unwrap();
                    if data == format!("{PASSWORD}\n").as_bytes() {
                        session.data(channel, format!("\r\n{print}").into_bytes())?;
                        session.exit_status_request(channel, 0)?;
                        session.close(channel)?;
                    } else {
                        session.data(channel, format!("\r\nSorry, try again.\r\n{prompt}").into_bytes())?;
                    }
                }
            }
            return Ok(());
        }
        if data == b"exit\r" {
            session.exit_status_request(channel, 3)?;
            session.close(channel)?;
        } else {
            session.data(channel, data.to_vec())?;
        }
        Ok(())
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if port == u32::from(HANGING_PORT) {
            // Never answers, like sshd waiting on a target whose accept queue
            // is full, while the connection itself stays responsive.
            tokio::spawn(async move {
                std::future::pending::<()>().await;
                drop(reply);
            });
            return Ok(());
        }
        let Ok(mut target) = TcpStream::connect((host, port as u16)).await else {
            reply.reject(russh::ChannelOpenFailure::ConnectFailed).await;
            return Ok(());
        };
        reply.accept().await;
        tokio::spawn(async move {
            let mut stream = channel.into_stream();
            let _ = tokio::io::copy_bidirectional(&mut stream, &mut target).await;
        });
        Ok(())
    }
}

async fn finish(handle: &server::Handle, channel: ChannelId, code: u32) {
    let _ = handle.exit_status_request(channel, code).await;
    let _ = handle.close(channel).await;
}

/// Direct-tcpip channels to this port never get an answer.
pub const HANGING_PORT: u16 = 1;

/// Serves SSH on a local port with `host_key` and the given methods.
pub async fn start_server(host_key: &str, methods: &[MethodKind]) -> u16 {
    start_server_with_limit(host_key, methods, server::Config::default().max_auth_attempts).await
}

/// As `start_server`, dropping the connection after `max_auth_attempts`
/// refused attempts, as OpenSSH's `MaxAuthTries`.
pub async fn start_server_with_limit(
    host_key: &str,
    methods: &[MethodKind],
    max_auth_attempts: usize,
) -> u16 {
    let config = Arc::new(server::Config {
        keys: vec![russh::keys::load_secret_key(fixture(host_key), None).unwrap()],
        methods: MethodSet::from(methods),
        max_auth_attempts,
        auth_rejection_time: Duration::from_millis(1),
        auth_rejection_time_initial: Some(Duration::ZERO),
        ..server::Config::default()
    });
    let handler = TestServer {
        authorized: ["id_ed25519", "id_ed25519_pass", "id_rsa", "id_rsa_pem", "id_ecdsa_pass"]
            .iter()
            .map(|name| public_key(name))
            .collect(),
        echo: HashMap::new(),
        sudo: HashMap::new(),
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let handler = handler.clone();
            let config = Arc::clone(&config);
            tokio::spawn(async move {
                if let Ok(session) = server::run_stream(config, stream, handler).await {
                    let _ = session.await;
                }
            });
        }
    });
    port
}

pub const ALL_METHODS: &[MethodKind] =
    &[MethodKind::Password, MethodKind::PublicKey, MethodKind::KeyboardInteractive];

/// Echoes every byte back, standing in for the VNC server behind the tunnel.
pub async fn start_echo() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let (mut read, mut write) = stream.split();
                let _ = tokio::io::copy(&mut read, &mut write).await;
            });
        }
    });
    port
}

pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(name: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("trinect-ssh-{name}-{}-{unique}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn config(port: u16, known_hosts: &TempDir) -> Config {
    Config {
        port,
        use_agent: false,
        known_hosts: known_hosts.0.join("known_hosts"),
        // Keys the developer's own `ssh` trusts must not answer the
        // questions the tests count.
        system_known_hosts: None,
        ..Config::new("127.0.0.1", USER).unwrap()
    }
}

/// Answers `accept` and counts the questions.
pub fn prompt(accept: bool, asked: Arc<AtomicUsize>) -> HostKeyPrompt {
    Arc::new(move |_| {
        asked.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move { accept })
    })
}

pub fn accept_all() -> HostKeyPrompt {
    prompt(true, Arc::new(AtomicUsize::new(0)))
}

pub async fn assert_echo(connection: &Connection, echo_port: u16) {
    let mut tunnel = connection.tunnel("127.0.0.1", echo_port).await.unwrap();
    tunnel.write_all(b"RFB 003.008\n").await.unwrap();
    let mut reply = [0u8; 12];
    tunnel.read_exact(&mut reply).await.unwrap();
    assert_eq!(&reply, b"RFB 003.008\n");
}
