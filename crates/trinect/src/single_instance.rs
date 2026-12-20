//! One Trinect per user: a start that finds another one running hands it
//! the command line and exits, so a click on the taskbar icon or
//! `trinect usuario@host` lands in the window already open.
//!
//! The endpoint is a named pipe on Windows and a socket in the user's
//! runtime folder on Linux. A start that cannot reach or create it runs on
//! its own, as before.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use eframe::egui;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::runtime::Handle;

/// A build under test keeps its own endpoint, so it neither hands its
/// command line to the installed app nor takes the installed app's.
const NAME: &str = if cfg!(debug_assertions) { "trinect-dev" } else { "trinect" };
/// Far more than a command line; a client that sends more is ignored.
const MAX_MESSAGE: u64 = 64 * 1024;
/// A client that connects and sends nothing does not hold a task.
const READ_TIMEOUT: Duration = Duration::from_secs(2);
/// Between a failed hand-over and a failed creation another start is
/// between the two steps too; the next round finds it.
const ROUNDS: usize = 3;
const ROUND_PAUSE: Duration = Duration::from_millis(100);

pub enum Start {
    /// No other instance: the command lines of later starts arrive here.
    First(Incoming),
    /// The running instance took the command line.
    Handed,
    /// No endpoint to share; this start runs on its own.
    Alone,
}

/// The command lines later starts handed over, for the app to read each
/// frame. An empty one asks only for the window.
pub struct Incoming {
    received: Receiver<Vec<String>>,
    window: Arc<Window>,
}

/// The app's main window, once it exists.
#[derive(Default)]
struct Window {
    ctx: OnceLock<egui::Context>,
    /// The `HWND`: a minimized window runs no frame to read the command
    /// line in, so the task that receives it brings the window back.
    #[cfg(windows)]
    hwnd: OnceLock<isize>,
}

impl Window {
    fn wake(&self) {
        #[cfg(windows)]
        if let Some(&hwnd) = self.hwnd.get() {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
            };
            let hwnd = hwnd as windows_sys::Win32::Foundation::HWND;
            // SAFETY: the handle is the app's main window, which lives as
            // long as the process; a stale one only makes the calls fail.
            unsafe {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                SetForegroundWindow(hwnd);
            }
        }
        if let Some(ctx) = self.ctx.get() {
            ctx.request_repaint();
        }
    }
}

impl Incoming {
    /// The window brought forward and woken when a command line arrives.
    pub fn attach(&self, cc: &eframe::CreationContext<'_>) {
        let _ = self.window.ctx.set(cc.egui_ctx.clone());
        #[cfg(windows)]
        if let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(cc)
            && let raw_window_handle::RawWindowHandle::Win32(handle) = handle.as_raw()
        {
            let _ = self.window.hwnd.set(handle.hwnd.get());
        }
    }

    pub fn try_recv(&self) -> Option<Vec<String>> {
        self.received.try_recv().ok()
    }
}

pub fn claim(args: &[String], runtime: &Handle) -> Start {
    let Some(endpoint) = endpoint() else { return Start::Alone };
    for round in 0..ROUNDS {
        if round > 0 {
            std::thread::sleep(ROUND_PAUSE);
        }
        match hand_over(&endpoint, args) {
            Ok(()) => return Start::Handed,
            Err(error) => log::debug!("instance.hand_over {endpoint:?}: {error}"),
        }
        match listen(&endpoint, runtime) {
            Ok(incoming) => return Start::First(incoming),
            Err(error) => log::debug!("instance.listen {endpoint:?}: {error}"),
        }
    }
    log::warn!("instance.alone {endpoint:?}");
    Start::Alone
}

/// Each argument ends in a NUL, which no argument can hold.
fn encode(args: &[String]) -> Vec<u8> {
    args.iter().flat_map(|arg| arg.bytes().chain([0])).collect()
}

fn decode(bytes: &[u8]) -> Option<Vec<String>> {
    let body = match bytes {
        [] => return Some(Vec::new()),
        [body @ .., 0] => body,
        _ => return None,
    };
    body.split(|&byte| byte == 0).map(|arg| String::from_utf8(arg.to_vec()).ok()).collect()
}

async fn receive(stream: impl AsyncRead + Unpin, send: Sender<Vec<String>>, window: Arc<Window>) {
    let mut bytes = Vec::new();
    let read = tokio::time::timeout(READ_TIMEOUT, stream.take(MAX_MESSAGE + 1).read_to_end(&mut bytes)).await;
    let args = match read {
        Ok(Ok(_)) if bytes.len() as u64 <= MAX_MESSAGE => decode(&bytes),
        _ => None,
    };
    let Some(args) = args else {
        log::warn!("instance.receive: {}", bytes.len());
        return;
    };
    if send.send(args).is_ok() {
        window.wake();
    }
}

#[cfg(windows)]
fn endpoint() -> Option<String> {
    let user = std::env::var("USERNAME").ok().filter(|user| !user.is_empty())?;
    Some(format!(r"\\.\pipe\{NAME}-{user}"))
}

#[cfg(windows)]
fn hand_over(endpoint: &str, args: &[String]) -> std::io::Result<()> {
    use std::io::Write;
    let mut pipe = std::fs::OpenOptions::new().write(true).open(endpoint)?;
    // This start came from a click or a command, so it may bring a window
    // forward; without passing that on, Windows only flashes the taskbar
    // button of the running instance.
    // SAFETY: takes a process id by value; ASFW_ANY names no process.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
            windows_sys::Win32::UI::WindowsAndMessaging::ASFW_ANY,
        )
    };
    pipe.write_all(&encode(args))
}

#[cfg(windows)]
fn listen(endpoint: &str, runtime: &Handle) -> std::io::Result<Incoming> {
    use tokio::net::windows::named_pipe::ServerOptions;
    let _entered = runtime.enter();
    // Fails when the pipe exists, so two starts cannot both become first.
    let first =
        ServerOptions::new().first_pipe_instance(true).reject_remote_clients(true).create(endpoint)?;
    let (send, received) = channel();
    let window = Arc::new(Window::default());
    let (endpoint, shared_window) = (endpoint.to_owned(), Arc::clone(&window));
    runtime.spawn(async move {
        let mut server = first;
        loop {
            let connected = server.connect().await;
            // The next instance exists before this one is read or dropped,
            // so the pipe never disappears and a start that comes meanwhile
            // finds it.
            let next = match ServerOptions::new().reject_remote_clients(true).create(&endpoint) {
                Ok(next) => next,
                Err(error) => {
                    log::warn!("instance.stopped {endpoint:?}: {error}");
                    return;
                }
            };
            let client = std::mem::replace(&mut server, next);
            match connected {
                Ok(()) => {
                    tokio::spawn(receive(client, send.clone(), Arc::clone(&shared_window)));
                }
                // A start that wrote and closed between the instance's
                // creation and `connect` (ERROR_NO_DATA): its command line
                // is lost, the pipe goes on.
                Err(error) => log::warn!("instance.connect {endpoint:?}: {error}"),
            }
        }
    });
    Ok(Incoming { received, window })
}

/// The runtime folder is the user's alone (mode 0700), unlike `/tmp`.
/// Without one there is no single instance.
#[cfg(unix)]
fn endpoint() -> Option<std::path::PathBuf> {
    let dirs = directories::BaseDirs::new()?;
    Some(dirs.runtime_dir()?.join(format!("{NAME}.sock")))
}

#[cfg(unix)]
fn hand_over(endpoint: &std::path::Path, args: &[String]) -> std::io::Result<()> {
    use std::io::Write;
    let mut stream = std::os::unix::net::UnixStream::connect(endpoint)?;
    stream.set_write_timeout(Some(READ_TIMEOUT))?;
    stream.write_all(&encode(args))
}

#[cfg(unix)]
fn listen(endpoint: &std::path::Path, runtime: &Handle) -> std::io::Result<Incoming> {
    use tokio::net::UnixListener;
    let _entered = runtime.enter();
    let listener = match UnixListener::bind(endpoint) {
        // Left by an instance that ended without removing it: the
        // hand-over just failed, and a live one would have answered.
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
            match std::os::unix::net::UnixStream::connect(endpoint) {
                Err(stale) if stale.kind() == std::io::ErrorKind::ConnectionRefused => {
                    std::fs::remove_file(endpoint)?;
                    UnixListener::bind(endpoint)?
                }
                _ => return Err(error),
            }
        }
        bound => bound?,
    };
    let (send, received) = channel();
    let window = Arc::new(Window::default());
    let (endpoint, shared_window) = (endpoint.to_owned(), Arc::clone(&window));
    runtime.spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    tokio::spawn(receive(stream, send.clone(), Arc::clone(&shared_window)));
                }
                // Too many open files, for one: the listener stays, and a
                // later start gets through once it clears.
                Err(error) => {
                    log::warn!("instance.accept {endpoint:?}: {error}");
                    tokio::time::sleep(ROUND_PAUSE).await;
                }
            }
        }
    });
    Ok(Incoming { received, window })
}

#[cfg(not(any(windows, unix)))]
fn endpoint() -> Option<String> {
    None
}

#[cfg(not(any(windows, unix)))]
fn hand_over(_: &str, _: &[String]) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(not(any(windows, unix)))]
fn listen(_: &str, _: &Handle) -> std::io::Result<Incoming> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_line_survives_the_trip() {
        let args =
            vec!["--ssh".to_owned(), "suporte".to_owned(), "192.0.2.10::2222".to_owned(), String::new()];
        assert_eq!(decode(&encode(&args)), Some(args));
        assert_eq!(decode(&encode(&[])), Some(Vec::new()));
    }

    #[test]
    fn a_cut_or_garbled_message_is_refused() {
        assert_eq!(decode(b"--ssh\0suporte"), None);
        assert_eq!(decode(b"\xff\0"), None);
    }

    #[tokio::test]
    async fn a_second_start_hands_its_command_line_to_the_first() {
        let runtime = Handle::current();
        let endpoint = test_endpoint();
        let first = listen(&endpoint, &runtime).expect("first instance");
        let args = vec!["usuario@192.0.2.10".to_owned()];
        tokio::task::spawn_blocking({
            let (endpoint, args) = (endpoint.clone(), args.clone());
            move || hand_over(&endpoint, &args)
        })
        .await
        .expect("hand-over task")
        .expect("hand-over");
        let received = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(received) = first.try_recv() {
                    return received;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the first instance got the command line");
        assert_eq!(received, args);
        // A second listener on the same endpoint is refused.
        assert!(listen(&endpoint, &runtime).is_err());
        #[cfg(unix)]
        let _ = std::fs::remove_file(&endpoint);
    }

    #[cfg(windows)]
    fn test_endpoint() -> String {
        format!(r"\\.\pipe\trinect-test-{}", std::process::id())
    }

    #[cfg(unix)]
    fn test_endpoint() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("trinect-test-{}.sock", std::process::id()))
    }
}
