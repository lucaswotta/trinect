//! SFTP against an in-memory server that drops the link at a chosen request,
//! a point the OpenSSH tests in Docker cannot stop at.

mod common;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use russh::server::{self, Auth, ChannelOpenHandle, Msg, Session};
use russh::{Channel, ChannelId, MethodKind, MethodSet};
use russh_sftp::protocol::{Attrs, Data, FileAttributes, Handle, OpenFlags, SftpHandle, Status, StatusCode};
use tokio::net::TcpListener;
use trinect_ssh::transfer::{Direction, Job, JobState, Problem, Request};
use trinect_ssh::{Config, Connection, Link, Transfers};

type Change = Box<dyn FnOnce(&mut Disk) + Send>;

#[derive(Default)]
struct Disk {
    /// Contents and permission bits.
    files: HashMap<String, (Vec<u8>, u32)>,
    dirs: HashSet<String>,
    /// The link drops on the first request of this kind for this path.
    drop_on: Option<(&'static str, String)>,
    /// Each file created by an open, with the permissions it asked for.
    created: Vec<(String, Option<u32>)>,
    /// Runs on the first open of this path, as a file changing under a copy.
    on_open: Option<(String, Change)>,
    /// Appended to this path each time it is opened, like a log being
    /// written while it is read.
    grows: Option<(String, Vec<u8>)>,
    /// The server answers the `sftp` subsystem with a failure.
    refuse_sftp: bool,
}

impl Disk {
    fn new(files: &[(&str, &[u8], u32)]) -> Arc<Mutex<Self>> {
        let mut disk = Disk { dirs: ["/".to_string(), "/srv".to_string()].into(), ..Disk::default() };
        for (path, contents, mode) in files {
            disk.files.insert(path.to_string(), (contents.to_vec(), *mode));
        }
        Arc::new(Mutex::new(disk))
    }
}

fn ok(id: u32) -> Status {
    Status { id, status_code: StatusCode::Ok, error_message: "Ok".into(), language_tag: "en-US".into() }
}

struct FakeSftp {
    disk: Arc<Mutex<Disk>>,
    handles: HashMap<String, String>,
    next_handle: u32,
    link: server::Handle,
    channel: ChannelId,
}

impl FakeSftp {
    /// Closes the channel when `op` on `path` is the one set to drop; the
    /// request then gets no answer, as on a link that went down.
    async fn drops(&self, op: &str, path: &str) -> bool {
        let hit = {
            let mut disk = self.disk.lock().unwrap();
            let hit = disk.drop_on.as_ref().is_some_and(|(on, at)| *on == op && at == path);
            if hit {
                disk.drop_on = None;
            }
            hit
        };
        if hit {
            let _ = self.link.close(self.channel).await;
        }
        hit
    }

    fn path_of(&self, handle: &str) -> Result<String, StatusCode> {
        self.handles.get(handle).cloned().ok_or(StatusCode::Failure)
    }

    fn attrs(&self, path: &str) -> Result<FileAttributes, StatusCode> {
        let disk = self.disk.lock().unwrap();
        let (size, permissions) = if let Some((contents, mode)) = disk.files.get(path) {
            (contents.len() as u64, 0o100000 | mode)
        } else if disk.dirs.contains(path) {
            (0, 0o040755)
        } else {
            return Err(StatusCode::NoSuchFile);
        };
        Ok(FileAttributes {
            size: Some(size),
            uid: Some(1000),
            gid: Some(1000),
            permissions: Some(permissions),
            mtime: Some(1),
            atime: Some(1),
            ..FileAttributes::empty()
        })
    }
}

impl russh_sftp::server::Handler for FakeSftp {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported
    }

    async fn open(
        &mut self,
        id: u32,
        filename: String,
        pflags: OpenFlags,
        attrs: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        if self.drops("open", &filename).await {
            std::future::pending::<()>().await;
        }
        {
            let mut disk = self.disk.lock().unwrap();
            if disk.on_open.as_ref().is_some_and(|(path, _)| *path == filename) {
                let (_, change) = disk.on_open.take().unwrap();
                change(&mut disk);
            }
            let exists = disk.files.contains_key(&filename);
            if exists && pflags.contains(OpenFlags::EXCLUDE) {
                return Err(StatusCode::Failure);
            }
            if !exists {
                if !pflags.contains(OpenFlags::CREATE) {
                    return Err(StatusCode::NoSuchFile);
                }
                disk.files.insert(filename.clone(), (Vec::new(), attrs.permissions.unwrap_or(0o644)));
                disk.created.push((filename.clone(), attrs.permissions));
            }
            if pflags.contains(OpenFlags::TRUNCATE) {
                disk.files.get_mut(&filename).unwrap().0.clear();
            }
            if let Some((path, more)) = disk.grows.clone()
                && path == filename
            {
                disk.files.get_mut(&filename).unwrap().0.extend(more);
            }
        }
        self.next_handle += 1;
        let handle = format!("h{}", self.next_handle);
        self.handles.insert(handle.clone(), filename);
        Ok(Handle { id, handle: handle.into() })
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, Self::Error> {
        let handle = String::from_utf8_lossy(handle.as_bytes()).into_owned();
        self.handles.remove(&handle);
        Ok(ok(id))
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, Self::Error> {
        let path = self.path_of(&String::from_utf8_lossy(handle.as_bytes()))?;
        if self.drops("read", &path).await {
            std::future::pending::<()>().await;
        }
        let disk = self.disk.lock().unwrap();
        let contents = &disk.files.get(&path).ok_or(StatusCode::NoSuchFile)?.0;
        let start = offset as usize;
        if start >= contents.len() {
            return Err(StatusCode::Eof);
        }
        let end = contents.len().min(start + len as usize);
        Ok(Data { id, data: contents[start..end].to_vec() })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        let path = self.path_of(&String::from_utf8_lossy(handle.as_bytes()))?;
        if self.drops("write", &path).await {
            std::future::pending::<()>().await;
        }
        let mut disk = self.disk.lock().unwrap();
        let contents = &mut disk.files.get_mut(&path).ok_or(StatusCode::NoSuchFile)?.0;
        let end = offset as usize + data.len();
        if contents.len() < end {
            contents.resize(end, 0);
        }
        contents[offset as usize..end].copy_from_slice(&data);
        Ok(ok(id))
    }

    async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        Ok(Attrs { id, attrs: self.attrs(&path)? })
    }

    async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        Ok(Attrs { id, attrs: self.attrs(&path)? })
    }

    async fn setstat(&mut self, id: u32, path: String, attrs: FileAttributes) -> Result<Status, Self::Error> {
        let mut disk = self.disk.lock().unwrap();
        let file = disk.files.get_mut(&path).ok_or(StatusCode::NoSuchFile)?;
        if let Some(permissions) = attrs.permissions {
            file.1 = permissions & 0o7777;
        }
        Ok(ok(id))
    }

    async fn remove(&mut self, id: u32, filename: String) -> Result<Status, Self::Error> {
        let mut disk = self.disk.lock().unwrap();
        disk.files.remove(&filename).ok_or(StatusCode::NoSuchFile)?;
        Ok(ok(id))
    }

    async fn rename(&mut self, id: u32, oldpath: String, newpath: String) -> Result<Status, Self::Error> {
        let mut disk = self.disk.lock().unwrap();
        // SFTP version 3 refuses to rename over an existing file.
        if disk.files.contains_key(&newpath) {
            return Err(StatusCode::Failure);
        }
        let file = disk.files.remove(&oldpath).ok_or(StatusCode::NoSuchFile)?;
        disk.files.insert(newpath, file);
        Ok(ok(id))
    }

    async fn mkdir(&mut self, id: u32, path: String, _attrs: FileAttributes) -> Result<Status, Self::Error> {
        self.disk.lock().unwrap().dirs.insert(path);
        Ok(ok(id))
    }
}

/// Accepts the test password and serves [`FakeSftp`] on the `sftp`
/// subsystem.
struct SftpServer {
    disk: Arc<Mutex<Disk>>,
    channels: HashMap<ChannelId, Channel<Msg>>,
}

impl server::Handler for SftpServer {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(if user == USER && password == PASSWORD { Auth::Accept } else { Auth::reject() })
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let refused = self.disk.lock().unwrap().refuse_sftp;
        let Some(stream) = self.channels.remove(&channel).filter(|_| name == "sftp" && !refused) else {
            return session.channel_failure(channel);
        };
        session.channel_success(channel)?;
        let sftp = FakeSftp {
            disk: Arc::clone(&self.disk),
            handles: HashMap::new(),
            next_handle: 0,
            link: session.handle(),
            channel,
        };
        russh_sftp::server::run(stream.into_stream(), sftp).await;
        Ok(())
    }
}

async fn start(disk: &Arc<Mutex<Disk>>) -> u16 {
    let config = Arc::new(server::Config {
        keys: vec![russh::keys::load_secret_key(fixture("host_a"), None).unwrap()],
        methods: MethodSet::from(&[MethodKind::Password][..]),
        ..server::Config::default()
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let disk = Arc::clone(disk);
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let handler = SftpServer { disk: Arc::clone(&disk), channels: HashMap::new() };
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

fn sftp_config(port: u16, dir: &TempDir) -> Config {
    Config { password: Some(PASSWORD.into()), ..config(port, dir) }
}

async fn wait_done(transfers: &Transfers, id: u64) -> Job {
    let started = Instant::now();
    loop {
        let job = transfers.jobs().into_iter().find(|job| job.id == id).unwrap();
        if job.state.is_finished() {
            return job;
        }
        assert!(started.elapsed() < Duration::from_secs(30), "sem conclusão: {job:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_refused_subsystem_is_named_without_words() {
    let dir = TempDir::new("fake-refuse");
    let disk = Disk::new(&[]);
    disk.lock().unwrap().refuse_sftp = true;
    let port = start(&disk).await;
    let connection = Connection::open(&sftp_config(port, &dir), accept_all()).await.unwrap();
    let error = connection.sftp().await.err().expect("the subsystem was refused");
    // The app words the sentence; the crate only names the protocol.
    assert!(matches!(&error, trinect_ssh::Error::Refused(what) if what == "SFTP"), "{error}");
}

#[tokio::test]
async fn write_file_keeps_the_original_when_the_link_drops() {
    let dir = TempDir::new("fake-write");
    let disk = Disk::new(&[("/srv/segredo.env", b"TOKEN=antigo", 0o600)]);
    let port = start(&disk).await;
    let connection = Connection::open(&sftp_config(port, &dir), accept_all()).await.unwrap();
    let sftp = connection.sftp().await.unwrap();

    // A temporary file left with the default mode by an earlier save.
    disk.lock().unwrap().files.insert("/srv/segredo.env.trinect-tmp".into(), (b"velho".to_vec(), 0o644));
    disk.lock().unwrap().drop_on = Some(("write", "/srv/segredo.env.trinect-tmp".into()));
    let error = sftp.write_file("/srv/segredo.env", b"TOKEN=novo").await.unwrap_err();
    assert!(error.is_retryable(), "{error}");

    let disk = disk.lock().unwrap();
    assert_eq!(disk.files["/srv/segredo.env"], (b"TOKEN=antigo".to_vec(), 0o600));
    // Created anew, readable by the user only, before any byte was sent.
    assert_eq!(disk.created, [("/srv/segredo.env.trinect-tmp".to_string(), Some(0o600))]);
    assert_eq!(disk.files["/srv/segredo.env.trinect-tmp"].1, 0o600);
}

#[tokio::test]
async fn write_file_gives_the_temporary_file_the_original_mode() {
    let dir = TempDir::new("fake-write-mode");
    let disk = Disk::new(&[("/srv/app.conf", b"antigo", 0o640)]);
    let port = start(&disk).await;
    let connection = Connection::open(&sftp_config(port, &dir), accept_all()).await.unwrap();
    let sftp = connection.sftp().await.unwrap();

    assert!(sftp.write_file("/srv/app.conf", b"novo").await.unwrap());
    let disk = disk.lock().unwrap();
    assert_eq!(disk.files["/srv/app.conf"], (b"novo".to_vec(), 0o640));
    assert!(!disk.files.contains_key("/srv/app.conf.trinect-tmp"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retry_does_not_resume_a_part_it_never_truncated() {
    let dir = TempDir::new("fake-part");
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("fake-part");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("envio.log"), "novo-conteudo").unwrap();
    // Left by another file of the same name, on each side.
    std::fs::write(work.join("app.log.part"), "ANTIGO").unwrap();
    let disk =
        Disk::new(&[("/srv/app.log", b"novo-conteudo", 0o644), ("/srv/envio.log.part", b"ANTIGO", 0o644)]);
    let port = start(&disk).await;
    let link = Arc::new(Link::new(sftp_config(port, &dir), accept_all()));
    let transfers = Transfers::start(link, &tokio::runtime::Handle::current(), || {});

    // The first attempt drops before the part is truncated.
    disk.lock().unwrap().drop_on = Some(("open", "/srv/app.log".into()));
    let id = transfers.push(Request {
        direction: Direction::Download,
        local: work.join("app.log"),
        remote: "/srv/app.log".into(),
    });
    let job = wait_done(&transfers, id).await;
    assert_eq!((job.state, job.resumed_from), (JobState::Done, None));
    assert_eq!(std::fs::read(work.join("app.log")).unwrap(), b"novo-conteudo");

    disk.lock().unwrap().drop_on = Some(("open", "/srv/envio.log.part".into()));
    let id = transfers.push(Request {
        direction: Direction::Upload,
        local: work.join("envio.log"),
        remote: "/srv/envio.log".into(),
    });
    let job = wait_done(&transfers, id).await;
    assert_eq!((job.state, job.resumed_from), (JobState::Done, None));
    assert_eq!(disk.lock().unwrap().files["/srv/envio.log"].0, b"novo-conteudo");

    std::fs::remove_dir_all(&work).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_grows_is_copied_whole_or_not_at_all() {
    let dir = TempDir::new("fake-grow");
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("fake-grow");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let disk = Disk::new(&[("/srv/app.log", b"linha 1\n", 0o644)]);
    // The log grows on every open: the download stops at the size its
    // stat saw instead of retrying until it gives up.
    disk.lock().unwrap().grows = Some(("/srv/app.log".into(), b"linha 2\n".to_vec()));
    let port = start(&disk).await;
    let link = Arc::new(Link::new(sftp_config(port, &dir), accept_all()));
    let transfers = Transfers::start(link, &tokio::runtime::Handle::current(), || {});

    let id = transfers.push(Request {
        direction: Direction::Download,
        local: work.join("app.log"),
        remote: "/srv/app.log".into(),
    });
    let job = wait_done(&transfers, id).await;
    assert_eq!((job.state, job.resumed_from), (JobState::Done, None));
    assert_eq!(std::fs::read(work.join("app.log")).unwrap(), b"linha 1\n");

    // The local file grows after its size was taken: the upload fails and
    // the remote file is not replaced by a copy of the wrong length.
    let local = work.join("envio.log");
    std::fs::write(&local, "linha 1\n").unwrap();
    let grown = local.clone();
    disk.lock().unwrap().on_open = Some((
        "/srv/envio.log.part".into(),
        Box::new(move |_: &mut Disk| {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new().append(true).open(&grown).unwrap();
            file.write_all(b"linha 2\n").unwrap();
        }),
    ));
    let id = transfers.push(Request { direction: Direction::Upload, local, remote: "/srv/envio.log".into() });
    let job = wait_done(&transfers, id).await;
    assert!(matches!(&job.state, JobState::Failed(Problem::LocalChanged { total: 8, .. })), "{job:?}");
    assert!(!disk.lock().unwrap().files.contains_key("/srv/envio.log"));

    std::fs::remove_dir_all(&work).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_failed_job_deletes_its_part() {
    let dir = TempDir::new("fake-discard");
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("fake-discard");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let disk = Disk::new(&[("/srv/app.log", b"conteudo", 0o644)]);
    let port = start(&disk).await;
    let link = Arc::new(Link::new(sftp_config(port, &dir), accept_all()));
    let transfers = Transfers::start(link, &tokio::runtime::Handle::current(), || {});

    // A folder where the file goes: the copy is whole, the rename fails.
    std::fs::create_dir_all(work.join("app.log")).unwrap();
    let id = transfers.push(Request {
        direction: Direction::Download,
        local: work.join("app.log"),
        remote: "/srv/app.log".into(),
    });
    assert!(matches!(wait_done(&transfers, id).await.state, JobState::Failed(_)));
    let part = work.join("app.log.part");
    assert!(part.exists());

    // The local file grows during the upload, which fails with its part
    // left on the server, as in a web root.
    let local = work.join("envio.log");
    std::fs::write(&local, "linha 1\n").unwrap();
    let grown = local.clone();
    disk.lock().unwrap().on_open = Some((
        "/srv/envio.log.part".into(),
        Box::new(move |_: &mut Disk| {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new().append(true).open(&grown).unwrap();
            file.write_all(b"linha 2\n").unwrap();
        }),
    ));
    let upload =
        transfers.push(Request { direction: Direction::Upload, local, remote: "/srv/envio.log".into() });
    assert!(matches!(wait_done(&transfers, upload).await.state, JobState::Failed(_)));
    assert!(disk.lock().unwrap().files.contains_key("/srv/envio.log.part"));

    transfers.remove(id);
    transfers.clear_finished();
    assert!(transfers.jobs().is_empty());
    let started = Instant::now();
    while part.exists() || disk.lock().unwrap().files.contains_key("/srv/envio.log.part") {
        assert!(started.elapsed() < Duration::from_secs(10), "the parts stayed");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    std::fs::remove_dir_all(&work).unwrap();
}
