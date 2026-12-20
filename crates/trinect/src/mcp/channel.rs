//! The channel between `trinect mcp` and the window: one JSON object per
//! line each way, on an endpoint of its own beside the single instance
//! one (`trinect-mcp-<user>` pipe on Windows, `trinect-mcp.sock` in the
//! runtime folder on Linux).
//!
//! The window listens only while MCP is on, and only the user who runs it
//! gets in: on Windows the pipe's access list names that user alone, on
//! Linux the socket is the user's (0600, in a 0700 folder) and a peer of
//! another uid is dropped.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::runtime::Handle;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;

use super::read_line;

/// From `trinect mcp` to the window.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Request {
    /// The name the MCP client gave in `clientInfo`, for the notice at the
    /// top of the window; sent once, before any call.
    Hello { client: String },
    Call {
        id: u64,
        tool: String,
        #[serde(default)]
        arguments: Value,
    },
}

/// From the window to `trinect mcp`: the `CallToolResult` of a call.
#[derive(Debug, Serialize, Deserialize)]
pub struct Reply {
    pub id: u64,
    pub result: Value,
}

/// One `trinect mcp` connected to the window.
pub type ClientId = u64;

/// What the window reads from the channel each frame.
pub enum Event {
    Hello(ClientId, String),
    Call(ClientId, Call),
    Gone(ClientId),
}

/// A tool call waiting for the window, which answers on `reply`.
pub struct Call {
    pub tool: String,
    pub arguments: Value,
    pub reply: oneshot::Sender<Value>,
}

type Wake = Arc<dyn Fn() + Send + Sync>;

/// The window's end. Dropping it closes the endpoint and every client.
pub struct Listener {
    events: std::sync::mpsc::Receiver<Event>,
    task: JoinHandle<()>,
    /// Its drop ends the task of each client.
    _stop: watch::Sender<()>,
    #[cfg(unix)]
    endpoint: std::path::PathBuf,
}

impl Listener {
    pub fn try_recv(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.task.abort();
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.endpoint);
    }
}

/// Opens the endpoint; `wake` runs after each event, to bring a frame.
pub fn listen(runtime: &Handle, wake: impl Fn() + Send + Sync + 'static) -> io::Result<Listener> {
    let endpoint = endpoint().ok_or(io::ErrorKind::NotFound)?;
    listen_at(endpoint, runtime, Arc::new(wake))
}

pub async fn connect() -> io::Result<Client> {
    connect_at(&endpoint().ok_or(io::ErrorKind::NotFound)?).await
}

/// Reads the requests of one client until it leaves or the window stops
/// listening; each call is answered in the order the window finishes it.
async fn serve(
    stream: impl AsyncRead + AsyncWrite + Send + 'static,
    client: ClientId,
    events: std::sync::mpsc::Sender<Event>,
    wake: Wake,
    mut stop: watch::Receiver<()>,
) {
    let (read, mut write) = tokio::io::split(stream);
    let (replies, mut outgoing) = tokio::sync::mpsc::unbounded_channel::<Reply>();
    let writer = async move {
        while let Some(reply) = outgoing.recv().await {
            let mut line = serde_json::to_vec(&reply).expect("a reply is plain JSON");
            line.push(b'\n');
            if write.write_all(&line).await.is_err() {
                break;
            }
        }
    };
    let reader = async {
        let mut reader = BufReader::new(read);
        while let Ok(Some(line)) = read_line(&mut reader).await {
            let event = match serde_json::from_slice::<Request>(&line) {
                Ok(Request::Hello { client: name }) => Event::Hello(client, name),
                Ok(Request::Call { id, tool, arguments }) => {
                    let (reply, answer) = oneshot::channel();
                    let replies = replies.clone();
                    tokio::spawn(async move {
                        // The window dropped the call: it closed meanwhile.
                        let result = answer.await.unwrap_or_else(|_| super::tools::closed());
                        let _ = replies.send(Reply { id, result });
                    });
                    Event::Call(client, Call { tool, arguments, reply })
                }
                Err(error) => {
                    log::warn!("mcp.channel.request: {error}");
                    break;
                }
            };
            if events.send(event).is_err() {
                break;
            }
            wake();
        }
    };
    tokio::select! {
        () = reader => {}
        () = writer => {}
        _ = stop.changed() => {}
    }
    let _ = events.send(Event::Gone(client));
    wake();
}

/// `trinect mcp`'s end. Calls may overlap: each waits for its own reply.
#[derive(Clone)]
pub struct Client {
    inner: Arc<ClientInner>,
}

struct ClientInner {
    write: tokio::sync::Mutex<Box<dyn AsyncWrite + Send + Unpin>>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>,
    next: AtomicU64,
    /// The window closed the channel or stopped listening.
    closed: Arc<AtomicBool>,
    reader: JoinHandle<()>,
}

impl Drop for ClientInner {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Client {
    fn new(stream: impl AsyncRead + AsyncWrite + Send + 'static) -> Self {
        let (read, write) = tokio::io::split(stream);
        let pending = Arc::new(Mutex::new(HashMap::<u64, oneshot::Sender<Value>>::new()));
        let closed = Arc::new(AtomicBool::new(false));
        let reader = tokio::spawn({
            let (pending, closed) = (Arc::clone(&pending), Arc::clone(&closed));
            async move {
                let mut reader = BufReader::new(read);
                while let Ok(Some(line)) = read_line(&mut reader).await {
                    match serde_json::from_slice::<Reply>(&line) {
                        Ok(reply) => {
                            let waiting = pending.lock().expect("pending calls").remove(&reply.id);
                            if let Some(waiting) = waiting {
                                let _ = waiting.send(reply.result);
                            }
                        }
                        Err(error) => {
                            log::warn!("mcp.channel.reply: {error}");
                            break;
                        }
                    }
                }
                closed.store(true, Ordering::Relaxed);
                // The calls still waiting fail with their senders gone.
                pending.lock().expect("pending calls").clear();
            }
        });
        let inner = ClientInner {
            write: tokio::sync::Mutex::new(Box::new(write)),
            pending,
            next: AtomicU64::new(1),
            closed,
            reader,
        };
        Self { inner: Arc::new(inner) }
    }

    pub fn closed(&self) -> bool {
        self.inner.closed.load(Ordering::Relaxed)
    }

    pub async fn hello(&self, client: &str) -> io::Result<()> {
        self.send(&Request::Hello { client: client.to_owned() }).await
    }

    /// The `CallToolResult` of the tool, or an error when the window went
    /// away before answering.
    pub async fn call(&self, tool: &str, arguments: Value) -> io::Result<Value> {
        let id = self.inner.next.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = oneshot::channel();
        self.inner.pending.lock().expect("pending calls").insert(id, reply);
        self.send(&Request::Call { id, tool: tool.to_owned(), arguments }).await?;
        answer.await.map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    async fn send(&self, request: &Request) -> io::Result<()> {
        if self.closed() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let mut line = serde_json::to_vec(request).expect("a request is plain JSON");
        line.push(b'\n');
        let mut write = self.inner.write.lock().await;
        write.write_all(&line).await?;
        write.flush().await
    }
}

#[cfg(windows)]
fn endpoint() -> Option<String> {
    let user = std::env::var("USERNAME").ok().filter(|user| !user.is_empty())?;
    Some(format!(r"\\.\pipe\{}-mcp-{user}", crate::single_instance::NAME))
}

#[cfg(windows)]
fn listen_at(endpoint: String, runtime: &Handle, wake: Wake) -> io::Result<Listener> {
    let access = owner_only()?;
    let _entered = runtime.enter();
    // Fails when the pipe exists: a second window cannot take it.
    let first = create(&endpoint, true, &access)?;
    let (send, events) = std::sync::mpsc::channel();
    let (stop, stopped) = watch::channel(());
    let task = runtime.spawn(async move {
        let mut server = first;
        let mut clients: ClientId = 0;
        loop {
            let connected = server.connect().await;
            // The next instance exists before this one is served, so a
            // client that comes meanwhile finds the pipe.
            let next = match create(&endpoint, false, &access) {
                Ok(next) => next,
                Err(error) => {
                    log::warn!("mcp.channel.stopped: {error}");
                    return;
                }
            };
            let stream = std::mem::replace(&mut server, next);
            match connected {
                Ok(()) => {
                    clients += 1;
                    let (send, wake, stopped) = (send.clone(), Arc::clone(&wake), stopped.clone());
                    tokio::spawn(serve(stream, clients, send, wake, stopped));
                }
                Err(error) => log::warn!("mcp.channel.connect: {error}"),
            }
        }
    });
    Ok(Listener { events, task, _stop: stop })
}

/// The security descriptor, in SDDL, that lets only the user of this
/// process open the pipe, NUL-terminated.
#[cfg(windows)]
fn owner_only() -> io::Result<Vec<u16>> {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo handle of this process needs no closing; `token`
    // receives a handle closed below.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut size = 0u32;
    // SAFETY: asks only for the size; no buffer is given to write.
    unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut size) };
    // Words of 8 bytes: TOKEN_USER holds a pointer and is aligned for it.
    let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
    // SAFETY: the buffer holds at least `size` bytes.
    let read = unsafe { GetTokenInformation(token, TokenUser, buffer.as_mut_ptr().cast(), size, &mut size) };
    let error = io::Error::last_os_error();
    // SAFETY: the token opened above, used no more.
    unsafe { CloseHandle(token) };
    if read == 0 {
        return Err(error);
    }
    // SAFETY: GetTokenInformation wrote a TOKEN_USER at the start of the
    // buffer; its SID points into the buffer, which lives below.
    let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let mut text: *mut u16 = std::ptr::null_mut();
    // SAFETY: `sid` is valid while `buffer` lives; `text` is freed below.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the conversion wrote a NUL-terminated string at `text`.
    let sid = unsafe {
        let length = (0..).take_while(|&index| *text.add(index) != 0).count();
        std::slice::from_raw_parts(text, length).to_vec()
    };
    // SAFETY: allocated by ConvertSidToStringSidW and used no more.
    unsafe { LocalFree(text.cast()) };
    // A protected access list with one entry: all access to that user.
    Ok("D:P(A;;GA;;;".encode_utf16().chain(sid).chain(")".encode_utf16()).chain([0]).collect())
}

#[cfg(windows)]
fn create(
    endpoint: &str,
    first: bool,
    access: &[u16],
) -> io::Result<tokio::net::windows::named_pipe::NamedPipeServer> {
    use tokio::net::windows::named_pipe::ServerOptions;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    let mut descriptor = std::ptr::null_mut();
    // SAFETY: `access` ends in a NUL; the descriptor is freed below.
    let converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            access.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    };
    if converted == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    // SAFETY: `attributes` and the descriptor it points to outlive the
    // call, which copies what it needs.
    let created = unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(endpoint, (&raw mut attributes).cast())
    };
    // SAFETY: allocated by the conversion above and used no more.
    unsafe { LocalFree(descriptor) };
    created
}

#[cfg(windows)]
async fn connect_at(endpoint: &str) -> io::Result<Client> {
    use tokio::net::windows::named_pipe::ClientOptions;
    const ERROR_PIPE_BUSY: i32 = 231;
    let mut tries = 0;
    loop {
        match ClientOptions::new().open(endpoint) {
            Ok(pipe) => return Ok(Client::new(pipe)),
            // Every instance taken for a moment, between a connect and the
            // next instance.
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY) && tries < 20 => {
                tries += 1;
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(unix)]
fn endpoint() -> Option<std::path::PathBuf> {
    let dirs = directories::BaseDirs::new()?;
    Some(dirs.runtime_dir()?.join(format!("{}-mcp.sock", crate::single_instance::NAME)))
}

#[cfg(unix)]
fn listen_at(endpoint: std::path::PathBuf, runtime: &Handle, wake: Wake) -> io::Result<Listener> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use tokio::net::UnixListener;
    let _entered = runtime.enter();
    let listener = match UnixListener::bind(&endpoint) {
        // Left by a window that ended without removing it.
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
            match std::os::unix::net::UnixStream::connect(&endpoint) {
                Err(stale) if stale.kind() == io::ErrorKind::ConnectionRefused => {
                    std::fs::remove_file(&endpoint)?;
                    UnixListener::bind(&endpoint)?
                }
                _ => return Err(error),
            }
        }
        bound => bound?,
    };
    std::fs::set_permissions(&endpoint, std::fs::Permissions::from_mode(0o600))?;
    // The socket was just made by this process: its owner is this user.
    let owner = std::fs::metadata(&endpoint)?.uid();
    let (send, events) = std::sync::mpsc::channel();
    let (stop, stopped) = watch::channel(());
    let task = runtime.spawn(async move {
        let mut clients: ClientId = 0;
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let peer = stream.peer_cred().map(|cred| cred.uid());
                    if peer.as_ref().ok() != Some(&owner) {
                        log::warn!("mcp.channel.refused: {peer:?}");
                        continue;
                    }
                    clients += 1;
                    let (send, wake, stopped) = (send.clone(), Arc::clone(&wake), stopped.clone());
                    tokio::spawn(serve(stream, clients, send, wake, stopped));
                }
                Err(error) => {
                    log::warn!("mcp.channel.accept: {error}");
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            }
        }
    });
    Ok(Listener { events, task, _stop: stop, endpoint })
}

#[cfg(unix)]
async fn connect_at(endpoint: &std::path::Path) -> io::Result<Client> {
    Ok(Client::new(tokio::net::UnixStream::connect(endpoint).await?))
}

#[cfg(not(any(windows, unix)))]
fn endpoint() -> Option<String> {
    None
}

#[cfg(not(any(windows, unix)))]
fn listen_at(_: String, _: &Handle, _: Wake) -> io::Result<Listener> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(not(any(windows, unix)))]
async fn connect_at(_: &str) -> io::Result<Client> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[cfg(windows)]
    fn test_endpoint(name: &str) -> String {
        format!(r"\\.\pipe\trinect-test-mcp-{name}-{}", std::process::id())
    }

    #[cfg(unix)]
    fn test_endpoint(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("trinect-test-mcp-{name}-{}.sock", std::process::id()))
    }

    async fn next_event(listener: &Listener) -> Event {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(event) = listener.try_recv() {
                    return event;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("an event from the channel")
    }

    #[tokio::test]
    async fn a_call_goes_to_the_window_and_its_reply_comes_back() {
        let endpoint = test_endpoint("call");
        let listener = listen_at(endpoint.clone(), &Handle::current(), Arc::new(|| {})).expect("listen");
        let client = connect_at(&endpoint).await.expect("connect");
        client.hello("Claude Code").await.expect("hello");
        let Event::Hello(id, name) = next_event(&listener).await else { panic!("hello first") };
        assert_eq!(name, "Claude Code");
        let call = tokio::spawn({
            let client = client.clone();
            async move { client.call("listar_conexoes", serde_json::json!({"filtro": "pdv"})).await }
        });
        let Event::Call(from, call_in) = next_event(&listener).await else { panic!("a call") };
        assert_eq!((from, call_in.tool.as_str()), (id, "listar_conexoes"));
        assert_eq!(call_in.arguments["filtro"], "pdv");
        call_in.reply.send(serde_json::json!({"content": []})).unwrap();
        let result = call.await.unwrap().expect("reply");
        assert_eq!(result, serde_json::json!({"content": []}));
        drop(client);
        assert!(matches!(next_event(&listener).await, Event::Gone(gone) if gone == id));
    }

    #[tokio::test]
    async fn a_call_fails_when_the_window_stops_listening() {
        let endpoint = test_endpoint("stop");
        let listener = listen_at(endpoint.clone(), &Handle::current(), Arc::new(|| {})).expect("listen");
        let client = connect_at(&endpoint).await.expect("connect");
        let call = tokio::spawn({
            let client = client.clone();
            async move { client.call("listar_sessoes", Value::Null).await }
        });
        let Event::Call(..) = next_event(&listener).await else { panic!("a call") };
        drop(listener);
        let result =
            tokio::time::timeout(Duration::from_secs(5), call).await.expect("the call ends").unwrap();
        // Either the reply that the window closed, or the channel gone.
        if let Ok(result) = result {
            assert_eq!(result["isError"], true);
        }
        assert!(connect_at(&endpoint).await.is_err(), "the endpoint is gone");
    }

    #[tokio::test]
    async fn a_second_window_cannot_take_the_endpoint() {
        let endpoint = test_endpoint("twice");
        let _first = listen_at(endpoint.clone(), &Handle::current(), Arc::new(|| {})).expect("listen");
        let second = listen_at(endpoint.clone(), &Handle::current(), Arc::new(|| {}));
        // On Linux the live socket answers, so the second bind is refused too.
        assert!(second.is_err());
    }
}
