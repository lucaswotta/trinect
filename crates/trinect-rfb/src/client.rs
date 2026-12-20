use std::collections::BTreeMap;
use std::future::Future;
use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use rand::RngExt;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::Instant;

use crate::auth::{ard_response, ms_logon_ii_response, vnc_auth_response};
use crate::encoding::cursor::{self, Cursor};
use crate::encoding::hextile;
use crate::encoding::tight::{Tight, TightRect};
use crate::encoding::zrle::Zrle;
use crate::encoding::{self as enc, Encoding};
use crate::files::{self, Command as FileCommand, FileEvent, Files, Incoming, TransferId};
use crate::framebuffer::{Framebuffer, Rect, Screen};
use crate::ra2::{self, RA2, RA2_256, RA2NE, RA2NE_256};
use crate::vencrypt::{self, TlsConfig};

const SECURITY_NONE: u8 = 1;
const SECURITY_VNC: u8 = 2;
const SECURITY_VENCRYPT: u8 = 19;
/// Apple Remote Desktop: a macOS user account instead of the VNC password.
const SECURITY_ARD: u8 = 30;
/// Longest Apple Remote Desktop key taken, in bytes. macOS sends 128; the
/// cost of the exponentiation grows with the cube of the length, and
/// without a ceiling a server could hold the handshake for minutes.
const MAX_ARD_KEY: usize = 512;
/// UltraVNC's MS-Logon II: a Windows account instead of the VNC password.
const SECURITY_MS_LOGON_II: u8 = 113;
/// TightVNC's own type: None or the VNC password inside, and afterwards
/// the list of the server's extensions, file transfer among them.
const SECURITY_TIGHT: u8 = 16;
const TIGHT_AUTH_NONE: u32 = 1;
const TIGHT_AUTH_VNC: u32 = 2;
/// Most capabilities read from one list of a Tight server.
const MAX_TIGHT_CAPABILITIES: u32 = 1024;

/// Largest remote desktop accepted, per side and in area. 16384 px fits
/// four 4K monitors side by side; 64 Mpx is 256 MiB of RGBA. The server
/// picks the size, and without a ceiling a hostile one makes the client
/// allocate gigabytes and abort.
const MAX_SCREEN_SIDE: u16 = 16384;
const MAX_SCREEN_PIXELS: u32 = 1 << 26;

/// Longest clipboard text taken from the server. A larger one is read and
/// thrown away: putting part of it on the local clipboard would paste
/// something other than what was copied.
const MAX_CUT_TEXT: u32 = 1 << 20;

/// 32 bpp, depth 24, little endian, true colour, max 255, shifts 16/8/0.
const PIXEL_FORMAT: [u8; 16] = [32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("connection error: {0}")]
    Io(#[from] std::io::Error),
    #[error("not an RFB server (greeting \"{}\")", .0.escape_ascii())]
    NotRfb(Vec<u8>),
    #[error("server refused the connection: {0}")]
    Refused(String),
    #[error("server offers no supported security type (offered {0:?})")]
    NoSupportedSecurity(Vec<u32>),
    #[error("server requires a password")]
    PasswordRequired,
    #[error("server requires a user name")]
    UsernameRequired,
    /// The reason the server gave; empty when it gives none (RFB 3.3 and
    /// 3.7).
    #[error("authentication failed: {}", if .0.is_empty() { "wrong password" } else { .0.as_str() })]
    AuthFailed(String),
    /// RSA-AES carries the user name and the password in at most 255 bytes
    /// each; MS-Logon II in 255 and 63; Apple Remote Desktop in 63 each.
    #[error("the user name or the password is longer than the security type carries")]
    CredentialTooLong,
    #[error("TLS: {0}")]
    Tls(String),
    /// The server offers only the VeNCrypt X509 subtypes, which need the CA
    /// that signed its certificate.
    #[error("server only offers X509 subtypes; configure the CA certificate")]
    CaRequired,
    /// The configured CA could not be read as PEM certificates.
    #[error("CA certificate: {0}")]
    InvalidCa(String),
    /// The certificate of an X509 subtype did not pass the configured CA or
    /// is for another name.
    #[error("server certificate rejected: {0}")]
    CertificateRejected(String),
    /// The server offers only TLSPlain, which would send the password to a
    /// server whose certificate is not checked.
    #[error(
        "server only offers TLSPlain, which would send the password to a server whose certificate is not \
         checked"
    )]
    PlainWithoutCa,
    /// The TLS subtype failed the handshake, most likely because the server
    /// runs anonymous Diffie-Hellman, which rustls does not implement.
    #[error(
        "TLS handshake for {0} failed; the server likely requires anonymous TLS, which is not implemented: \
         configure its CA to use an X509 subtype"
    )]
    AnonymousTls(String),
    #[error("server stopped responding")]
    Timeout,
    #[error("protocol violation: {0}")]
    Protocol(String),
    /// `Config::server_key_check` turned down the RSA-AES key; the
    /// credentials were not sent.
    #[error("the server's RSA key is not trusted")]
    UntrustedServerKey(ServerKey),
    /// `Config::require_rsa_aes` was set and the server offered no RSA-AES
    /// type; nothing was sent. Someone in the path may be answering in the
    /// server's place to get the VncAuth response.
    #[error("the server no longer offers RSA-AES (offered {0:?})")]
    RsaAesWithdrawn(Vec<u32>),
    /// The session opened encrypted and, on reconnecting, the server
    /// offered no type that encrypts with a checked identity; nothing was
    /// sent.
    #[error("on reconnecting the server no longer offers encrypted security (offered {0:?})")]
    EncryptionWithdrawn(Vec<u32>),
    /// The server offers only MS-Logon II and `Config::private_link` is
    /// not set; the account was not sent, since anyone who sees or answers
    /// the 64-bit exchange reads it.
    #[error("server only offers MS-Logon II, which exposes the account outside a private link")]
    MsLogonWithoutPrivateLink,
}

impl Error {
    /// The server offered security types, all of them RealVNC's own.
    pub fn is_proprietary_security(&self) -> bool {
        match self {
            Error::NoSupportedSecurity(offered) => {
                !offered.is_empty() && offered.iter().all(|&kind| is_proprietary_security(kind))
            }
            _ => false,
        }
    }

    /// Network failures are worth retrying; a wrong password or a protocol
    /// mismatch will fail the same way on every attempt. A dial error of kind
    /// `PermissionDenied` is how the dialer says the same, for example when
    /// an SSH tunnel's host key or login is refused.
    fn is_transient(&self) -> bool {
        match self {
            Error::Io(error) => error.kind() != std::io::ErrorKind::PermissionDenied,
            Error::Timeout => true,
            _ => false,
        }
    }
}

/// The RSA key an RSA-AES (RA2) server identifies itself with: modulus and
/// public exponent, big-endian, as the server sent them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerKey {
    pub modulus: Vec<u8>,
    pub exponent: Vec<u8>,
}

/// Decides whether an RSA-AES server key belongs to the server; `false`
/// ends the handshake before the credentials go out. Anyone between client
/// and server can answer with their own key, so without this check the
/// encryption does not prove who is on the other end.
#[derive(Clone)]
pub struct ServerKeyCheck(pub Arc<dyn Fn(&ServerKey) -> bool + Send + Sync>);

impl std::fmt::Debug for ServerKeyCheck {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ServerKeyCheck")
    }
}

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub password: Option<String>,
    /// User name for the VeNCrypt Plain subtypes, RSA-AES (RA2) and
    /// MS-Logon II.
    pub username: Option<String>,
    /// Keep other viewers connected instead of asking the server to drop them.
    pub shared: bool,
    /// Preferred encodings, best first; empty means `Encoding::DEFAULT_ORDER`.
    pub encodings: Vec<Encoding>,
    /// Tight JPEG quality 0..=9; `None` keeps Tight lossless.
    pub jpeg_quality: Option<u8>,
    /// Tight and ZRLE compression effort 0..=9; `None` leaves it to the server.
    pub compress_level: Option<u8>,
    /// Shortest time between two framebuffer update requests; `None` asks
    /// for the next update as soon as one arrives. Thumbnails use it to
    /// hold a server to about one frame per interval.
    pub update_interval: Option<Duration>,
    pub tls: TlsConfig,
    /// Checks the RSA-AES server key. `None` accepts any key, and the
    /// session then does not count as encrypted.
    pub server_key_check: Option<ServerKeyCheck>,
    /// Accept only the RSA-AES types, for a server whose RSA-AES key is
    /// already trusted: it has shown it speaks RSA-AES, so an answer with
    /// only weaker types is refused before any credential goes out.
    pub require_rsa_aes: bool,
    /// The stream runs over a link already private, such as an SSH tunnel.
    /// Only then is MS-Logon II used: its 64-bit Diffie-Hellman, with
    /// parameters the server picks, hands the account to anyone in the
    /// path.
    pub private_link: bool,
}

/// Link supervision and backoff. The wait before an attempt starts at
/// `first_delay` and doubles after every failure up to `max_delay`, each
/// wait shortened by a random amount of up to half so that viewers of one
/// server do not retry in step. A connection or attempt that ends without a
/// framebuffer update counts as a failure, even when the handshake passed;
/// only a session that received one starts the count over. After
/// `max_failures` failures in a row the client stops and waits for
/// `Session::retry`. With the defaults a short drop is over in under 2 s and
/// a server that accepts connections without answering is tried 15 times
/// over about 3 minutes.
#[derive(Debug, Clone, Copy)]
pub struct ReconnectPolicy {
    pub first_delay: Duration,
    pub max_delay: Duration,
    pub max_failures: u32,
    /// Limit for dialing plus the handshake up to ServerInit.
    pub attempt_timeout: Duration,
    /// Silence after which the connection is considered dead. After a third
    /// of it the client asks for one pixel, which a live server answers
    /// within milliseconds, so this only fires on a broken link.
    pub dead_after: Duration,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            first_delay: Duration::from_millis(100),
            max_delay: Duration::from_secs(30),
            max_failures: 15,
            attempt_timeout: Duration::from_secs(2),
            dead_after: Duration::from_secs(3),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Input {
    Key {
        keysym: u32,
        down: bool,
    },
    /// `buttons` is the RFB mask: bit 0 left, 1 middle, 2 right, 3/4 wheel.
    Pointer {
        x: u16,
        y: u16,
        buttons: u8,
    },
    CutText(String),
}

#[derive(Debug)]
pub enum Event {
    FramebufferUpdated,
    CursorChanged,
    Bell,
    CutText(String),
    /// The server copied a text longer than the client takes; it was
    /// skipped and the local clipboard kept what it had.
    CutTextTooLong {
        length: u32,
    },
    /// The link dropped and attempt number `attempt` is about to start.
    Reconnecting {
        attempt: u32,
        error: Error,
        /// Wait before the attempt starts.
        delay: Duration,
    },
    /// The link is back. A reconnect never takes security weaker than the
    /// first connection's, but the type may differ, so the session's
    /// `security` and `encrypted` are replaced by these.
    Reconnected {
        security: String,
        encrypted: bool,
    },
    /// `max_failures` attempts in a row failed; nothing more is tried until
    /// `Session::retry`.
    GaveUp {
        failures: u32,
        error: Error,
    },
    /// Files over the VNC connection; see `Session::upload_file`.
    Files(FileEvent),
    Disconnected(Option<Error>),
}

/// Byte stream an RFB session runs over: TCP, TLS or an SSH channel.
pub trait Transport: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Transport for T {}

pub(crate) type BoxedTransport = Box<dyn Transport>;
type Dialer =
    Box<dyn Fn() -> Pin<Box<dyn Future<Output = std::io::Result<BoxedTransport>> + Send>> + Send + Sync>;
type EventSink = Arc<dyn Fn(Event) + Send + Sync>;

pub struct Session {
    pub name: String,
    /// Security type in use, e.g. "VNC" or "VeNCrypt X509Vnc".
    pub security: String,
    /// Whether the security type encrypts the whole session with a checked
    /// server identity (the VeNCrypt X509 subtypes, whose certificate the
    /// configured CA verified, or RA2 and RA2-256 with
    /// `Config::server_key_check`), so the link is private without an SSH
    /// tunnel. The VeNCrypt TLS subtypes accept any certificate and do not
    /// count.
    pub encrypted: bool,
    pub framebuffer: Arc<Mutex<Framebuffer>>,
    /// Shape of the remote cursor; `None` until the server sends one.
    pub cursor: Arc<Mutex<Option<Cursor>>>,
    rect_counts: Arc<Mutex<BTreeMap<i32, u64>>>,
    pause: Arc<Pause>,
    input: mpsc::UnboundedSender<Vec<u8>>,
    files: mpsc::UnboundedSender<FileCommand>,
    next_transfer: AtomicU64,
    retry: Arc<Notify>,
    // Dropping the session drops this sender, which stops the session task.
    _shutdown: oneshot::Sender<()>,
}

impl Session {
    /// Stops asking for new frames while the screen is out of sight, and
    /// asks for the whole screen once it is back. The link stays checked
    /// and comes back after a drop as before.
    pub fn set_paused(&self, paused: bool) {
        let was = self.pause.paused.swap(paused, Ordering::Relaxed);
        if was && !paused {
            self.pause.resumed.notify_one();
        }
    }

    /// Queues an input event; dropped while reconnecting or once the session
    /// has ended, which the caller learns through `Event`.
    pub fn send(&self, input: Input) {
        let _ = self.input.send(encode_input(&input));
    }

    /// Asks for the listing of a folder on the server, answered with
    /// `FileEvent::Listing`; an empty path lists the drives.
    /// Asks for `FileEvent::Ready` with the folder uploads go to by
    /// default, or `FileEvent::Refused`; UltraVNC asks the server's
    /// permission now if no file action did.
    pub fn files_home(&self) {
        let _ = self.files.send(FileCommand::Home);
    }

    pub fn list_files(&self, path: Vec<String>) {
        let _ = self.files.send(FileCommand::List(path));
    }

    /// Sends a local file to the folder `dir` on the server, or to the
    /// home folder of `FileEvent::Ready` when `dir` is empty. A file of the
    /// same name there is kept and the new one gets a number.
    pub fn upload_file(&self, local: PathBuf, dir: Vec<String>) -> TransferId {
        let id = self.next_transfer.fetch_add(1, Ordering::Relaxed);
        let _ = self.files.send(FileCommand::Upload { id, local, dir });
        id
    }

    /// Writes the server's file `remote` to `local`, through `local` plus
    /// ".part" until the last byte.
    pub fn download_file(&self, remote: Vec<String>, local: PathBuf) -> TransferId {
        let id = self.next_transfer.fetch_add(1, Ordering::Relaxed);
        let _ = self.files.send(FileCommand::Download { id, remote, local });
        id
    }

    pub fn cancel_transfer(&self, id: TransferId) {
        let _ = self.files.send(FileCommand::Cancel(id));
    }

    /// After `Event::GaveUp`, tries again at once with the backoff reset.
    pub fn retry(&self) {
        self.retry.notify_one();
    }

    /// Rectangles received so far per encoding number, including
    /// pseudo-encodings.
    pub fn rect_counts(&self) -> Vec<(i32, u64)> {
        let counts = self.rect_counts.lock().expect("rect counts lock poisoned");
        counts.iter().map(|(&code, &count)| (code, count)).collect()
    }
}

#[derive(Clone)]
struct Shared {
    framebuffer: Arc<Mutex<Framebuffer>>,
    cursor: Arc<Mutex<Option<Cursor>>>,
    rect_counts: Arc<Mutex<BTreeMap<i32, u64>>>,
    pause: Arc<Pause>,
}

/// Whether frames are asked for, and whether one is owed: an update came
/// while paused and the next request was held back.
#[derive(Default)]
struct Pause {
    paused: AtomicBool,
    owed: AtomicBool,
    resumed: Notify,
}

impl Pause {
    /// After an update: holds the next request back while paused. `true`
    /// when it goes now. A resume between the two loads sends it here,
    /// so it is never held with nobody left to send it.
    fn after_update(&self) -> bool {
        if !self.paused.load(Ordering::Relaxed) {
            return true;
        }
        self.owed.store(true, Ordering::Relaxed);
        !self.paused.load(Ordering::Relaxed) && self.owed.swap(false, Ordering::Relaxed)
    }
}

/// Asks for the whole screen when the session resumes with a frame owed.
async fn resume(pause: &Pause, framebuffer: &Mutex<Framebuffer>, requests: &mpsc::UnboundedSender<Vec<u8>>) {
    loop {
        pause.resumed.notified().await;
        if pause.owed.swap(false, Ordering::Relaxed) {
            let full = {
                let fb = lock(framebuffer);
                Rect { x: 0, y: 0, width: fb.width(), height: fb.height() }
            };
            let _ = requests.send(update_request(false, full));
        }
    }
}

struct Handshake {
    transport: BoxedTransport,
    width: u16,
    height: u16,
    name: String,
    security: String,
    encrypted: bool,
    /// A TightVNC server listed its file transfer messages.
    tight_files: bool,
}

/// Performs the RFB handshake over `stream` and spawns the session task on
/// the current Tokio runtime. `on_event` runs on a runtime thread. The
/// session ends when the connection drops.
pub async fn connect<S, F>(stream: S, config: Config, on_event: F) -> Result<Session, Error>
where
    S: Transport + 'static,
    F: Fn(Event) + Send + Sync + 'static,
{
    let handshake = handshake(Box::new(stream), &config, false).await?;
    Ok(start(handshake, None, config, ReconnectPolicy::default(), Arc::new(on_event)))
}

/// Like `connect`, but opens the stream with `dial` and, when the link drops,
/// dials again with backoff until it is back or the session is dropped.
/// Errors of the first attempt are returned; later ones arrive as events.
pub async fn connect_with_reconnect<D, Fut, S, F>(
    dial: D,
    config: Config,
    policy: ReconnectPolicy,
    on_event: F,
) -> Result<Session, Error>
where
    D: Fn() -> Fut + Send + Sync + 'static,
    Fut: Future<Output = std::io::Result<S>> + Send + 'static,
    S: Transport + 'static,
    F: Fn(Event) + Send + Sync + 'static,
{
    let dialer: Dialer = Box::new(move || {
        let attempt = dial();
        Box::pin(async move { attempt.await.map(|stream| Box::new(stream) as BoxedTransport) })
    });
    let handshake = handshake(dialer().await?, &config, false).await?;
    Ok(start(handshake, Some(dialer), config, policy, Arc::new(on_event)))
}

fn start(
    handshake: Handshake,
    dialer: Option<Dialer>,
    config: Config,
    policy: ReconnectPolicy,
    on_event: EventSink,
) -> Session {
    let shared = Shared {
        framebuffer: Arc::new(Mutex::new(Framebuffer::new(handshake.width, handshake.height))),
        cursor: Arc::new(Mutex::new(None)),
        rect_counts: Arc::new(Mutex::new(BTreeMap::new())),
        pause: Arc::new(Pause::default()),
    };
    let (input_tx, input_rx) = mpsc::unbounded_channel();
    let (files_tx, files_rx) = mpsc::unbounded_channel();
    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let retry = Arc::new(Notify::new());
    let session = Session {
        name: handshake.name.clone(),
        security: handshake.security.clone(),
        encrypted: handshake.encrypted,
        framebuffer: Arc::clone(&shared.framebuffer),
        cursor: Arc::clone(&shared.cursor),
        rect_counts: Arc::clone(&shared.rect_counts),
        pause: Arc::clone(&shared.pause),
        input: input_tx,
        files: files_tx,
        next_transfer: AtomicU64::new(1),
        retry: Arc::clone(&retry),
        _shutdown: shutdown_tx,
    };
    let control = Control { input: input_rx, files: Files::new(files_rx), retry, shutdown: shutdown_rx };
    let on_panic = Arc::clone(&on_event);
    let task = tokio::spawn(supervise(handshake, dialer, config, policy, shared, control, on_event));
    // A bug in a decoder must end the session with a reason; otherwise the
    // viewer keeps showing the last frame as if it were still connected.
    tokio::spawn(async move {
        if let Err(error) = task.await
            && error.is_panic()
        {
            on_panic(Event::Disconnected(Some(Error::Protocol("session task panicked".into()))));
        }
    });
    session
}

/// What the `Session` handle controls in the session task.
struct Control {
    input: mpsc::UnboundedReceiver<Vec<u8>>,
    files: Files,
    retry: Arc<Notify>,
    shutdown: oneshot::Receiver<()>,
}

/// Consecutive failures and the wait they lead to.
struct Backoff {
    policy: ReconnectPolicy,
    failures: u32,
    attempts: u32,
}

impl Backoff {
    fn reset(&mut self) {
        self.failures = 0;
        self.attempts = 0;
    }

    fn exhausted(&self) -> bool {
        self.failures >= self.policy.max_failures
    }

    /// Wait before the next attempt: the doubled delay minus up to half of
    /// it at random.
    fn next_delay(&mut self) -> Duration {
        self.attempts += 1;
        let doubled = self.policy.first_delay.saturating_mul(1u32 << self.failures.min(20));
        let ceiling = doubled.min(self.policy.max_delay);
        let fraction = (RandomState::new().hash_one(self.attempts) % 1000) as u32;
        ceiling - ceiling / 2 * fraction / 1000
    }
}

async fn supervise(
    mut current: Handshake,
    dialer: Option<Dialer>,
    config: Config,
    policy: ReconnectPolicy,
    shared: Shared,
    mut control: Control,
    on_event: EventSink,
) {
    let mut backoff = Backoff { policy, failures: 0, attempts: 0 };
    // Whoever cuts the link could answer the next dial with a weaker type
    // and read the screen or get the password; a session that opened
    // encrypted only comes back encrypted.
    let encrypted_only = current.encrypted;
    loop {
        // Dropping the session closes the input channel, which ends the
        // connection after the queued input is written.
        let received_update = AtomicBool::new(false);
        let result = run_connection(
            current,
            &config,
            policy.dead_after,
            &shared,
            &mut control,
            &received_update,
            on_event.as_ref(),
        )
        .await;
        control.files.connection_lost(on_event.as_ref());
        let error = match result {
            // The input channel closed: the session was dropped.
            Ok(()) => return,
            Err(error) => error,
        };
        let Some(dial) = &dialer else {
            on_event(Event::Disconnected(Some(error)));
            return;
        };
        if !error.is_transient() {
            on_event(Event::Disconnected(Some(error)));
            return;
        }
        // A server that completes the handshake and then sends nothing must
        // not restart the backoff on every attempt.
        if received_update.load(Ordering::Relaxed) {
            backoff.reset();
        } else {
            backoff.failures += 1;
        }

        let mut last_error = error;
        current = loop {
            if backoff.exhausted() {
                on_event(Event::GaveUp { failures: backoff.failures, error: last_error });
                tokio::select! {
                    _ = control.retry.notified() => backoff.reset(),
                    _ = &mut control.shutdown => return,
                }
                backoff.attempts += 1;
            } else {
                let delay = backoff.next_delay();
                on_event(Event::Reconnecting { attempt: backoff.attempts, error: last_error, delay });
                tokio::select! {
                    _ = tokio::time::sleep(delay) => {}
                    _ = &mut control.shutdown => return,
                }
            }
            // Keys typed while the link was down would land in whatever has
            // focus by now; drop them.
            while control.input.try_recv().is_ok() {}
            let attempt_result = tokio::select! {
                result = tokio::time::timeout(policy.attempt_timeout, async {
                    handshake(dial().await?, &config, encrypted_only).await
                }) => result,
                _ = &mut control.shutdown => return,
            };
            match attempt_result {
                Ok(Ok(reconnected)) => break reconnected,
                Ok(Err(error)) if !error.is_transient() => {
                    on_event(Event::Disconnected(Some(error)));
                    return;
                }
                Ok(Err(error)) => last_error = error,
                Err(_) => last_error = Error::Timeout,
            }
            backoff.failures += 1;
        };
        on_event(Event::Reconnected { security: current.security.clone(), encrypted: current.encrypted });
    }
}

/// `encrypted_only` accepts only the types that encrypt with a checked
/// server identity, refusing the others before any credential is sent.
async fn handshake(
    mut stream: BoxedTransport,
    config: &Config,
    encrypted_only: bool,
) -> Result<Handshake, Error> {
    let minor = negotiate_version(&mut stream).await?;
    let (mut stream, security, encrypted) = authenticate(stream, minor, config, encrypted_only).await?;
    if encrypted_only && !encrypted {
        return Err(Error::EncryptionWithdrawn(Vec::new()));
    }
    let tight = security.starts_with("Tight");

    stream.write_u8(u8::from(config.shared)).await?;
    stream.flush().await?;
    let width = stream.read_u16().await?;
    let height = stream.read_u16().await?;
    check_screen_size(width, height)?;
    let mut server_format = [0u8; 16];
    stream.read_exact(&mut server_format).await?;
    let name = read_string(&mut stream).await?;
    let tight_files = if tight { read_tight_capabilities(&mut stream).await? } else { false };
    Ok(Handshake { transport: stream, width, height, name, security, encrypted, tight_files })
}

/// The lists a Tight server sends after its name: the server and client
/// messages and the encodings it knows, 16 bytes each. True when the
/// client messages include file transfer, which the server lists only
/// when it is on and the session may write.
async fn read_tight_capabilities<S: AsyncRead + Unpin>(stream: &mut S) -> Result<bool, Error> {
    let server_messages = u32::from(stream.read_u16().await?);
    let client_messages = u32::from(stream.read_u16().await?);
    let encodings = u32::from(stream.read_u16().await?);
    stream.read_u16().await?;
    let mut client_codes = Vec::new();
    for (list, count) in [server_messages, client_messages, encodings].into_iter().enumerate() {
        for capability in read_capabilities(stream, count).await? {
            if list == 1 {
                client_codes.push(capability);
            }
        }
    }
    Ok(files::TIGHT_FILE_CAPABILITIES.iter().all(|code| client_codes.contains(code)))
}

/// `count` capabilities of 16 bytes, of which the code, the first 4, is
/// what the client compares; the vendor and name only label it.
async fn read_capabilities<S: AsyncRead + Unpin>(stream: &mut S, count: u32) -> Result<Vec<u32>, Error> {
    if count > MAX_TIGHT_CAPABILITIES {
        return Err(Error::Protocol(format!("{count} Tight capabilities")));
    }
    let mut codes = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let mut capability = [0u8; 16];
        stream.read_exact(&mut capability).await?;
        codes.push(u32::from_be_bytes([capability[0], capability[1], capability[2], capability[3]]));
    }
    Ok(codes)
}

async fn negotiate_version<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S) -> Result<u8, Error> {
    let mut greeting = [0u8; 12];
    stream.read_exact(&mut greeting).await?;
    let Some(minor) = accepted_minor(&greeting) else {
        return Err(Error::NotRfb(greeting.to_vec()));
    };
    stream.write_all(format!("RFB 003.00{minor}\n").as_bytes()).await?;
    Ok(minor)
}

/// The 3.x minor version the client answers a ProtocolVersion greeting
/// with, or `None` when the 12 bytes are not one.
///
/// Apple advertises 3.889 and UltraVNC 3.4/3.6; anything between the
/// published versions is answered with the closest lower one. RealVNC 4.x
/// and later greet with 4.1 or 5.0 and, as RFC 6143 asks of a server
/// newer than the client, accept 3.8.
pub fn accepted_minor(greeting: &[u8]) -> Option<u8> {
    let text = std::str::from_utf8(greeting).ok()?.strip_prefix("RFB ")?.strip_suffix('\n')?;
    let (major, minor) = text.split_once('.')?;
    if major.len() != 3 || minor.len() != 3 {
        return None;
    }
    let (major, minor) = (major.parse::<u16>().ok()?, minor.parse::<u16>().ok()?);
    match (major, minor) {
        (4.., _) | (3, 8..) => Some(8),
        (3, 7) => Some(7),
        (3, _) => Some(3),
        _ => None,
    }
}

/// Whether the client can authenticate with this security type.
pub fn is_supported_security(kind: u32) -> bool {
    [
        SECURITY_NONE,
        SECURITY_VNC,
        SECURITY_VENCRYPT,
        RA2,
        RA2NE,
        RA2_256,
        RA2NE_256,
        SECURITY_MS_LOGON_II,
        SECURITY_ARD,
        SECURITY_TIGHT,
    ]
    .into_iter()
    .any(|known| u32::from(known) == kind)
}

/// RealVNC's types whose protocol is not published: the two-step RSA-AES
/// variants (13, 133) and the rest of the range it reserves (128 to 255).
/// A server that offers only these cannot be reached by a third party
/// viewer.
pub fn is_proprietary_security(kind: u32) -> bool {
    matches!(kind, 13 | 128 | 131..=255)
}

async fn authenticate(
    mut stream: BoxedTransport,
    minor: u8,
    config: &Config,
    encrypted_only: bool,
) -> Result<(BoxedTransport, String, bool), Error> {
    let allowed = |kind: u8| allowed(kind, config, encrypted_only);
    let security = if minor == 3 {
        let chosen = stream.read_u32().await?;
        if chosen == 0 {
            return Err(Error::Refused(read_string(&mut stream).await?));
        }
        u8::try_from(chosen).map_err(|_| Error::Protocol(format!("security type {chosen}")))?
    } else {
        let count = stream.read_u8().await?;
        if count == 0 {
            return Err(Error::Refused(read_string(&mut stream).await?));
        }
        let mut offered = vec![0u8; usize::from(count)];
        stream.read_exact(&mut offered).await?;
        let usable = |kind: &u8| offered.contains(kind);
        let preferred = preference(config).into_iter().filter(|kind| allowed(*kind)).find(usable);
        let Some(chosen) = tight_offer(&offered).filter(|kind| allowed(*kind)).or(preferred) else {
            let offered = offered.iter().copied().map(u32::from).collect();
            return Err(match preference(config).iter().any(usable) {
                true => refusal(offered, config, encrypted_only),
                false => Error::NoSupportedSecurity(offered),
            });
        };
        stream.write_u8(chosen).await?;
        chosen
    };
    if !allowed(security) {
        return Err(refusal(vec![u32::from(security)], config, encrypted_only));
    }

    match security {
        SECURITY_NONE => {
            // 3.3 and 3.7 send no SecurityResult for type None.
            if minor == 8 {
                check_security_result(&mut stream, minor).await?;
            }
            Ok((stream, "None".into(), false))
        }
        SECURITY_VNC => {
            vnc_auth(&mut stream, config.password.as_deref()).await?;
            check_security_result(&mut stream, minor).await?;
            Ok((stream, "VNC".into(), false))
        }
        SECURITY_VENCRYPT => {
            let (stream, subtype, verified) = vencrypt::negotiate(stream, config, encrypted_only).await?;
            let mut stream = stream;
            check_security_result(&mut stream, minor).await?;
            Ok((stream, format!("VeNCrypt {subtype}"), verified))
        }
        SECURITY_MS_LOGON_II => {
            ms_logon_ii(&mut stream, config).await?;
            check_security_result(&mut stream, minor).await?;
            Ok((stream, "MS-Logon II".into(), false))
        }
        SECURITY_ARD => {
            ard(&mut stream, config).await?;
            check_security_result(&mut stream, minor).await?;
            Ok((stream, "Apple Remote Desktop".into(), false))
        }
        SECURITY_TIGHT => {
            let inner = tight(&mut stream, minor, config).await?;
            Ok((stream, format!("Tight {inner}"), false))
        }
        RA2 | RA2NE | RA2_256 | RA2NE_256 => {
            let mut stream = ra2::negotiate(stream, security, config).await?;
            check_security_result(&mut stream, minor).await?;
            let encrypted = matches!(security, RA2 | RA2_256) && config.server_key_check.is_some();
            Ok((stream, ra2::name(security).into(), encrypted))
        }
        other => Err(Error::NoSupportedSecurity(vec![u32::from(other)])),
    }
}

/// The Tight type when the server offers it next to nothing but None and
/// the VNC password, as TightVNC 2 does: inside it the same two, plus the
/// file transfer the plain types lack. Next to anything else (TurboVNC
/// offers it with VeNCrypt and Unix logins) the usual preference holds.
fn tight_offer(offered: &[u8]) -> Option<u8> {
    let plain = [SECURITY_NONE, SECURITY_VNC, SECURITY_TIGHT];
    (offered.contains(&SECURITY_TIGHT) && offered.iter().all(|kind| plain.contains(kind)))
        .then_some(SECURITY_TIGHT)
}

/// The Tight type: tunnels (none taken) and the authentications inside,
/// of which the client takes the VNC password or None. Returns the one
/// taken.
async fn tight<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    minor: u8,
    config: &Config,
) -> Result<&'static str, Error> {
    let tunnels = stream.read_u32().await?;
    if tunnels > 0 {
        read_capabilities(stream, tunnels).await?;
        // NOTUNNEL, which every server that lists tunnels includes.
        stream.write_u32(0).await?;
        stream.flush().await?;
    }
    let count = stream.read_u32().await?;
    let auth = if count == 0 {
        TIGHT_AUTH_NONE
    } else {
        let offered = read_capabilities(stream, count).await?;
        let vnc = offered.contains(&TIGHT_AUTH_VNC);
        let none = offered.contains(&TIGHT_AUTH_NONE);
        let auth = match (vnc, none) {
            (true, false) => TIGHT_AUTH_VNC,
            (true, true) if config.password.is_some() => TIGHT_AUTH_VNC,
            (_, true) => TIGHT_AUTH_NONE,
            (false, false) => return Err(Error::NoSupportedSecurity(offered)),
        };
        stream.write_u32(auth).await?;
        auth
    };
    if auth == TIGHT_AUTH_VNC {
        vnc_auth(stream, config.password.as_deref()).await?;
    }
    // As with the plain types, 3.3 and 3.7 send no result for None.
    if minor == 8 || auth != TIGHT_AUTH_NONE {
        check_security_result(stream, minor).await?;
    }
    Ok(if auth == TIGHT_AUTH_VNC { "VNC" } else { "None" })
}

/// Whether the client may authenticate with `kind`, a type it supports.
/// With `encrypted_only`, only the types that can encrypt with a checked
/// identity pass: RSA-AES with a key check and VeNCrypt with a CA, which
/// then uses only its X509 subtypes. MS-Logon II needs a private link.
fn allowed(kind: u8, config: &Config, encrypted_only: bool) -> bool {
    if kind == SECURITY_MS_LOGON_II && !config.private_link {
        return false;
    }
    let rsa_aes = matches!(kind, RA2 | RA2NE | RA2_256 | RA2NE_256);
    let encrypts = match kind {
        RA2 | RA2_256 => config.server_key_check.is_some(),
        SECURITY_VENCRYPT => config.tls.ca_pem.is_some(),
        _ => false,
    };
    (!config.require_rsa_aes || rsa_aes) && (!encrypted_only || encrypts)
}

/// Why the server's supported types were all turned down by `allowed`.
fn refusal(offered: Vec<u32>, config: &Config, encrypted_only: bool) -> Error {
    let rsa_aes = offered.iter().any(|&kind| matches!(kind, 5 | 6 | 129 | 130));
    if config.require_rsa_aes && !rsa_aes {
        Error::RsaAesWithdrawn(offered)
    } else if encrypted_only {
        Error::EncryptionWithdrawn(offered)
    } else {
        Error::MsLogonWithoutPrivateLink
    }
}

/// Security types the client accepts, best first.
///
/// VeNCrypt X509 encrypts and checks the server, but needs a CA; without
/// one only its TLS subtypes are possible, and TigerVNC and x11vnc run
/// those with anonymous Diffie-Hellman, which rustls does not implement.
/// Their default "TLSVnc,VncAuth" must still connect, through VncAuth.
/// RSA-AES encrypts without a CA, the AES-256 type first, but always asks
/// for the password: with one configured it goes before None, so a server
/// that also allows None still gets an encrypted session; without one None
/// is the way in. Apple Remote Desktop, which macOS offers next to the VNC
/// password, goes before it when a user name is configured: the account
/// travels encrypted and the VNC password does not.
fn preference(config: &Config) -> Vec<u8> {
    let has_ca = config.tls.ca_pem.is_some();
    let has_password = config.password.is_some();
    let mut order = Vec::with_capacity(9);
    if has_ca {
        order.push(SECURITY_VENCRYPT);
    }
    if has_password {
        order.extend([RA2_256, RA2]);
    }
    order.push(SECURITY_NONE);
    if !has_password {
        order.extend([RA2_256, RA2]);
    }
    order.extend([RA2NE_256, RA2NE]);
    match config.username.is_some() {
        true => order.extend([SECURITY_ARD, SECURITY_VNC]),
        false => order.extend([SECURITY_VNC, SECURITY_ARD]),
    }
    order.push(SECURITY_MS_LOGON_II);
    if !has_ca {
        order.push(SECURITY_VENCRYPT);
    }
    order
}

/// DES challenge-response of security type 2, also used inside VeNCrypt.
pub(crate) async fn vnc_auth<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    password: Option<&str>,
) -> Result<(), Error> {
    let password = password.ok_or(Error::PasswordRequired)?;
    let mut challenge = [0u8; 16];
    stream.read_exact(&mut challenge).await?;
    stream.write_all(&vnc_auth_response(password, &challenge)).await?;
    stream.flush().await?;
    Ok(())
}

async fn ms_logon_ii<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    config: &Config,
) -> Result<(), Error> {
    let generator = stream.read_u64().await?;
    let modulus = stream.read_u64().await?;
    let server_public = stream.read_u64().await?;
    let username = config.username.as_deref().ok_or(Error::UsernameRequired)?;
    let password = config.password.as_deref().ok_or(Error::PasswordRequired)?;
    if modulus < 2 {
        return Err(Error::Protocol(format!("MS-Logon II modulus {modulus}")));
    }
    // The thread's generator is not `Send`, so it is gone before the write.
    let response = {
        let mut rng = rand::rng();
        let private = rng.random::<u64>();
        let mut fill = |field: &mut [u8]| rng.fill(field);
        ms_logon_ii_response(generator, modulus, server_public, private, username, password, &mut fill)?
    };
    stream.write_all(&response).await?;
    Ok(())
}

async fn ard<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S, config: &Config) -> Result<(), Error> {
    let generator = stream.read_u16().await?;
    let key_length = usize::from(stream.read_u16().await?);
    if key_length == 0 || key_length > MAX_ARD_KEY {
        return Err(Error::Protocol(format!("Apple Remote Desktop key of {key_length} bytes")));
    }
    let mut prime = vec![0u8; key_length];
    stream.read_exact(&mut prime).await?;
    let mut server_public = vec![0u8; key_length];
    stream.read_exact(&mut server_public).await?;
    let username = config.username.as_deref().ok_or(Error::UsernameRequired)?;
    let password = config.password.as_deref().ok_or(Error::PasswordRequired)?;
    // The thread's generator is not `Send`, so it is gone before the write.
    let response = {
        let mut rng = rand::rng();
        let mut private = vec![0u8; key_length];
        rng.fill(&mut private[..]);
        let mut fill = |field: &mut [u8]| rng.fill(field);
        ard_response(generator, &prime, &server_public, &private, username, password, &mut fill)?
    };
    stream.write_all(&response).await?;
    Ok(())
}

async fn check_security_result<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    minor: u8,
) -> Result<(), Error> {
    stream.flush().await?;
    if stream.read_u32().await? == 0 {
        return Ok(());
    }
    let reason = if minor == 8 { read_string(stream).await? } else { String::new() };
    Err(Error::AuthFailed(reason))
}

async fn read_string<S: AsyncRead + Unpin>(stream: &mut S) -> Result<String, Error> {
    let length = stream.read_u32().await?;
    // Names and reasons are short; refuse absurd lengths instead of allocating.
    if length > 1 << 20 {
        return Err(Error::Protocol(format!("string of {length} bytes")));
    }
    let mut bytes = vec![0u8; length as usize];
    stream.read_exact(&mut bytes).await?;
    Ok(latin1_to_string(&bytes))
}

fn latin1_to_string(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

fn update_request(incremental: bool, rect: Rect) -> Vec<u8> {
    let mut message = vec![3, u8::from(incremental)];
    for value in [rect.x, rect.y, rect.width, rect.height] {
        message.extend_from_slice(&value.to_be_bytes());
    }
    message
}

fn setup_messages(config: &Config, width: u16, height: u16) -> Vec<u8> {
    let mut setup = vec![0u8, 0, 0, 0];
    setup.extend_from_slice(&PIXEL_FORMAT);

    let preferred =
        if config.encodings.is_empty() { &Encoding::DEFAULT_ORDER[..] } else { &config.encodings[..] };
    let mut encodings: Vec<i32> = preferred.iter().map(|encoding| encoding.code()).collect();
    encodings.extend([enc::EXTENDED_DESKTOP_SIZE, enc::DESKTOP_SIZE, enc::CURSOR, enc::LAST_RECT]);
    // UltraVNC answers with its file transfer version; other servers
    // ignore the number.
    encodings.push(files::ULTRA_FT_VERSION_ENCODING);
    if let Some(quality) = config.jpeg_quality {
        encodings.push(enc::JPEG_QUALITY_0 + i32::from(quality.min(9)));
    }
    if let Some(level) = config.compress_level {
        encodings.push(enc::COMPRESS_LEVEL_0 + i32::from(level.min(9)));
    }
    setup.extend_from_slice(&[2, 0]);
    setup.extend_from_slice(&(encodings.len() as u16).to_be_bytes());
    for encoding in encodings {
        setup.extend_from_slice(&encoding.to_be_bytes());
    }
    setup.extend_from_slice(&update_request(false, Rect { x: 0, y: 0, width, height }));
    setup
}

fn encode_input(input: &Input) -> Vec<u8> {
    match input {
        Input::Key { keysym, down } => {
            let mut message = vec![4, u8::from(*down), 0, 0];
            message.extend_from_slice(&keysym.to_be_bytes());
            message
        }
        Input::Pointer { x, y, buttons } => {
            let mut message = vec![5, *buttons];
            message.extend_from_slice(&x.to_be_bytes());
            message.extend_from_slice(&y.to_be_bytes());
            message
        }
        Input::CutText(text) => {
            // RFB clipboard is Latin-1; characters outside it become '?'.
            let bytes: Vec<u8> = text.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect();
            let mut message = vec![6, 0, 0, 0];
            message.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            message.extend_from_slice(&bytes);
            message
        }
    }
}

/// Runs one connection until it fails or the input channel closes (`Ok`).
async fn run_connection(
    handshake: Handshake,
    config: &Config,
    dead_after: Duration,
    shared: &Shared,
    control: &mut Control,
    received_update: &AtomicBool,
    on_event: &(dyn Fn(Event) + Send + Sync),
) -> Result<(), Error> {
    let Control { input, files, .. } = control;
    let (width, height) = (handshake.width, handshake.height);
    let tight_files = handshake.tight_files;
    {
        let mut fb = shared.framebuffer.lock().expect("framebuffer lock poisoned");
        // After a reconnect to the same screen, keep showing the old picture
        // until the full update arrives.
        if fb.width() != width || fb.height() != height {
            fb.resize(width, height);
        }
    }

    let started = Instant::now();
    let last_received = Arc::new(AtomicU64::new(0));
    let (reader, mut writer) = tokio::io::split(handshake.transport);
    let mut reader = BufReader::with_capacity(
        256 * 1024,
        Watched { inner: reader, started, last_received: Arc::clone(&last_received) },
    );
    let (requests_tx, mut requests_rx) = mpsc::unbounded_channel();
    requests_tx.send(setup_messages(config, width, height)).expect("receiver is alive");

    let mut decoders = Decoders { zrle: Zrle::new(), tight: Tight::new() };
    let (updates_tx, updates_rx) = mpsc::unbounded_channel();
    let next_request = match config.update_interval {
        Some(_) => NextRequest::Paced(&updates_tx),
        None => NextRequest::Now(&requests_tx),
    };
    let pace = async {
        match config.update_interval {
            Some(interval) => pacer(interval, updates_rx, &shared.framebuffer, &requests_tx).await,
            None => std::future::pending().await,
        }
    };
    // File messages from the server queue for the file side; with the queue
    // full, as when the disk is slower than the network, the reader waits
    // rather than holding the whole file in memory. The file side's own
    // messages wait behind the input, a block at a time.
    let (incoming_tx, mut incoming_rx) = file_queue();
    let (file_out_tx, mut file_out_rx) = mpsc::channel(FILE_BLOCKS_QUEUED);
    let reading =
        Reading { shared, next_request, received_update, files: &incoming_tx, tight_files, on_event };
    let file_link = files::Link { incoming: &mut incoming_rx, out: &file_out_tx, on_event };
    tokio::select! {
        result = read_loop(&mut reader, &mut decoders, reading) => result,
        result = write_loop(&mut writer, &mut requests_rx, input, &mut file_out_rx) => result,
        error = watchdog(started, &last_received, &requests_tx, dead_after) => Err(error),
        result = files::run(files, tight_files, file_link) => result,
        () = pace => Ok(()),
        () = resume(&shared.pause, &shared.framebuffer, &requests_tx) => Ok(()),
    }
}

/// File blocks waiting for the socket: at UltraVNC's 32 KiB, 256 KiB.
const FILE_BLOCKS_QUEUED: usize = 8;
/// File messages from the server waiting for the disk: at 32 KiB, 2 MiB.
const FILE_MESSAGES_QUEUED: usize = 64;

fn file_queue() -> (mpsc::Sender<Incoming>, mpsc::Receiver<Incoming>) {
    mpsc::channel(FILE_MESSAGES_QUEUED)
}

/// Where the request for the next update goes once one arrives.
#[derive(Clone, Copy)]
enum NextRequest<'a> {
    Now(&'a mpsc::UnboundedSender<Vec<u8>>),
    /// To the pacer, as whether the screen was resized.
    Paced(&'a mpsc::UnboundedSender<bool>),
}

/// Sends at most one update request per `interval`. Updates that arrive
/// while one is waiting, such as the watchdog's one-pixel probes, join it
/// instead of starting another, so the probes cannot raise the rate.
async fn pacer(
    interval: Duration,
    mut updates: mpsc::UnboundedReceiver<bool>,
    framebuffer: &Mutex<Framebuffer>,
    requests: &mpsc::UnboundedSender<Vec<u8>>,
) {
    let mut last_sent = Instant::now();
    while let Some(mut resized) = updates.recv().await {
        tokio::time::sleep_until(last_sent + interval).await;
        while let Ok(more) = updates.try_recv() {
            resized |= more;
        }
        let full = {
            let fb = lock(framebuffer);
            Rect { x: 0, y: 0, width: fb.width(), height: fb.height() }
        };
        let _ = requests.send(update_request(!resized, full));
        last_sent = Instant::now();
    }
}

/// Reader wrapper that records when bytes last arrived, for the watchdog.
struct Watched<R> {
    inner: R,
    started: Instant,
    last_received: Arc<AtomicU64>,
}

impl<R: AsyncRead + Unpin> AsyncRead for Watched<R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.inner).poll_read(cx, buf);
        if matches!(result, Poll::Ready(Ok(()))) && buf.filled().len() > before {
            let elapsed = self.started.elapsed().as_millis() as u64;
            self.last_received.store(elapsed, Ordering::Relaxed);
        }
        result
    }
}

async fn watchdog(
    started: Instant,
    last_received: &AtomicU64,
    requests: &mpsc::UnboundedSender<Vec<u8>>,
    dead_after: Duration,
) -> Error {
    let probe_after = dead_after / 3;
    let mut ticker = tokio::time::interval(Duration::from_millis(100).min(probe_after));
    let mut probed_after = None;
    loop {
        ticker.tick().await;
        let last = last_received.load(Ordering::Relaxed);
        let silence = started.elapsed().saturating_sub(Duration::from_millis(last));
        if silence >= dead_after {
            return Error::Timeout;
        }
        // A non-incremental request must be answered even when nothing on
        // the screen changed, so one pixel proves the link is alive.
        if silence >= probe_after && probed_after != Some(last) {
            let _ = requests.send(update_request(false, Rect { x: 0, y: 0, width: 1, height: 1 }));
            probed_after = Some(last);
        }
    }
}

async fn write_loop<W: AsyncWrite + Unpin>(
    writer: &mut W,
    requests: &mut mpsc::UnboundedReceiver<Vec<u8>>,
    input: &mut mpsc::UnboundedReceiver<Vec<u8>>,
    files: &mut mpsc::Receiver<Vec<u8>>,
) -> Result<(), Error> {
    loop {
        let message = tokio::select! {
            biased;
            Some(message) = requests.recv() => message,
            message = input.recv() => match message {
                Some(message) => message,
                None => return Ok(()),
            },
            Some(message) = files.recv() => message,
        };
        writer.write_all(&message).await?;
        writer.flush().await?;
    }
}

struct Decoders {
    zrle: Zrle,
    tight: Tight,
}

#[derive(Default)]
struct UpdateOutcome {
    resized: bool,
    cursor_changed: bool,
}

/// What the read loop updates and where it sends what it reads.
struct Reading<'a> {
    shared: &'a Shared,
    next_request: NextRequest<'a>,
    received_update: &'a AtomicBool,
    files: &'a mpsc::Sender<Incoming>,
    /// The server is TightVNC with file transfer, whose replies start
    /// with 0xFC.
    tight_files: bool,
    on_event: &'a (dyn Fn(Event) + Send + Sync),
}

async fn read_loop<R: AsyncRead + Unpin>(
    reader: &mut R,
    decoders: &mut Decoders,
    reading: Reading<'_>,
) -> Result<(), Error> {
    let Reading { shared, next_request, received_update, files, tight_files, on_event } = reading;
    loop {
        match reader.read_u8().await? {
            0 => {
                let outcome = read_framebuffer_update(reader, shared, decoders).await?;
                received_update.store(true, Ordering::Relaxed);
                on_event(Event::FramebufferUpdated);
                if outcome.cursor_changed {
                    on_event(Event::CursorChanged);
                }
                if !shared.pause.after_update() {
                    continue;
                }
                match next_request {
                    NextRequest::Now(requests) => {
                        let (width, height) = {
                            let fb = shared.framebuffer.lock().expect("framebuffer lock poisoned");
                            (fb.width(), fb.height())
                        };
                        let full = Rect { x: 0, y: 0, width, height };
                        // After a resize the new area is blank, so ask for all of it.
                        let _ = requests.send(update_request(!outcome.resized, full));
                    }
                    NextRequest::Paced(updates) => {
                        let _ = updates.send(outcome.resized);
                    }
                }
            }
            1 => {
                let mut header = [0u8; 5];
                reader.read_exact(&mut header).await?;
                let count = u16::from_be_bytes([header[3], header[4]]);
                let mut entries = vec![0u8; usize::from(count) * 6];
                reader.read_exact(&mut entries).await?;
            }
            2 => on_event(Event::Bell),
            3 => {
                let mut padding = [0u8; 3];
                reader.read_exact(&mut padding).await?;
                let length = reader.read_u32().await?;
                if length > MAX_CUT_TEXT {
                    let skipped =
                        tokio::io::copy(&mut (&mut *reader).take(u64::from(length)), &mut tokio::io::sink())
                            .await?;
                    if skipped < u64::from(length) {
                        return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
                    }
                    on_event(Event::CutTextTooLong { length });
                } else {
                    let mut bytes = vec![0u8; length as usize];
                    reader.read_exact(&mut bytes).await?;
                    on_event(Event::CutText(latin1_to_string(&bytes)));
                }
            }
            files::ULTRA_MESSAGE => {
                let message = files::read_ultra(reader).await?;
                let _ = files.send(Incoming::Ultra(message)).await;
            }
            files::TIGHT_MESSAGE if tight_files => {
                let reply = files::read_tight(reader).await?;
                let _ = files.send(Incoming::Tight(reply)).await;
            }
            other => return Err(Error::Protocol(format!("unknown server message {other}"))),
        }
    }
}

async fn read_framebuffer_update<R: AsyncRead + Unpin>(
    reader: &mut R,
    shared: &Shared,
    decoders: &mut Decoders,
) -> Result<UpdateOutcome, Error> {
    let mut outcome = UpdateOutcome::default();
    let _padding = reader.read_u8().await?;
    let rect_count = reader.read_u16().await?;
    for _ in 0..rect_count {
        let rect = Rect {
            x: reader.read_u16().await?,
            y: reader.read_u16().await?,
            width: reader.read_u16().await?,
            height: reader.read_u16().await?,
        };
        let encoding = reader.read_i32().await?;
        *shared.rect_counts.lock().expect("rect counts lock poisoned").entry(encoding).or_default() += 1;
        let (w, h) = (usize::from(rect.width), usize::from(rect.height));
        let framebuffer = &shared.framebuffer;

        match encoding {
            enc::RAW => {
                ensure_inside(framebuffer, rect)?;
                let mut pixels = vec![0u8; w * h * 4];
                reader.read_exact(&mut pixels).await?;
                lock(framebuffer).put_bgrx(rect, &pixels);
            }
            enc::COPY_RECT => {
                let src_x = reader.read_u16().await?;
                let src_y = reader.read_u16().await?;
                ensure_inside(framebuffer, rect)?;
                ensure_inside(framebuffer, Rect { x: src_x, y: src_y, ..rect })?;
                lock(framebuffer).copy_rect(rect, src_x, src_y);
            }
            enc::HEXTILE => {
                ensure_inside(framebuffer, rect)?;
                let rgba = hextile::read(reader, w, h).await?;
                lock(framebuffer).put_rgba(rect, &rgba);
            }
            enc::ZRLE => {
                ensure_inside(framebuffer, rect)?;
                let rgba = decoders.zrle.read(reader, w, h).await?;
                lock(framebuffer).put_rgba(rect, &rgba);
            }
            enc::TIGHT => {
                ensure_inside(framebuffer, rect)?;
                match decoders.tight.read(reader, w, h).await? {
                    TightRect::Pixels(rgba) => lock(framebuffer).put_rgba(rect, &rgba),
                    TightRect::Fill(color) => lock(framebuffer).fill(rect, color),
                }
            }
            enc::DESKTOP_SIZE => {
                check_screen_size(rect.width, rect.height)?;
                lock(framebuffer).resize(rect.width, rect.height);
                outcome.resized = true;
            }
            enc::EXTENDED_DESKTOP_SIZE => {
                let count = usize::from(reader.read_u8().await?);
                let mut padding = [0u8; 3];
                reader.read_exact(&mut padding).await?;
                let mut entries = vec![0u8; count * 16];
                reader.read_exact(&mut entries).await?;
                // x is the reason and y the status; a non-zero status
                // answers a resize request this client never sends.
                if rect.y == 0 {
                    check_screen_size(rect.width, rect.height)?;
                    let screens = entries.as_chunks::<16>().0.iter().map(parse_screen).collect();
                    let mut fb = lock(framebuffer);
                    if fb.width() != rect.width || fb.height() != rect.height {
                        fb.resize(rect.width, rect.height);
                        outcome.resized = true;
                    }
                    fb.set_screens(screens);
                }
            }
            enc::CURSOR => {
                let shape = cursor::read(reader, rect.width, rect.height, rect.x, rect.y).await?;
                let visible = rect.width > 0 && rect.height > 0;
                *shared.cursor.lock().expect("cursor lock poisoned") = visible.then_some(shape);
                outcome.cursor_changed = true;
            }
            enc::LAST_RECT => break,
            other => return Err(Error::Protocol(format!("unrequested encoding {other}"))),
        }
    }
    Ok(outcome)
}

fn parse_screen(entry: &[u8; 16]) -> Screen {
    let u16_at = |at: usize| u16::from_be_bytes([entry[at], entry[at + 1]]);
    Screen {
        id: u32::from_be_bytes([entry[0], entry[1], entry[2], entry[3]]),
        rect: Rect { x: u16_at(4), y: u16_at(6), width: u16_at(8), height: u16_at(10) },
    }
}

fn lock(framebuffer: &Mutex<Framebuffer>) -> std::sync::MutexGuard<'_, Framebuffer> {
    framebuffer.lock().expect("framebuffer lock poisoned")
}

fn check_screen_size(width: u16, height: u16) -> Result<(), Error> {
    let pixels = u32::from(width) * u32::from(height);
    if width > MAX_SCREEN_SIDE || height > MAX_SCREEN_SIDE || pixels > MAX_SCREEN_PIXELS {
        return Err(Error::Protocol(format!("remote screen of {width}x{height} is too large")));
    }
    Ok(())
}

fn ensure_inside(framebuffer: &Mutex<Framebuffer>, rect: Rect) -> Result<(), Error> {
    let fb = lock(framebuffer);
    if fb.contains(rect) {
        Ok(())
    } else {
        Err(Error::Protocol(format!("rectangle {rect:?} outside {}x{} framebuffer", fb.width(), fb.height())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paused_screen_owes_its_frame_until_it_resumes() {
        let pause = Pause::default();
        assert!(pause.after_update(), "not paused: the next frame is asked at once");
        pause.paused.store(true, Ordering::Relaxed);
        assert!(!pause.after_update(), "paused: held back");
        assert!(pause.owed.load(Ordering::Relaxed));

        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let framebuffer = Mutex::new(Framebuffer::new(4, 3));
        let (requests, mut sent) = mpsc::unbounded_channel();
        runtime.block_on(async {
            let resuming = resume(&pause, &framebuffer, &requests);
            tokio::pin!(resuming);
            let wait = Duration::from_millis(50);
            assert!(tokio::time::timeout(wait, &mut resuming).await.is_err());
            assert!(sent.try_recv().is_err(), "nothing while paused");
            pause.paused.store(false, Ordering::Relaxed);
            pause.resumed.notify_one();
            assert!(tokio::time::timeout(wait, &mut resuming).await.is_err());
            // The whole screen, not incremental.
            assert_eq!(
                sent.try_recv().unwrap(),
                update_request(false, Rect { x: 0, y: 0, width: 4, height: 3 })
            );
            assert!(!pause.owed.load(Ordering::Relaxed));
        });
    }

    #[test]
    fn the_reader_waits_once_the_file_queue_is_full() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let (queue, mut disk) = file_queue();
        runtime.block_on(async {
            for _ in 0..FILE_MESSAGES_QUEUED {
                queue.send(Incoming::Tight(files::TightReply::DownloadData(vec![0; 32]))).await.unwrap();
            }
            let wait = Duration::from_millis(50);
            let one_more = queue.send(Incoming::Tight(files::TightReply::DownloadEnd));
            assert!(tokio::time::timeout(wait, one_more).await.is_err(), "the reader waits for the disk");
            disk.recv().await.unwrap();
            let after = queue.send(Incoming::Tight(files::TightReply::DownloadEnd));
            assert!(tokio::time::timeout(wait, after).await.is_ok(), "and goes on once a message is written");
        });
    }
}
