//! Files over VNC against scripted UltraVNC and TightVNC servers.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex};
use tokio::sync::mpsc;
use trinect_rfb::{Channel, Config, Event, FileError, FileEvent, Session, connect};

const ULTRA_FT_VERSION: i32 = 0xFFFF_8002_u32 as i32;

async fn read_n(server: &mut DuplexStream, n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    server.read_exact(&mut buf).await.unwrap();
    buf
}

async fn server_init(server: &mut DuplexStream) {
    let mut init = vec![0, 4, 0, 4];
    init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
    init.extend_from_slice(&4u32.to_be_bytes());
    init.extend_from_slice(b"host");
    server.write_all(&init).await.unwrap();
}

/// A client message the scripts look at; the rest is answered or skipped
/// by `next`.
#[derive(Debug)]
enum Client {
    Encodings(Vec<i32>),
    Ultra { kind: u8, param: u16, size: u32, payload: Vec<u8>, size_high: u32 },
    Tight { code: u32, body: Vec<u8> },
}

struct Fake {
    stream: DuplexStream,
}

impl Fake {
    /// The next message worth a look. A full update request, as the setup
    /// and the watchdog send, gets an empty update, so the link stays up.
    async fn next(&mut self) -> Client {
        loop {
            let kind = self.stream.read_u8().await.unwrap();
            match kind {
                0 => drop(read_n(&mut self.stream, 19).await),
                2 => {
                    let header = read_n(&mut self.stream, 3).await;
                    let count = u16::from_be_bytes([header[1], header[2]]);
                    let list = read_n(&mut self.stream, usize::from(count) * 4).await;
                    let codes = list.chunks(4).map(|code| i32::from_be_bytes(code.try_into().unwrap()));
                    return Client::Encodings(codes.collect());
                }
                3 => {
                    let request = read_n(&mut self.stream, 9).await;
                    if request[0] == 0 {
                        self.stream.write_all(&[0, 0, 0, 0]).await.unwrap();
                    }
                }
                4 => drop(read_n(&mut self.stream, 7).await),
                5 => drop(read_n(&mut self.stream, 5).await),
                6 => {
                    let header = read_n(&mut self.stream, 7).await;
                    let length = u32::from_be_bytes(header[3..7].try_into().unwrap());
                    read_n(&mut self.stream, length as usize).await;
                }
                7 => {
                    let header = read_n(&mut self.stream, 11).await;
                    let kind = header[0];
                    let param = u16::from_le_bytes([header[1], header[2]]);
                    let size = u32::from_be_bytes(header[3..7].try_into().unwrap());
                    let length = u32::from_be_bytes(header[7..11].try_into().unwrap());
                    let payload = read_n(&mut self.stream, length as usize).await;
                    // An offer carries the high half of the size after the name.
                    let size_high = if kind == 8 { self.stream.read_u32().await.unwrap() } else { 0 };
                    return Client::Ultra { kind, param, size, payload, size_high };
                }
                0xFC => {
                    let rest = read_n(&mut self.stream, 3).await;
                    let code = u32::from_be_bytes([0xFC, rest[0], rest[1], rest[2]]);
                    let body = self.tight_body(code).await;
                    return Client::Tight { code, body };
                }
                other => panic!("client message {other}"),
            }
        }
    }

    async fn ultra(&mut self) -> (u8, u16, u32, Vec<u8>, u32) {
        match self.next().await {
            Client::Ultra { kind, param, size, payload, size_high } => {
                (kind, param, size, payload, size_high)
            }
            other => panic!("expected a file message, got {other:?}"),
        }
    }

    async fn tight(&mut self) -> (u32, Vec<u8>) {
        match self.next().await {
            Client::Tight { code, body } => (code, body),
            other => panic!("expected a TightVNC request, got {other:?}"),
        }
    }

    async fn string(&mut self, body: &mut Vec<u8>) -> String {
        let length = self.stream.read_u32().await.unwrap();
        body.extend_from_slice(&length.to_be_bytes());
        let text = read_n(&mut self.stream, length as usize).await;
        body.extend_from_slice(&text);
        String::from_utf8(text).unwrap()
    }

    /// Reads a TightVNC request's body; strings come back as text with
    /// their zero, numbers as bytes.
    async fn tight_body(&mut self, code: u32) -> Vec<u8> {
        let mut body = Vec::new();
        match code {
            0xFC00_0102 => {
                body.push(self.stream.read_u8().await.unwrap());
                self.string(&mut body).await;
            }
            0xFC00_0106 => {
                self.string(&mut body).await;
                body.extend(read_n(&mut self.stream, 9).await);
            }
            0xFC00_0108 => {
                let header = read_n(&mut self.stream, 9).await;
                let compressed = u32::from_be_bytes(header[1..5].try_into().unwrap());
                body.extend_from_slice(&header);
                body.extend(read_n(&mut self.stream, compressed as usize).await);
            }
            0xFC00_010A => body.extend(read_n(&mut self.stream, 10).await),
            0xFC00_010C => {
                self.string(&mut body).await;
                body.extend(read_n(&mut self.stream, 8).await);
            }
            0xFC00_010E => body.extend(read_n(&mut self.stream, 5).await),
            0xFC00_0113 => {
                self.string(&mut body).await;
            }
            other => panic!("TightVNC request {other:#x}"),
        }
        body
    }

    async fn send(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).await.unwrap();
    }
}

fn ultra(kind: u8, param: u16, size: u32, payload: &[u8]) -> Vec<u8> {
    let mut message = vec![7, kind];
    message.extend_from_slice(&param.to_le_bytes());
    message.extend_from_slice(&size.to_be_bytes());
    message.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    message.extend_from_slice(payload);
    message
}

/// A `WIN32_FIND_DATAW` cut after the name, as UltraVNC 1.6 sends it.
fn find_data(name: &str, dir: bool, size: u64) -> Vec<u8> {
    let mut data = vec![0u8; 44];
    data[0] = if dir { 0x10 } else { 0x20 };
    data[28..32].copy_from_slice(&((size >> 32) as u32).to_le_bytes());
    data[32..36].copy_from_slice(&(size as u32).to_le_bytes());
    for unit in name.encode_utf16().chain([0]) {
        data.extend_from_slice(&unit.to_le_bytes());
    }
    data
}

/// Answers a folder listing: the folder, its entries, the end.
async fn ultra_listing(fake: &mut Fake, folder: &str, entries: &[(&str, bool, u64)]) {
    fake.send(&ultra(2, 0x8001, 0, folder.as_bytes())).await;
    for (name, dir, size) in entries {
        let param = if *dir { 0x8001 } else { 0x8002 };
        fake.send(&ultra(2, param, 0, &find_data(name, *dir, *size))).await;
    }
    fake.send(&ultra(2, 0, 0, &[])).await;
}

/// RFB 3.8 with None, then the setup; returns the encodings asked for.
async fn plain_handshake(fake: &mut Fake) -> Vec<i32> {
    fake.send(b"RFB 003.008\n").await;
    read_n(&mut fake.stream, 12).await;
    fake.send(&[1, 1]).await;
    assert_eq!(read_n(&mut fake.stream, 1).await, [1]);
    fake.send(&0u32.to_be_bytes()).await;
    read_n(&mut fake.stream, 1).await;
    server_init(&mut fake.stream).await;
    match fake.next().await {
        Client::Encodings(codes) => codes,
        other => panic!("expected the encodings, got {other:?}"),
    }
}

async fn start(server: impl FnOnce(Fake) -> tokio::task::JoinHandle<()>, config: Config) -> Started {
    let (client_io, server_io) = duplex(1 << 20);
    let task = server(Fake { stream: server_io });
    let (events_tx, events) = mpsc::unbounded_channel();
    let session = connect(client_io, config, move |event| {
        if let Event::Files(event) = event {
            let _ = events_tx.send(event);
        }
    })
    .await
    .unwrap();
    Started { session, events, task }
}

struct Started {
    session: Session,
    events: mpsc::UnboundedReceiver<FileEvent>,
    task: tokio::task::JoinHandle<()>,
}

impl Started {
    async fn next(&mut self) -> FileEvent {
        tokio::time::timeout(Duration::from_secs(5), self.events.recv()).await.unwrap().unwrap()
    }

    /// The next event other than progress.
    async fn settled(&mut self) -> FileEvent {
        loop {
            match self.next().await {
                FileEvent::Progress { .. } => {}
                event => return event,
            }
        }
    }
}

fn temp_dir(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("trinect-files-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn pattern(length: usize) -> Vec<u8> {
    (0..length).map(|at| (at * 7 % 251) as u8).collect()
}

fn path(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_owned()).collect()
}

#[tokio::test]
async fn ultravnc_uploads_without_replacing_and_downloads() {
    let dir = temp_dir("ultra");
    let local = dir.join("nota.txt");
    let content = pattern(100_000);
    std::fs::File::create(&local).unwrap().write_all(&content).unwrap();
    let remote_content = pattern(70_000);
    let expected = remote_content.clone();

    let mut started = start(
        move |mut fake| {
            tokio::spawn(async move {
                let encodings = plain_handshake(&mut fake).await;
                assert!(encodings.contains(&ULTRA_FT_VERSION), "the client asks for the version");
                // Version 4 and a block of 32 KiB, as UltraVNC 1.6 answers.
                fake.send(&ultra(17, 4, 32_768, &[])).await;
                let (kind, param, ..) = fake.ultra().await;
                assert_eq!((kind, param), (7, 3), "permission asked with the version");
                fake.send(&ultra(14, 0, 1, &[])).await;
                let (kind, param, _, payload, _) = fake.ultra().await;
                assert_eq!((kind, param, payload.as_slice()), (1, 0x8001, &b"Desktop"[..]));
                ultra_listing(&mut fake, "C:\\Users\\Ana\\Desktop\\", &[("antigo", true, 0)]).await;

                // The upload lists its folder first and finds the name taken.
                let (kind, _, _, payload, _) = fake.ultra().await;
                assert_eq!((kind, payload.as_slice()), (1, &b"C:\\Users\\Ana\\Desktop\\"[..]));
                ultra_listing(&mut fake, "C:\\Users\\Ana\\Desktop\\", &[("NOTA.TXT", false, 3)]).await;
                let (kind, _, size, payload, size_high) = fake.ultra().await;
                assert_eq!(kind, 8);
                let offered = String::from_utf8(payload).unwrap();
                let (name, time) = offered.rsplit_once(',').unwrap();
                assert_eq!(name, "C:\\Users\\Ana\\Desktop\\nota (2).txt");
                assert_eq!(time.len(), 16, "{time}");
                assert_eq!((size, size_high), (100_000, 0));
                fake.send(&ultra(9, 0, 0, name.as_bytes())).await;
                let mut received = Vec::new();
                loop {
                    let (kind, _, size, payload, _) = fake.ultra().await;
                    match kind {
                        5 => {
                            assert_eq!(size, 0, "raw blocks");
                            assert!(payload.len() <= 32_768);
                            received.extend(payload);
                        }
                        6 => break,
                        other => panic!("upload message {other}"),
                    }
                }
                assert_eq!(received, content);

                // The download: header, the client's go, raw and zlib blocks.
                let (kind, _, _, payload, _) = fake.ultra().await;
                assert_eq!((kind, payload.as_slice()), (3, &b"C:\\Users\\Ana\\Desktop\\grande.bin"[..]));
                let mut header = ultra(4, 0, 70_000, b"C:\\Users\\Ana\\Desktop\\grande.bin,12/10/2026 14:07");
                header.extend_from_slice(&0u32.to_be_bytes());
                fake.send(&header).await;
                let (kind, _, size, ..) = fake.ultra().await;
                assert_eq!((kind, size), (4, 0), "the client takes the file");
                fake.send(&ultra(5, 0, 0, &remote_content[..32_768])).await;
                let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
                zlib.write_all(&remote_content[32_768..]).unwrap();
                fake.send(&ultra(5, 0, 1, &zlib.finish().unwrap())).await;
                fake.send(&ultra(6, 0, 0, &[])).await;
                // Keeps the link up until the client is done.
                loop {
                    fake.next().await;
                }
            })
        },
        Config::default(),
    )
    .await;

    assert!(matches!(started.next().await, FileEvent::Available { channel: Channel::UltraVnc }));
    started.session.files_home();
    let FileEvent::Ready { channel, home } = started.next().await else { panic!("not ready") };
    assert_eq!(channel, Channel::UltraVnc);
    assert_eq!(home, path(&["C:", "Users", "Ana", "Desktop"]));

    let upload = started.session.upload_file(local.clone(), home.clone());
    let FileEvent::Started { id, name, total } = started.next().await else { panic!("no start") };
    assert_eq!((id, name.as_str(), total), (upload, "nota (2).txt", 100_000));
    assert!(matches!(started.settled().await, FileEvent::Finished { id } if id == upload));

    let target = dir.join("grande.bin");
    let mut remote = home.clone();
    remote.push("grande.bin".into());
    let download = started.session.download_file(remote, target.clone());
    let FileEvent::Started { id, total, .. } = started.next().await else { panic!("no start") };
    assert_eq!((id, total), (download, 70_000));
    assert!(matches!(started.settled().await, FileEvent::Finished { id } if id == download));
    assert_eq!(std::fs::read(&target).unwrap(), expected);
    assert!(!dir.join("grande.bin.part").exists());
    started.task.abort();
}

/// The permission is asked with the first file action, not at connect
/// time: an UltraVNC service drops the viewer that asks while the station
/// is locked.
#[tokio::test]
async fn ultravnc_with_transfers_off_is_refused() {
    let (quiet_tx, quiet_rx) = tokio::sync::oneshot::channel::<()>();
    let mut started = start(
        |mut fake| {
            tokio::spawn(async move {
                plain_handshake(&mut fake).await;
                fake.send(&ultra(17, 4, 32_768, &[])).await;
                let early = tokio::time::timeout(Duration::from_millis(300), fake.next()).await;
                assert!(early.is_err(), "nothing asked before a file action: {early:?}");
                quiet_tx.send(()).unwrap();
                let (kind, param, ..) = fake.ultra().await;
                assert_eq!((kind, param), (7, 3), "permission asked with the version");
                fake.send(&ultra(14, 0, u32::MAX, &[])).await;
                loop {
                    fake.next().await;
                }
            })
        },
        Config::default(),
    )
    .await;
    assert!(matches!(started.next().await, FileEvent::Available { channel: Channel::UltraVnc }));
    quiet_rx.await.unwrap();
    let id = started.session.upload_file(PathBuf::from("nada.txt"), path(&["C:"]));
    assert!(matches!(started.next().await, FileEvent::Refused { channel: Channel::UltraVnc }));
    assert!(
        matches!(started.next().await, FileEvent::Failed { id: failed, error: FileError::Refused } if failed == id)
    );
    started.task.abort();
}

/// TigerVNC and the like: no file message ever comes, and the client says
/// so instead of waiting.
#[tokio::test]
async fn server_without_the_extension_answers_unsupported() {
    let mut started = start(
        |mut fake| {
            tokio::spawn(async move {
                plain_handshake(&mut fake).await;
                loop {
                    fake.next().await;
                }
            })
        },
        Config::default(),
    )
    .await;
    let id = started.session.upload_file(PathBuf::from("nada.txt"), Vec::new());
    assert!(
        matches!(started.next().await, FileEvent::Failed { id: failed, error: FileError::Unsupported } if failed == id)
    );
    started.session.list_files(Vec::new());
    assert!(matches!(started.next().await, FileEvent::ListingFailed { error: FileError::Unsupported, .. }));
    started.task.abort();
}

#[tokio::test]
async fn ultravnc_download_cancelled_leaves_no_file() {
    let dir = temp_dir("ultra-cancel");
    let (gate_tx, gate_rx) = tokio::sync::oneshot::channel::<()>();
    let mut started = start(
        move |mut fake| {
            tokio::spawn(async move {
                plain_handshake(&mut fake).await;
                fake.send(&ultra(17, 4, 32_768, &[])).await;
                fake.ultra().await;
                fake.send(&ultra(14, 0, 1, &[])).await;
                fake.ultra().await;
                ultra_listing(&mut fake, "C:\\Users\\Ana\\Desktop\\", &[]).await;
                let (kind, ..) = fake.ultra().await;
                assert_eq!(kind, 3);
                let mut header = ultra(4, 0, 1_000_000, b"C:\\x.bin,12/10/2026 14:07");
                header.extend_from_slice(&0u32.to_be_bytes());
                fake.send(&header).await;
                fake.ultra().await;
                fake.send(&ultra(5, 0, 0, &[1; 32_768])).await;
                gate_rx.await.unwrap();
                let (kind, ..) = fake.ultra().await;
                assert_eq!(kind, 7, "the cancel aborts");
                fake.send(&ultra(5, 0, 0, &[2; 32_768])).await;
                fake.send(&ultra(7, 0, 0, &[])).await;
                loop {
                    fake.next().await;
                }
            })
        },
        Config::default(),
    )
    .await;
    assert!(matches!(started.next().await, FileEvent::Available { .. }));
    let target = dir.join("x.bin");
    let id = started.session.download_file(path(&["C:", "x.bin"]), target.clone());
    assert!(matches!(started.next().await, FileEvent::Ready { .. }));
    assert!(matches!(started.next().await, FileEvent::Started { .. }));
    assert!(matches!(started.next().await, FileEvent::Progress { done: 32_768, .. }));
    started.session.cancel_transfer(id);
    gate_tx.send(()).unwrap();
    assert!(matches!(started.settled().await, FileEvent::Cancelled { id: cancelled } if cancelled == id));
    // The server's last messages are read and dropped before the next one.
    started.session.list_files(Vec::new());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!target.exists());
    assert!(!dir.join("x.bin.part").exists());
    started.task.abort();
}

/// An abort from the server mid-download leaves nothing under the name.
#[tokio::test]
async fn ultravnc_download_aborted_by_the_server_leaves_no_file() {
    let dir = temp_dir("ultra-abort");
    let mut started = start(
        |mut fake| {
            tokio::spawn(async move {
                plain_handshake(&mut fake).await;
                fake.send(&ultra(17, 4, 32_768, &[])).await;
                fake.ultra().await;
                fake.send(&ultra(14, 0, 1, &[])).await;
                fake.ultra().await;
                ultra_listing(&mut fake, "C:\\Users\\Ana\\Desktop\\", &[]).await;
                fake.ultra().await;
                let mut header = ultra(4, 0, 100_000, b"C:\\x.bin,12/10/2026 14:07");
                header.extend_from_slice(&0u32.to_be_bytes());
                fake.send(&header).await;
                fake.ultra().await;
                fake.send(&ultra(5, 0, 0, &[1; 32_768])).await;
                fake.send(&ultra(7, 0, 0, &[])).await;
                loop {
                    fake.next().await;
                }
            })
        },
        Config::default(),
    )
    .await;
    assert!(matches!(started.next().await, FileEvent::Available { .. }));
    let target = dir.join("x.bin");
    let id = started.session.download_file(path(&["C:", "x.bin"]), target.clone());
    assert!(matches!(started.next().await, FileEvent::Ready { .. }));
    assert!(matches!(started.next().await, FileEvent::Started { .. }));
    let ended = started.settled().await;
    assert!(
        matches!(ended, FileEvent::Failed { id: failed, error: FileError::Rejected } if failed == id),
        "{ended:?}"
    );
    assert!(!target.exists());
    assert!(!dir.join("x.bin.part").exists());
    started.task.abort();
}

/// Version 4, the access, and the home listing, as UltraVNC 1.6 answers
/// the first file action.
async fn ultra_ready(fake: &mut Fake) {
    plain_handshake(fake).await;
    fake.send(&ultra(17, 4, 32_768, &[])).await;
    fake.ultra().await;
    fake.send(&ultra(14, 0, 1, &[])).await;
    fake.ultra().await;
    ultra_listing(fake, "C:\\Users\\Ana\\Desktop\\", &[]).await;
}

/// The header that refuses a download: size -1 in both halves.
fn ultra_refused_header() -> Vec<u8> {
    let mut header = ultra(4, 0, u32::MAX, &[]);
    header.extend_from_slice(&u32::MAX.to_be_bytes());
    header
}

/// UltraVNC answers nothing to a request it refuses for a long name or a
/// user not allowed; the transfer fails in time and the next one runs.
#[tokio::test(start_paused = true)]
async fn ultravnc_request_without_answer_fails_and_frees_the_queue() {
    let dir = temp_dir("ultra-silent");
    let mut started = start(
        |mut fake| {
            tokio::spawn(async move {
                ultra_ready(&mut fake).await;
                let (kind, _, _, payload, _) = fake.ultra().await;
                assert_eq!((kind, payload.as_slice()), (3, &b"C:\\a.bin"[..]));
                // Silence until the client gives up and asks for the next.
                let (kind, _, _, payload, _) = fake.ultra().await;
                assert_eq!((kind, payload.as_slice()), (3, &b"C:\\b.bin"[..]));
                fake.send(&ultra_refused_header()).await;
                loop {
                    fake.next().await;
                }
            })
        },
        Config::default(),
    )
    .await;
    assert!(matches!(started.next().await, FileEvent::Available { .. }));
    let first = started.session.download_file(path(&["C:", "a.bin"]), dir.join("a.bin"));
    let second = started.session.download_file(path(&["C:", "b.bin"]), dir.join("b.bin"));
    assert!(matches!(started.next().await, FileEvent::Ready { .. }));
    let asked = tokio::time::Instant::now();
    let ended = tokio::time::timeout(Duration::from_secs(60), started.events.recv()).await.unwrap().unwrap();
    assert!(
        matches!(ended, FileEvent::Failed { id, error: FileError::NoAnswer } if id == first),
        "{ended:?}"
    );
    assert!(asked.elapsed() >= Duration::from_secs(30));
    let ended = started.next().await;
    assert!(
        matches!(ended, FileEvent::Failed { id, error: FileError::Rejected } if id == second),
        "{ended:?}"
    );
    started.task.abort();
}

/// A cancel before the server answers ends the transfer at once; the
/// answer that comes later is refused and not taken for the next request.
#[tokio::test]
async fn ultravnc_cancel_before_the_answer_frees_the_queue() {
    let dir = temp_dir("ultra-cancel-early");
    let (requested_tx, requested_rx) = tokio::sync::oneshot::channel::<()>();
    let (gate_tx, gate_rx) = tokio::sync::oneshot::channel::<()>();
    let mut started = start(
        |mut fake| {
            tokio::spawn(async move {
                ultra_ready(&mut fake).await;
                let (kind, ..) = fake.ultra().await;
                assert_eq!(kind, 3);
                requested_tx.send(()).unwrap();
                gate_rx.await.unwrap();
                let mut header = ultra(4, 0, 10, b"C:\\a.bin,12/10/2026 14:07");
                header.extend_from_slice(&0u32.to_be_bytes());
                fake.send(&header).await;
                let (kind, _, size, ..) = fake.ultra().await;
                assert_eq!((kind, size), (4, u32::MAX), "the late header is refused");
                let (kind, _, _, payload, _) = fake.ultra().await;
                assert_eq!((kind, payload.as_slice()), (3, &b"C:\\b.bin"[..]));
                fake.send(&ultra_refused_header()).await;
                loop {
                    fake.next().await;
                }
            })
        },
        Config::default(),
    )
    .await;
    assert!(matches!(started.next().await, FileEvent::Available { .. }));
    let first = started.session.download_file(path(&["C:", "a.bin"]), dir.join("a.bin"));
    let second = started.session.download_file(path(&["C:", "b.bin"]), dir.join("b.bin"));
    assert!(matches!(started.next().await, FileEvent::Ready { .. }));
    requested_rx.await.unwrap();
    started.session.cancel_transfer(first);
    assert!(matches!(started.next().await, FileEvent::Cancelled { id } if id == first));
    gate_tx.send(()).unwrap();
    let ended = started.next().await;
    assert!(
        matches!(ended, FileEvent::Failed { id, error: FileError::Rejected } if id == second),
        "{ended:?}"
    );
    assert!(!dir.join("a.bin").exists());
    assert!(!dir.join("a.bin.part").exists());
    started.task.abort();
}

/// A file made under the download's name after the app chose it is kept;
/// the download takes the next number.
#[tokio::test]
async fn ultravnc_download_keeps_a_file_made_meanwhile() {
    let dir = temp_dir("ultra-keep");
    let mut started = start(
        |mut fake| {
            tokio::spawn(async move {
                ultra_ready(&mut fake).await;
                fake.ultra().await;
                let mut header = ultra(4, 0, 3, b"C:\\x.bin,12/10/2026 14:07");
                header.extend_from_slice(&0u32.to_be_bytes());
                fake.send(&header).await;
                fake.ultra().await;
                fake.send(&ultra(5, 0, 0, b"new")).await;
                fake.send(&ultra(6, 0, 0, &[])).await;
                loop {
                    fake.next().await;
                }
            })
        },
        Config::default(),
    )
    .await;
    assert!(matches!(started.next().await, FileEvent::Available { .. }));
    let target = dir.join("x.bin");
    std::fs::write(&target, b"old").unwrap();
    let id = started.session.download_file(path(&["C:", "x.bin"]), target.clone());
    assert!(matches!(started.next().await, FileEvent::Ready { .. }));
    let FileEvent::Started { name, .. } = started.next().await else { panic!("no start") };
    assert_eq!(name, "x (2).bin");
    assert!(matches!(started.settled().await, FileEvent::Finished { id: done } if done == id));
    assert_eq!(std::fs::read(&target).unwrap(), b"old");
    assert_eq!(std::fs::read(dir.join("x (2).bin")).unwrap(), b"new");
    started.task.abort();
}

/// A name longer than any folder holds fails the listing; the rest of it
/// is read, so the next listing is the server's next answer.
#[tokio::test]
async fn ultravnc_listing_with_a_huge_name_fails() {
    let mut started = start(
        |mut fake| {
            tokio::spawn(async move {
                ultra_ready(&mut fake).await;
                let (kind, _, _, payload, _) = fake.ultra().await;
                assert_eq!((kind, payload.as_slice()), (1, &b"C:\\grande\\"[..]));
                fake.send(&ultra(2, 0x8001, 0, b"C:\\grande\\")).await;
                fake.send(&ultra(2, 0x8002, 0, &find_data(&"a".repeat(40_000), false, 1))).await;
                fake.send(&ultra(2, 0x8002, 0, &find_data("depois.txt", false, 1))).await;
                fake.send(&ultra(2, 0, 0, &[])).await;
                let (kind, _, _, payload, _) = fake.ultra().await;
                assert_eq!((kind, payload.as_slice()), (1, &b"C:\\pequena\\"[..]));
                ultra_listing(&mut fake, "C:\\pequena\\", &[("nota.txt", false, 3)]).await;
                loop {
                    fake.next().await;
                }
            })
        },
        Config::default(),
    )
    .await;
    assert!(matches!(started.next().await, FileEvent::Available { .. }));
    started.session.list_files(path(&["C:", "grande"]));
    assert!(matches!(started.next().await, FileEvent::Ready { .. }));
    let failed = started.next().await;
    assert!(matches!(failed, FileEvent::ListingFailed { error: FileError::TooLarge, .. }), "{failed:?}");
    started.session.list_files(path(&["C:", "pequena"]));
    let FileEvent::Listing { path: listed, entries } = started.next().await else { panic!("no listing") };
    assert_eq!(listed, path(&["C:", "pequena"]));
    assert_eq!(entries.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), ["nota.txt"]);
    started.task.abort();
}

/// An abort in answer to an offer fails the upload and lets the next
/// transfer run.
#[tokio::test]
async fn ultravnc_abort_answering_an_offer_fails_the_upload() {
    let dir = temp_dir("ultra-offer-abort");
    let local = dir.join("nota.txt");
    std::fs::write(&local, pattern(1000)).unwrap();
    let mut started = start(
        |mut fake| {
            tokio::spawn(async move {
                ultra_ready(&mut fake).await;
                fake.ultra().await;
                ultra_listing(&mut fake, "C:\\Users\\Ana\\Desktop\\", &[]).await;
                let (kind, ..) = fake.ultra().await;
                assert_eq!(kind, 8);
                fake.send(&ultra(7, 0, 0, &[])).await;
                let (kind, ..) = fake.ultra().await;
                assert_eq!(kind, 3, "the next transfer runs");
                fake.send(&ultra_refused_header()).await;
                loop {
                    fake.next().await;
                }
            })
        },
        Config::default(),
    )
    .await;
    assert!(matches!(started.next().await, FileEvent::Available { .. }));
    let upload = started.session.upload_file(local, Vec::new());
    let download = started.session.download_file(path(&["C:", "b.bin"]), dir.join("b.bin"));
    assert!(matches!(started.next().await, FileEvent::Ready { .. }));
    assert!(matches!(started.next().await, FileEvent::Started { id, .. } if id == upload));
    let ended = started.next().await;
    assert!(
        matches!(ended, FileEvent::Failed { id, error: FileError::Rejected } if id == upload),
        "{ended:?}"
    );
    let ended = started.next().await;
    assert!(
        matches!(ended, FileEvent::Failed { id, error: FileError::Rejected } if id == download),
        "{ended:?}"
    );
    started.task.abort();
}

fn tight_string(text: &str) -> Vec<u8> {
    let mut bytes = (text.len() as u32 + 1).to_be_bytes().to_vec();
    bytes.extend_from_slice(text.as_bytes());
    bytes.push(0);
    bytes
}

fn tight_list(entries: &[(&str, bool, u64)]) -> Vec<u8> {
    let mut data = (entries.len() as u32).to_be_bytes().to_vec();
    for (name, dir, size) in entries {
        data.extend_from_slice(&size.to_be_bytes());
        data.extend_from_slice(&0u64.to_be_bytes());
        data.extend_from_slice(&u16::from(*dir).to_be_bytes());
        data.extend(tight_string(name));
    }
    let mut reply = 0xFC00_0103u32.to_be_bytes().to_vec();
    reply.push(0);
    reply.extend_from_slice(&(data.len() as u32).to_be_bytes());
    reply.extend_from_slice(&(data.len() as u32).to_be_bytes());
    reply.extend(data);
    reply
}

fn capability(code: u32, name: &[u8; 8]) -> Vec<u8> {
    let mut entry = code.to_be_bytes().to_vec();
    entry.extend_from_slice(b"TGHT");
    entry.extend_from_slice(name);
    entry
}

/// TightVNC 2 as it answers with a password: VNC and Tight offered, no
/// tunnels, the VNC password inside, then its file messages listed.
async fn tight_handshake(fake: &mut Fake) {
    fake.send(b"RFB 003.008\n").await;
    read_n(&mut fake.stream, 12).await;
    fake.send(&[2, 2, 16]).await;
    assert_eq!(read_n(&mut fake.stream, 1).await, [16], "Tight is chosen");
    fake.send(&0u32.to_be_bytes()).await;
    fake.send(&1u32.to_be_bytes()).await;
    let mut vnc = 2u32.to_be_bytes().to_vec();
    vnc.extend_from_slice(b"STDVVNCAUTH_");
    fake.send(&vnc).await;
    assert_eq!(fake.stream.read_u32().await.unwrap(), 2);
    fake.send(&[7; 16]).await;
    read_n(&mut fake.stream, 16).await;
    fake.send(&0u32.to_be_bytes()).await;
    read_n(&mut fake.stream, 1).await;
    server_init(&mut fake.stream).await;
    let client = [
        (0xFC00_0102, b"FTCFLRST"),
        (0xFC00_0106, b"FTCFURST"),
        (0xFC00_010C, b"FTCFDRST"),
        (0xFC00_0113, b"FTCFRRST"),
    ];
    let mut caps = vec![0, 1, 0, client.len() as u8, 0, 0, 0, 0];
    caps.extend(capability(0xFC00_0103, b"FTSFLRLY"));
    for (code, name) in client {
        caps.extend(capability(code, name));
    }
    fake.send(&caps).await;
    assert!(matches!(fake.next().await, Client::Encodings(_)));
}

#[tokio::test]
async fn tightvnc_uploads_and_downloads_through_its_requests() {
    let dir = temp_dir("tight");
    let local = dir.join("planilha.xlsx");
    let content = pattern(300_000);
    std::fs::File::create(&local).unwrap().write_all(&content).unwrap();
    let remote_content = pattern(200_000);
    let expected = remote_content.clone();

    let mut started = start(
        move |mut fake| {
            tokio::spawn(async move {
                tight_handshake(&mut fake).await;
                let (code, body) = fake.tight().await;
                assert_eq!(code, 0xFC00_0102);
                assert_eq!(&body[5..], b"/C:/Users/Public/Desktop\0", "the public desktop first");
                fake.send(&tight_list(&[("atalho.lnk", false, 10)])).await;

                let (code, _) = fake.tight().await;
                assert_eq!(code, 0xFC00_0102);
                fake.send(&tight_list(&[])).await;
                let (code, body) = fake.tight().await;
                assert_eq!(code, 0xFC00_0106);
                assert_eq!(&body[4..body.len() - 9], b"/C:/Users/Public/Desktop/planilha.xlsx\0");
                fake.send(&0xFC00_0107u32.to_be_bytes()).await;
                let mut received = Vec::new();
                loop {
                    let (code, body) = fake.tight().await;
                    match code {
                        0xFC00_0108 => {
                            assert_eq!(body[0], 0, "not compressed");
                            received.extend_from_slice(&body[9..]);
                            fake.send(&0xFC00_0109u32.to_be_bytes()).await;
                        }
                        0xFC00_010A => {
                            fake.send(&0xFC00_010Bu32.to_be_bytes()).await;
                            break;
                        }
                        other => panic!("upload request {other:#x}"),
                    }
                }
                assert_eq!(received, content);

                let (code, body) = fake.tight().await;
                assert_eq!(code, 0xFC00_010C);
                assert_eq!(&body[4..body.len() - 8], b"/C:/dados/base.db\0");
                fake.send(&0xFC00_010Du32.to_be_bytes()).await;
                let mut sent = 0;
                loop {
                    let (code, body) = fake.tight().await;
                    assert_eq!(code, 0xFC00_010E);
                    let asked = u32::from_be_bytes(body[1..5].try_into().unwrap()) as usize;
                    if sent == remote_content.len() {
                        let mut end = 0xFC00_0110u32.to_be_bytes().to_vec();
                        end.extend_from_slice(&[0; 9]);
                        fake.send(&end).await;
                        break;
                    }
                    let block = &remote_content[sent..(sent + asked).min(remote_content.len())];
                    sent += block.len();
                    let mut reply = 0xFC00_010Fu32.to_be_bytes().to_vec();
                    reply.push(0);
                    reply.extend_from_slice(&(block.len() as u32).to_be_bytes());
                    reply.extend_from_slice(&(block.len() as u32).to_be_bytes());
                    reply.extend_from_slice(block);
                    fake.send(&reply).await;
                }
                loop {
                    fake.next().await;
                }
            })
        },
        Config { password: Some("segredo".into()), ..Config::default() },
    )
    .await;
    assert!(started.session.security.starts_with("Tight"), "{}", started.session.security);
    let FileEvent::Ready { channel, home } = started.next().await else { panic!("not ready") };
    assert_eq!((channel, home.clone()), (Channel::TightVnc, path(&["C:", "Users", "Public", "Desktop"])));

    let upload = started.session.upload_file(local, home);
    assert!(matches!(started.next().await, FileEvent::Started { total: 300_000, .. }));
    assert!(matches!(started.settled().await, FileEvent::Finished { id } if id == upload));

    let target = dir.join("base.db");
    let download = started.session.download_file(path(&["C:", "dados", "base.db"]), target.clone());
    assert!(matches!(started.next().await, FileEvent::Started { .. }));
    assert!(matches!(started.settled().await, FileEvent::Finished { id } if id == download));
    assert_eq!(std::fs::read(&target).unwrap(), expected);
    started.task.abort();
}

#[tokio::test]
async fn tightvnc_failure_text_reaches_the_app() {
    let mut started = start(
        |mut fake| {
            tokio::spawn(async move {
                tight_handshake(&mut fake).await;
                fake.tight().await;
                fake.send(&tight_list(&[])).await;
                fake.tight().await;
                let mut failed = 0xFC00_0119u32.to_be_bytes().to_vec();
                failed.extend(tight_string("Access is denied"));
                fake.send(&failed).await;
                loop {
                    fake.next().await;
                }
            })
        },
        Config { password: Some("segredo".into()), ..Config::default() },
    )
    .await;
    assert!(matches!(started.next().await, FileEvent::Ready { .. }));
    started.session.list_files(path(&["C:", "Windows", "System32", "config"]));
    let FileEvent::ListingFailed { error: FileError::Server(text), .. } = started.next().await else {
        panic!("no failure")
    };
    assert_eq!(text, "Access is denied");
    started.task.abort();
}
