//! SSH client for Trinect, independent of any GUI toolkit.
//!
//! One [`Connection`] per host carries the VNC tunnel, the terminals and SFTP
//! as separate channels. [`Link`] keeps that connection alive across network
//! drops for all of them.

mod agent;
mod exec;
mod forward;
pub mod known_hosts;
pub mod sftp;
mod shell;
pub mod transfer;

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use russh::client::{self, AuthResult, Handle, KeyboardInteractiveAuthResponse, Msg};
use russh::keys::{Algorithm, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{ChannelStream, MethodKind, MethodSet};
use tokio::net::TcpStream;
use tokio::sync::Mutex;

pub use exec::{Exec, ExecOutput, OUTPUT_LIMIT};
pub use forward::{Direction, Forwarding};
pub use known_hosts::HostKeyStatus;
pub use sftp::{Entry, EntryKind, Sftp, Stamp};
pub use shell::{PtySize, ShellReader, ShellWriter};
pub use transfer::Transfers;

/// A byte stream to a TCP port reached from the SSH server, without a local
/// listening socket.
pub type Tunnel = ChannelStream<Msg>;

/// The variants carry their data, so the app words each message in the
/// language of its interface; `Display` is the English text, for logs and
/// tests.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("SSH: {0}")]
    Ssh(#[from] russh::Error),
    #[error("SFTP: {0}")]
    Sftp(#[from] russh_sftp::client::error::Error),
    #[error("key: {0}")]
    Key(#[from] russh::keys::Error),
    #[error("the private key needs a passphrase")]
    KeyNeedsPassphrase,
    #[error("timed out connecting to {0}")]
    Timeout(String),
    #[error(
        "the host key of {host} changed: offered {offered}, recorded {}; connection refused",
        recorded.join(", ")
    )]
    HostKeyChanged { host: String, algorithm: String, offered: String, recorded: Vec<String> },
    #[error("host key of {0} refused")]
    HostKeyRejected(String),
    #[error("host certificates are not supported")]
    HostCertificate,
    #[error("no known_hosts file: set HOME or APPDATA")]
    NoKnownHostsPath,
    #[error("the server refused to open {0}")]
    Refused(String),
    #[error("jump {via}: {source}")]
    Jump { via: String, source: Box<Error> },
    #[error("port {0} already in use")]
    PortInUse(u16),
    #[error(
        "authentication refused for {user}; tried: {}",
        tried.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")
    )]
    AuthFailed { user: String, tried: Vec<Attempt> },
}

/// One step of the login that did not get in, in the order tried.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Attempt {
    #[error("SSH_AUTH_SOCK not set")]
    AgentNotSet,
    #[error("agent unavailable ({0})")]
    AgentUnavailable(String),
    #[error("key {} not read: {reason}", path.display())]
    KeyUnreadable { path: PathBuf, reason: String },
    #[error("key {} refused", .0.display())]
    KeyRefused(PathBuf),
    #[error("password refused")]
    PasswordRefused,
    #[error("keyboard-interactive refused")]
    KeyboardInteractiveRefused,
    #[error("no agent key accepted")]
    AgentKeysRefused,
    #[error("the server closed the connection: too many attempts (MaxAuthTries)")]
    EndedByServer,
    #[error("no credentials given")]
    NoCredentials,
}

/// Why the server refused an SFTP request, for a message in the user's
/// language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpRefusal {
    Missing,
    Denied,
    Unsupported,
    /// `SSH_FX_FAILURE`: the server gives no reason, as for a folder that
    /// already exists or is not empty.
    Failure,
}

impl Error {
    /// The answer of the server when it refused an SFTP request.
    pub fn sftp_refusal(&self) -> Option<SftpRefusal> {
        use russh_sftp::protocol::StatusCode;
        match self {
            Error::Sftp(russh_sftp::client::error::Error::Status(status)) => match status.status_code {
                StatusCode::NoSuchFile => Some(SftpRefusal::Missing),
                StatusCode::PermissionDenied => Some(SftpRefusal::Denied),
                StatusCode::OpUnsupported => Some(SftpRefusal::Unsupported),
                StatusCode::Failure => Some(SftpRefusal::Failure),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether trying again later may work: network trouble, as opposed to
    /// a refused host key or login, or a key that needs a passphrase.
    pub fn is_retryable(&self) -> bool {
        match self {
            // A status reply is the server's answer, such as permission denied.
            Error::Sftp(russh_sftp::client::error::Error::Status(_)) => false,
            Error::Io(_) | Error::Ssh(_) | Error::Timeout(_) | Error::Refused(_) | Error::Sftp(_) => true,
            Error::Jump { source, .. } => source.is_retryable(),
            _ => false,
        }
    }
}

/// Credentials are tried in this order: the agent's copy of the key file,
/// the key file, the password (also answered to keyboard-interactive
/// prompts, which PAM-only servers use), then the other agent keys; with
/// neither key file nor password, the agent keys alone.
#[derive(Clone)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: Option<String>,
    pub key_file: Option<PathBuf>,
    pub key_passphrase: Option<String>,
    pub use_agent: bool,
    pub known_hosts: PathBuf,
    /// The system `ssh`'s `known_hosts`, read only: a key it already trusts
    /// is accepted without asking.
    pub system_known_hosts: Option<PathBuf>,
    /// A host key never seen is recorded and accepted without asking, as
    /// `StrictHostKeyChecking=accept-new`; a key that differs from the
    /// recorded one is still refused, and one that differs from the key in
    /// `system_known_hosts` still goes to the prompt.
    pub accept_new_host_keys: bool,
    /// Covers TCP connect, key exchange and authentication, but not the time
    /// the user takes to answer the host key question.
    pub connect_timeout: Duration,
    /// The host this one is reached through (ProxyJump): the TCP connection
    /// to `host:port` becomes a channel of the connection to the jump.
    pub jump: Option<Box<Config>>,
}

/// Unanswered keepalives a connection survives, sent this far apart: about
/// 35 seconds of silence end it.
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(5);
const KEEPALIVE_MAX: usize = 6;

/// `connect_timeout` of a new `Config`.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

impl Config {
    /// Port 22, agent on, Trinect's own `known_hosts` and the system's.
    pub fn new(host: impl Into<String>, user: impl Into<String>) -> Result<Self, Error> {
        Ok(Self {
            host: host.into(),
            port: 22,
            user: user.into(),
            password: None,
            key_file: None,
            key_passphrase: None,
            use_agent: true,
            known_hosts: known_hosts::default_path().ok_or(Error::NoKnownHostsPath)?,
            system_known_hosts: known_hosts::system_path(),
            accept_new_host_keys: false,
            connect_timeout: CONNECT_TIMEOUT,
            jump: None,
        })
    }
}

/// A host key seen for the first time, for the user to accept or refuse.
#[derive(Debug, Clone)]
pub struct UnknownHostKey {
    /// The protocol the key secures: "SSH", or "VNC" for an RSA-AES server.
    pub protocol: &'static str,
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    pub fingerprint: String,
}

/// Asks the user about an unknown host key; `true` records and accepts it.
pub type HostKeyPrompt =
    Arc<dyn Fn(UnknownHostKey) -> Pin<Box<dyn Future<Output = bool> + Send>> + Send + Sync>;

struct ClientHandler {
    host: String,
    port: u16,
    known_hosts: PathBuf,
    system_known_hosts: Option<PathBuf>,
    accept_new: bool,
    prompt: HostKeyPrompt,
    remote_forwards: forward::RemoteMap,
    /// Set once the user is asked, which lifts the handshake timeout.
    asked: Arc<AtomicBool>,
}

impl ClientHandler {
    /// What the system `ssh`'s file says of `key`; a file that cannot be read
    /// says nothing.
    fn system_status(&self, key: &PublicKey) -> Option<HostKeyStatus> {
        let path = self.system_known_hosts.as_deref()?;
        known_hosts::check(path, &self.host, self.port, key).ok()
    }
}

impl client::Handler for ClientHandler {
    type Error = Error;

    async fn check_server_key(&mut self, offered: &PublicKeyOrCertificate) -> Result<bool, Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = offered else {
            return Err(Error::HostCertificate);
        };
        let system = self.system_status(key);
        match known_hosts::check(&self.known_hosts, &self.host, self.port, key)? {
            HostKeyStatus::Known => Ok(true),
            HostKeyStatus::Changed { recorded } => Err(Error::HostKeyChanged {
                host: self.host.clone(),
                algorithm: key.algorithm().to_string(),
                offered: known_hosts::fingerprint(key),
                recorded,
            }),
            // A key the system `ssh` was already told to trust needs no
            // second question; it is recorded here so a later change is
            // still caught.
            HostKeyStatus::Unknown if system == Some(HostKeyStatus::Known) => {
                known_hosts::learn(&self.known_hosts, &self.host, self.port, key)?;
                Ok(true)
            }
            // The system `ssh` knows the host by another key: accept-new does
            // not settle that alone, the user is asked.
            HostKeyStatus::Unknown
                if self.accept_new && !matches!(system, Some(HostKeyStatus::Changed { .. })) =>
            {
                known_hosts::learn(&self.known_hosts, &self.host, self.port, key)?;
                log::info!(
                    "new host key of {}:{} recorded: {} {}",
                    self.host,
                    self.port,
                    key.algorithm(),
                    known_hosts::fingerprint(key)
                );
                Ok(true)
            }
            HostKeyStatus::Unknown => {
                let question = UnknownHostKey {
                    protocol: "SSH",
                    host: self.host.clone(),
                    port: self.port,
                    algorithm: key.algorithm().to_string(),
                    fingerprint: known_hosts::fingerprint(key),
                };
                self.asked.store(true, Ordering::Relaxed);
                if (self.prompt)(question).await {
                    known_hosts::learn(&self.known_hosts, &self.host, self.port, key)?;
                    Ok(true)
                } else {
                    Err(Error::HostKeyRejected(self.host.clone()))
                }
            }
        }
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<Msg>,
        _connected_address: &str,
        connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Error> {
        forward::accept_remote(&self.remote_forwards, channel, connected_port, reply).await;
        Ok(())
    }
}

/// An authenticated SSH connection. Clones share it; it closes when the last
/// clone is dropped or the server goes away.
#[derive(Clone)]
pub struct Connection {
    handle: Arc<Handle<ClientHandler>>,
    remote_forwards: forward::RemoteMap,
    /// Keeps the connection to the jump host open while this one lives.
    via: Option<Box<Connection>>,
}

impl Connection {
    pub async fn open(config: &Config, prompt: HostKeyPrompt) -> Result<Self, Error> {
        let target = format!("{}:{}", config.host, config.port);
        let Some(jump) = &config.jump else {
            let tcp = tokio::time::timeout(
                config.connect_timeout,
                TcpStream::connect((config.host.as_str(), config.port)),
            )
            .await
            .map_err(|_| Error::Timeout(target.clone()))??;
            tcp.set_nodelay(true)?;
            return Self::over(tcp, config, prompt, None).await;
        };
        let jump_error = |source: Error| Error::Jump {
            via: format!("{}:{}", jump.host, jump.port),
            source: Box::new(source),
        };
        let via = Box::pin(Self::open(jump, Arc::clone(&prompt))).await.map_err(jump_error)?;
        let channel = tokio::time::timeout(config.connect_timeout, via.tunnel(&config.host, config.port))
            .await
            .map_err(|_| Error::Timeout(target.clone()))??;
        Self::over(channel, config, prompt, Some(via)).await
    }

    /// Key exchange and authentication over a stream already open to the
    /// server: a TCP socket, or a channel of the jump connection.
    async fn over<S>(
        stream: S,
        config: &Config,
        prompt: HostKeyPrompt,
        via: Option<Connection>,
    ) -> Result<Self, Error>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let target = format!("{}:{}", config.host, config.port);
        let ssh_config = Arc::new(client::Config {
            // The terminals and SFTP share this connection, and a shell
            // whose connection ends gets SIGHUP: a pause of a few seconds
            // (Wi-Fi roaming, a saturated uplink) must not end it. A dead
            // link for the screen is found sooner by `Link::tunnel`, which
            // pings when the VNC watchdog dials again.
            keepalive_interval: Some(KEEPALIVE_INTERVAL),
            keepalive_max: KEEPALIVE_MAX,
            nodelay: true,
            ..client::Config::default()
        });
        let asked = Arc::new(AtomicBool::new(false));
        let remote_forwards = forward::RemoteMap::default();
        let handler = ClientHandler {
            host: config.host.clone(),
            port: config.port,
            known_hosts: config.known_hosts.clone(),
            system_known_hosts: config.system_known_hosts.clone(),
            accept_new: config.accept_new_host_keys,
            prompt,
            remote_forwards: remote_forwards.clone(),
            asked: Arc::clone(&asked),
        };
        let handshake = client::connect_stream(ssh_config, stream, handler);
        tokio::pin!(handshake);
        let mut handle = match tokio::time::timeout(config.connect_timeout, &mut handshake).await {
            Ok(result) => result?,
            // The user may take longer than the timeout to answer the host
            // key question.
            Err(_) if asked.load(Ordering::Relaxed) => handshake.await?,
            Err(_) => return Err(Error::Timeout(target)),
        };
        tokio::time::timeout(config.connect_timeout, authenticate(&mut handle, config))
            .await
            .map_err(|_| Error::Timeout(target))??;
        Ok(Self { handle: Arc::new(handle), remote_forwards, via: via.map(Box::new) })
    }

    pub fn is_closed(&self) -> bool {
        self.handle.is_closed() || self.via.as_ref().is_some_and(|via| via.is_closed())
    }

    /// Whether both are clones of the same connection.
    pub fn same_as(&self, other: &Connection) -> bool {
        Arc::ptr_eq(&self.handle, &other.handle)
    }

    /// Whether the server answers a keepalive within `limit`.
    pub async fn responds_within(&self, limit: Duration) -> bool {
        // `send_ping` also returns once the connection is gone.
        tokio::time::timeout(limit, self.handle.send_ping()).await.is_ok_and(|sent| sent.is_ok())
            && !self.is_closed()
    }

    /// Ends the connection for every clone and channel.
    pub async fn close(&self) {
        // A connection that is already gone has nothing left to close.
        let _ = self.handle.disconnect(russh::Disconnect::ByApplication, "", "en").await;
        if let Some(via) = &self.via {
            Box::pin(via.close()).await;
        }
    }

    /// Opens a direct-tcpip channel to `host:port` as seen from the server.
    pub async fn tunnel(&self, host: &str, port: u16) -> Result<Tunnel, Error> {
        let channel = self.handle.channel_open_direct_tcpip(host, u32::from(port), "127.0.0.1", 0).await?;
        Ok(channel.into_stream())
    }
}

/// Every refused key counts against the server's limit (`MaxAuthTries`, 6
/// in OpenSSH), and an agent may hold more keys than that. With a key file
/// or a password set, only the agent's copy of that key goes before them,
/// as `IdentitiesOnly` does, and the other agent keys come last.
async fn authenticate(handle: &mut Handle<ClientHandler>, config: &Config) -> Result<(), Error> {
    let user = config.user.as_str();
    let mut tried = Vec::new();
    let mut methods = MethodSet::client_supported();
    let configured = config.key_file.is_some() || config.password.is_some();

    let mut agent = None;
    if config.use_agent {
        match agent::identities().await {
            Ok(found) => agent = Some(found),
            Err(attempt) => tried.push(attempt),
        }
    }
    if let Some((client, keys)) = &mut agent {
        let first: Vec<PublicKey> = match &config.key_file {
            Some(path) => public_key_of(path)
                .and_then(|wanted| {
                    let index = keys.iter().position(|key| key.key_data() == wanted.key_data())?;
                    Some(keys.remove(index))
                })
                .into_iter()
                .collect(),
            None if configured => Vec::new(),
            None => std::mem::take(keys),
        };
        if agent_auth(handle, user, client, first, &mut methods).await {
            return Ok(());
        }
    }
    ended_by_server(handle, user, &mut tried)?;

    // A key file that cannot be read, as a path of another machine in a
    // shared catalog, leaves the password to try.
    let key = match &config.key_file {
        Some(path) => match russh::keys::load_secret_key(path, config.key_passphrase.as_deref()) {
            Ok(key) => Some((path, key)),
            Err(russh::keys::Error::KeyIsEncrypted) => return Err(Error::KeyNeedsPassphrase),
            Err(error) => {
                tried.push(Attempt::KeyUnreadable { path: path.clone(), reason: error.to_string() });
                None
            }
        },
        None => None,
    };
    if let Some((path, key)) = key {
        let hash = rsa_hash(handle, key.algorithm()).await?;
        let result =
            handle.authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash)).await?;
        if accepted(result, &mut methods) {
            return Ok(());
        }
        tried.push(Attempt::KeyRefused(path.clone()));
        ended_by_server(handle, user, &mut tried)?;
    }

    if let Some(password) = &config.password {
        if methods.contains(&MethodKind::Password) {
            if accepted(handle.authenticate_password(user, password).await?, &mut methods) {
                return Ok(());
            }
            tried.push(Attempt::PasswordRefused);
            ended_by_server(handle, user, &mut tried)?;
        }
        if methods.contains(&MethodKind::KeyboardInteractive) {
            if keyboard_interactive(handle, user, password).await? {
                return Ok(());
            }
            tried.push(Attempt::KeyboardInteractiveRefused);
            ended_by_server(handle, user, &mut tried)?;
        }
    }

    if let Some((mut client, keys)) = agent {
        if agent_auth(handle, user, &mut client, keys, &mut methods).await {
            return Ok(());
        }
        tried.push(Attempt::AgentKeysRefused);
        ended_by_server(handle, user, &mut tried)?;
    }

    if tried.is_empty() {
        tried.push(Attempt::NoCredentials);
    }
    Err(Error::AuthFailed { user: user.to_string(), tried })
}

/// A server that drops the connection after too many refused attempts
/// leaves nothing to try; saying so beats the send error that would follow.
fn ended_by_server(
    handle: &Handle<ClientHandler>,
    user: &str,
    tried: &mut Vec<Attempt>,
) -> Result<(), Error> {
    if !handle.is_closed() {
        return Ok(());
    }
    tried.push(Attempt::EndedByServer);
    Err(Error::AuthFailed { user: user.to_string(), tried: std::mem::take(tried) })
}

/// The public half of a key file: its `.pub`, else the private file, whose
/// OpenSSH format keeps the public key readable without the passphrase.
fn public_key_of(path: &std::path::Path) -> Option<PublicKey> {
    let mut public = path.as_os_str().to_owned();
    public.push(".pub");
    if let Ok(key) = russh::keys::load_public_key(&public) {
        return Some(key);
    }
    let text = std::fs::read_to_string(path).ok()?;
    russh::keys::PrivateKey::from_openssh(text.trim()).ok().map(|key| key.public_key().clone())
}

fn accepted(result: AuthResult, methods: &mut MethodSet) -> bool {
    match result {
        AuthResult::Success => true,
        AuthResult::Failure { remaining_methods, .. } => {
            *methods = remaining_methods;
            false
        }
    }
}

/// `None` (SHA-1 `ssh-rsa`) for servers without `server-sig-algs`, such as
/// OpenSSH before 7.2.
async fn rsa_hash(
    handle: &Handle<ClientHandler>,
    algorithm: Algorithm,
) -> Result<Option<russh::keys::HashAlg>, Error> {
    if !matches!(algorithm, Algorithm::Rsa { .. }) {
        return Ok(None);
    }
    Ok(handle.best_supported_rsa_hash().await?.flatten())
}

/// Whether one of `keys` was accepted.
async fn agent_auth(
    handle: &mut Handle<ClientHandler>,
    user: &str,
    agent: &mut agent::Agent,
    keys: Vec<PublicKey>,
    methods: &mut MethodSet,
) -> bool {
    for key in keys {
        if !methods.contains(&MethodKind::PublicKey) || handle.is_closed() {
            break;
        }
        let Ok(hash) = rsa_hash(handle, key.algorithm()).await else { break };
        // An agent that refuses to sign (locked, or the key needs a touch)
        // moves on to the next identity.
        if let Ok(result) = handle.authenticate_publickey_with(user, key, hash, agent).await
            && accepted(result, methods)
        {
            return true;
        }
    }
    false
}

/// Answers every hidden prompt with the password and visible ones with an
/// empty string, which covers PAM's single "Password:" prompt.
async fn keyboard_interactive(
    handle: &mut Handle<ClientHandler>,
    user: &str,
    password: &str,
) -> Result<bool, Error> {
    let mut response = handle.authenticate_keyboard_interactive_start(user, None).await?;
    // A server may send several rounds; a bound keeps a misbehaving one from
    // looping forever.
    for _ in 0..5 {
        match response {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                let answers = prompts
                    .iter()
                    .map(|prompt| if prompt.echo { String::new() } else { password.to_string() })
                    .collect();
                response = handle.authenticate_keyboard_interactive_respond(answers).await?;
            }
        }
    }
    Ok(false)
}

/// Keeps one [`Connection`] to a host and replaces it when it drops, for the
/// VNC tunnel, terminals and SFTP of a session to share.
pub struct Link {
    config: Config,
    prompt: HostKeyPrompt,
    current: Mutex<Option<Connection>>,
}

impl Link {
    pub fn new(config: Config, prompt: HostKeyPrompt) -> Self {
        Self { config, prompt, current: Mutex::new(None) }
    }

    /// The live connection, opening a new one when there is none or the last
    /// one closed.
    /// Whether the connection opened last has closed. A link in use by
    /// another task counts as open.
    pub fn is_closed(&self) -> bool {
        self.current.try_lock().is_ok_and(|current| current.as_ref().is_some_and(Connection::is_closed))
    }

    pub async fn connection(&self) -> Result<Connection, Error> {
        let mut current = self.current.lock().await;
        if let Some(connection) = current.as_ref().filter(|connection| !connection.is_closed()) {
            return Ok(connection.clone());
        }
        *current = None;
        let connection = Connection::open(&self.config, Arc::clone(&self.prompt)).await?;
        *current = Some(connection.clone());
        Ok(connection)
    }

    /// Opens a tunnel, replacing the connection once when the channel does
    /// not open within `channel_timeout` and the server does not answer a
    /// keepalive either: on a link that died silently, keepalives may not
    /// have closed it yet. When the server answers, the target behind it is
    /// what hangs, and the connection is kept.
    pub async fn tunnel(&self, host: &str, port: u16, channel_timeout: Duration) -> Result<Tunnel, Error> {
        let connection = self.connection().await?;
        match tokio::time::timeout(channel_timeout, connection.tunnel(host, port)).await {
            Ok(result) => result,
            Err(_) => {
                if connection.responds_within(channel_timeout).await {
                    return Err(Error::Timeout(format!("{host}:{port}")));
                }
                self.forget(&connection).await;
                let fresh = self.connection().await?;
                // A target that never answers hangs the channel on the new
                // connection too.
                tokio::time::timeout(channel_timeout, fresh.tunnel(host, port))
                    .await
                    .unwrap_or_else(|_| Err(Error::Timeout(format!("{host}:{port}"))))
            }
        }
    }

    /// Whether the link moved on from `connection` to another one or to
    /// none. A link in use by another task counts as not replaced.
    pub fn replaced(&self, connection: &Connection) -> bool {
        self.current.try_lock().is_ok_and(|current| !current.as_ref().is_some_and(|c| c.same_as(connection)))
    }

    async fn forget(&self, stale: &Connection) {
        let mut current = self.current.lock().await;
        if current.as_ref().is_some_and(|connection| connection.same_as(stale)) {
            *current = None;
        }
    }
}
