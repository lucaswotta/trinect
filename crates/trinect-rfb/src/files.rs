//! Files over the VNC connection, through the two extensions with a
//! published source: UltraVNC's File Transfer (client and server message
//! 7) and TightVNC 2's (the 0xFC000100 messages, offered as capabilities
//! after the Tight security type). RealVNC's has no specification and is
//! left out.
//!
//! Paths travel between the app and this module as components, the drive
//! first on Windows (`["C:", "Users", "Ana", "Desktop"]`); an empty path is
//! the list of drives. Each protocol spells them its own way.
//!
//! One transfer runs at a time; the others wait in order. Listings go
//! between the packets of a transfer.

use std::collections::{HashSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::client::{Error, Event};

pub type TransferId = u64;

/// The extension a server moves files with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    UltraVnc,
    TightVnc,
}

impl Channel {
    pub fn name(self) -> &'static str {
        match self {
            Channel::UltraVnc => "UltraVNC",
            Channel::TightVnc => "TightVNC",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEntry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
}

/// Why a listing or a transfer did not happen.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    /// The server has no file extension the client speaks.
    #[error("the server does not take files over VNC")]
    Unsupported,
    /// The server has the extension and turned it off, or the session
    /// logged in with a view-only password.
    #[error("the server turned file transfer off")]
    Refused,
    /// The server refused this file or folder without saying why.
    #[error("the server refused the file")]
    Rejected,
    #[error("the folder cannot be read on the server")]
    Inaccessible,
    /// The server's own words, from TightVNC.
    #[error("server: {0}")]
    Server(String),
    #[error("local file: {0}")]
    Local(#[from] std::io::Error),
    /// The VNC connection dropped during the transfer.
    #[error("the connection dropped")]
    Lost,
    /// UltraVNC said nothing about an offer or a request in time.
    #[error("the server did not answer")]
    NoAnswer,
    /// The listing passed the entries or the name length a folder can
    /// have.
    #[error("the folder listing is too large")]
    TooLarge,
}

#[derive(Debug)]
pub enum FileEvent {
    /// The server has UltraVNC's extension. Whether the session may use it,
    /// and the home folder, come in `Ready` or `Refused` after the first
    /// file action: asking at connect time makes an UltraVNC service drop
    /// the connection while the station is locked or nobody is logged in.
    Available {
        channel: Channel,
    },
    /// The server takes files through `channel`. `home` is where a file
    /// dropped on the screen goes until another folder is chosen: the
    /// desktop of the user UltraVNC runs for, or the public desktop for
    /// TightVNC, which runs as a service; empty when neither is readable.
    Ready {
        channel: Channel,
        home: Vec<String>,
    },
    /// The server has the extension and refuses transfers.
    Refused {
        channel: Channel,
    },
    Listing {
        path: Vec<String>,
        entries: Vec<RemoteEntry>,
    },
    ListingFailed {
        path: Vec<String>,
        error: FileError,
    },
    /// The transfer left the queue; `name` is the file's name where it
    /// lands, which for an upload may carry a number so as not to replace
    /// a file of the same name.
    Started {
        id: TransferId,
        name: String,
        total: u64,
    },
    Progress {
        id: TransferId,
        done: u64,
        total: u64,
    },
    Finished {
        id: TransferId,
    },
    Failed {
        id: TransferId,
        error: FileError,
    },
    Cancelled {
        id: TransferId,
    },
}

/// What the `Session` asks of the file task.
#[derive(Debug)]
pub(crate) enum Command {
    /// Asks for `Ready` with the home folder, or `Refused`.
    Home,
    List(Vec<String>),
    Upload {
        id: TransferId,
        local: PathBuf,
        dir: Vec<String>,
    },
    /// `local` is the final path, or "name (2)" and up when a file takes
    /// it before the download starts or ends; the data goes to that path
    /// plus ".part" until the last byte.
    Download {
        id: TransferId,
        remote: Vec<String>,
        local: PathBuf,
    },
    Cancel(TransferId),
}

#[derive(Debug)]
enum Job {
    Upload { id: TransferId, local: PathBuf, dir: Vec<String> },
    Download { id: TransferId, remote: Vec<String>, local: PathBuf },
}

impl Job {
    fn id(&self) -> TransferId {
        match self {
            Job::Upload { id, .. } | Job::Download { id, .. } => *id,
        }
    }
}

/// The file side of a session, kept across reconnects: the commands and
/// the transfers that wait.
pub(crate) struct Files {
    commands: mpsc::UnboundedReceiver<Command>,
    queue: VecDeque<Job>,
    /// The transfer the connection runs now, and the partial file of a
    /// download, deleted when the connection drops.
    running: Option<(TransferId, Option<PathBuf>)>,
    /// Transfers whose last event went out while they still hold the
    /// connection (a cancel waiting for the server), so a drop then does
    /// not end them twice.
    told: Arc<Mutex<HashSet<TransferId>>>,
}

impl Files {
    pub(crate) fn new(commands: mpsc::UnboundedReceiver<Command>) -> Self {
        Self { commands, queue: VecDeque::new(), running: None, told: Arc::default() }
    }

    /// The connection ended: what ran and what waited fails. A transfer
    /// does not resume, since neither extension says what the server
    /// kept.
    pub(crate) fn connection_lost(&mut self, on_event: &(dyn Fn(Event) + Send + Sync)) {
        if let Some((id, part)) = self.running.take() {
            if let Some(part) = part {
                let _ = std::fs::remove_file(part);
            }
            if !self.told.lock().unwrap_or_else(PoisonError::into_inner).remove(&id) {
                on_event(Event::Files(FileEvent::Failed { id, error: FileError::Lost }));
            }
        }
        for job in self.queue.drain(..) {
            on_event(Event::Files(FileEvent::Failed { id: job.id(), error: FileError::Lost }));
        }
        // Commands sent while the link was down get the same answer.
        while let Ok(command) = self.commands.try_recv() {
            match command {
                Command::Upload { id, .. } | Command::Download { id, .. } => {
                    on_event(Event::Files(FileEvent::Failed { id, error: FileError::Lost }));
                }
                Command::List(path) => {
                    on_event(Event::Files(FileEvent::ListingFailed { path, error: FileError::Lost }));
                }
                Command::Cancel(_) | Command::Home => {}
            }
        }
    }
}

/// A file message the read loop took off the wire.
#[derive(Debug)]
pub(crate) enum Incoming {
    Ultra(UltraMessage),
    Tight(TightReply),
}

// ---------------------------------------------------------------------------
// UltraVNC: message 7, a 12-byte header and `length` bytes. The 16-bit
// parameter goes in the machine order of x86, little endian, where the
// other fields are big endian (UltraVNC never swapped it).

pub(crate) const ULTRA_MESSAGE: u8 = 7;
/// Asks an UltraVNC server for its file transfer version, which it sends
/// as soon as it reads the encodings.
pub(crate) const ULTRA_FT_VERSION_ENCODING: i32 = 0xFFFF_8002_u32 as i32;

const U_DIR_CONTENT_REQUEST: u8 = 1;
const U_DIR_PACKET: u8 = 2;
const U_FILE_TRANSFER_REQUEST: u8 = 3;
const U_FILE_HEADER: u8 = 4;
const U_FILE_PACKET: u8 = 5;
const U_END_OF_FILE: u8 = 6;
const U_ABORT: u8 = 7;
const U_FILE_TRANSFER_OFFER: u8 = 8;
const U_FILE_ACCEPT_HEADER: u8 = 9;
const U_FILE_TRANSFER_ACCESS: u8 = 14;
const U_PROTOCOL_VERSION: u8 = 17;

const U_R_DIR_CONTENT: u16 = 1;
const U_R_DRIVES_LIST: u16 = 2;
/// The client reads UTF-16 entries and sends UTF-8 paths (version 4).
const U_UNICODE: u16 = 0x8000;
const U_A_DIRECTORY: u16 = 1;
const U_A_FILE: u16 = 2;
const U_A_DRIVES_LIST: u16 = 3;
const U_A_DIR_INACCESSIBLE: u16 = 18;
/// The file transfer version that asks for permission with this message.
const U_PERMISSION_VERSION: u16 = 3;
const U_ERROR: u32 = 0xFFFF_FFFF;

/// Largest payload of one UltraVNC file message. The checksums of an
/// existing file take 4 bytes per 32 KiB block, 12 MiB for 100 GB.
const MAX_ULTRA_PAYLOAD: u32 = 1 << 26;
/// A block the server compressed, once inflated; the server's own block is
/// 32 KiB and the viewer accepts up to 1 MiB.
const MAX_ULTRA_BLOCK: usize = 1 << 20;
/// How long the server has to answer an offer or a request. UltraVNC
/// answers nothing when it refuses one for a name too long, transfers
/// turned off or a user not allowed.
const ULTRA_ANSWER_WITHIN: Duration = Duration::from_secs(30);
/// Entries kept from one listing, and the bytes of an entry's name;
/// NTFS names stop at 255 characters.
const MAX_LISTING_ENTRIES: usize = 100_000;
const MAX_ENTRY_NAME: usize = 32 * 1024;
/// Where the name starts in a `WIN32_FIND_DATA` entry.
const FIND_DATA_NAME_AT: usize = 44;

#[derive(Debug)]
pub(crate) struct UltraMessage {
    kind: u8,
    param: u16,
    size: u32,
    payload: Vec<u8>,
    /// The high half of the size, sent after the name of a file header.
    size_high: u32,
}

/// Reads an UltraVNC file message after its type byte.
pub(crate) async fn read_ultra<R: AsyncRead + Unpin>(reader: &mut R) -> Result<UltraMessage, Error> {
    let kind = reader.read_u8().await?;
    let param = reader.read_u16_le().await?;
    let size = reader.read_u32().await?;
    let length = reader.read_u32().await?;
    if length > MAX_ULTRA_PAYLOAD {
        return Err(Error::Protocol(format!("file message of {length} bytes")));
    }
    let mut payload = vec![0u8; length as usize];
    reader.read_exact(&mut payload).await?;
    let size_high = if kind == U_FILE_HEADER { reader.read_u32().await? } else { 0 };
    Ok(UltraMessage { kind, param, size, payload, size_high })
}

fn ultra_message(kind: u8, param: u16, size: u32, payload: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(12 + payload.len());
    message.extend_from_slice(&[ULTRA_MESSAGE, kind]);
    message.extend_from_slice(&param.to_le_bytes());
    message.extend_from_slice(&size.to_be_bytes());
    message.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    message.extend_from_slice(payload);
    message
}

/// A Windows path as UltraVNC takes it: a folder ends with a backslash,
/// which the server completes with `*` to list it.
fn ultra_path(path: &[String], folder: bool) -> String {
    let mut text = path.join("\\");
    if folder && !path.is_empty() {
        text.push('\\');
    }
    text
}

/// The parts of a Windows path; a share keeps its `\\server` as the
/// first part, which `ultra_path` joins back.
fn split_windows(path: &str) -> Vec<String> {
    let mut parts: Vec<String> =
        path.split(['\\', '/']).filter(|part| !part.is_empty()).map(str::to_owned).collect();
    if path.starts_with("\\\\")
        && let Some(server) = parts.first_mut()
    {
        server.insert_str(0, "\\\\");
    }
    parts
}

/// UTF-8 from version 4 on; before it the server's ANSI code page, of
/// which Latin-1 is the part every Western one shares.
fn ultra_text(text: &str, unicode: bool) -> Vec<u8> {
    if unicode {
        text.as_bytes().to_vec()
    } else {
        text.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect()
    }
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

/// The fields of a `WIN32_FIND_DATA` entry the listing needs: attributes
/// at 0, the size at 28 (high) and 32 (low), the name at 44, UTF-16 when
/// the server flagged the entry as Unicode. The struct is cut after the
/// name.
fn parse_find_data(data: &[u8], unicode: bool) -> Option<RemoteEntry> {
    let u32_at = |at: usize| data.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let attributes = u32_at(0)?;
    let size = (u64::from(u32_at(28)?) << 32) | u64::from(u32_at(32)?);
    let raw = data.get(FIND_DATA_NAME_AT..)?;
    let name = if unicode {
        let units: Vec<u16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .take_while(|&unit| unit != 0)
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        latin1(raw.split(|&byte| byte == 0).next().unwrap_or_default())
    };
    let dir = attributes & 0x10 != 0;
    (!name.is_empty() && name != "." && name != "..").then_some(RemoteEntry { name, dir, size })
}

/// "C:l\0D:c\0": each drive is its letter, a colon, its kind and a zero.
fn parse_drives(payload: &[u8]) -> Vec<RemoteEntry> {
    payload
        .split(|&byte| byte == 0)
        .filter_map(|drive| drive.get(..2).filter(|letter| letter[1] == b':'))
        .map(|letter| RemoteEntry { name: latin1(letter), dir: true, size: 0 })
        .collect()
}

/// "MM/DD/YYYY HH:MM" in UTC, the modification time UltraVNC reads after
/// the last comma of an offered name. Without it the server would cut a
/// name that has a comma.
fn ultra_timestamp(time: SystemTime) -> String {
    let seconds = time.duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs());
    let (year, month, day) = civil_from_days((seconds / 86_400) as i64);
    let minutes = seconds % 86_400 / 60;
    format!("{month:02}/{day:02}/{year:04} {:02}:{:02}", minutes / 60, minutes % 60)
}

/// Gregorian date of a day counted from 1970-01-01 (Howard Hinnant's
/// algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

// ---------------------------------------------------------------------------
// TightVNC 2: a 32-bit code whose first byte, 0xFC, is the RFB message
// type, then the body. Requests are answered in order; a failure is
// LAST_REQUEST_FAILED with the server's text.

pub(crate) const TIGHT_MESSAGE: u8 = 0xFC;
const T_FILE_LIST_REQUEST: u32 = 0xFC00_0102;
const T_FILE_LIST_REPLY: u32 = 0xFC00_0103;
const T_MD5_REPLY: u32 = 0xFC00_0105;
const T_COMPRESSION_SUPPORT_REPLY: u32 = 0xFC00_0101;
const T_UPLOAD_START_REQUEST: u32 = 0xFC00_0106;
const T_UPLOAD_START_REPLY: u32 = 0xFC00_0107;
const T_UPLOAD_DATA_REQUEST: u32 = 0xFC00_0108;
const T_UPLOAD_DATA_REPLY: u32 = 0xFC00_0109;
const T_UPLOAD_END_REQUEST: u32 = 0xFC00_010A;
const T_UPLOAD_END_REPLY: u32 = 0xFC00_010B;
const T_DOWNLOAD_START_REQUEST: u32 = 0xFC00_010C;
const T_DOWNLOAD_START_REPLY: u32 = 0xFC00_010D;
const T_DOWNLOAD_DATA_REQUEST: u32 = 0xFC00_010E;
const T_DOWNLOAD_DATA_REPLY: u32 = 0xFC00_010F;
const T_DOWNLOAD_END_REPLY: u32 = 0xFC00_0110;
const T_MKDIR_REPLY: u32 = 0xFC00_0112;
const T_REMOVE_REQUEST: u32 = 0xFC00_0113;
const T_REMOVE_REPLY: u32 = 0xFC00_0114;
const T_RENAME_REPLY: u32 = 0xFC00_0116;
const T_DIRSIZE_REPLY: u32 = 0xFC00_0118;
const T_LAST_REQUEST_FAILED_REPLY: u32 = 0xFC00_0119;

/// The client messages a TightVNC server lists among its capabilities
/// when file transfer is on and the session may use it.
pub(crate) const TIGHT_FILE_CAPABILITIES: [u32; 4] =
    [T_FILE_LIST_REQUEST, T_UPLOAD_START_REQUEST, T_DOWNLOAD_START_REQUEST, T_REMOVE_REQUEST];

/// Largest block of a TightVNC reply: a listing of a huge folder or a
/// data block.
const MAX_TIGHT_BLOCK: u32 = 1 << 26;
const MAX_TIGHT_STRING: u32 = 1 << 16;
/// Bytes asked per download request and sent per upload request.
const TIGHT_CHUNK: usize = 128 * 1024;
/// Upload requests sent before the first answer, so a slow link is not
/// one round trip per block.
const TIGHT_WINDOW: usize = 4;

#[derive(Debug)]
pub(crate) enum TightReply {
    FileList(Vec<RemoteEntry>),
    UploadStart,
    UploadData,
    UploadEnd,
    DownloadStart,
    DownloadData(Vec<u8>),
    DownloadEnd,
    /// Answers the client never asks for, read to keep the stream in step.
    Other,
    Failed(String),
}

/// Reads a TightVNC file reply after its first byte, 0xFC.
pub(crate) async fn read_tight<R: AsyncRead + Unpin>(reader: &mut R) -> Result<TightReply, Error> {
    let mut rest = [0u8; 3];
    reader.read_exact(&mut rest).await?;
    let code = u32::from_be_bytes([TIGHT_MESSAGE, rest[0], rest[1], rest[2]]);
    Ok(match code {
        T_FILE_LIST_REPLY => TightReply::FileList(parse_tight_list(&read_tight_block(reader).await?)?),
        T_UPLOAD_START_REPLY => TightReply::UploadStart,
        T_UPLOAD_DATA_REPLY => TightReply::UploadData,
        T_UPLOAD_END_REPLY => TightReply::UploadEnd,
        T_DOWNLOAD_START_REPLY => TightReply::DownloadStart,
        T_DOWNLOAD_DATA_REPLY => TightReply::DownloadData(read_tight_block(reader).await?),
        T_DOWNLOAD_END_REPLY => {
            let mut end = [0u8; 9];
            reader.read_exact(&mut end).await?;
            TightReply::DownloadEnd
        }
        T_COMPRESSION_SUPPORT_REPLY => {
            reader.read_u8().await?;
            TightReply::Other
        }
        T_MD5_REPLY => {
            let mut hash = [0u8; 16];
            reader.read_exact(&mut hash).await?;
            TightReply::Other
        }
        T_DIRSIZE_REPLY => {
            reader.read_u64().await?;
            TightReply::Other
        }
        T_MKDIR_REPLY | T_REMOVE_REPLY | T_RENAME_REPLY => TightReply::Other,
        T_LAST_REQUEST_FAILED_REPLY => TightReply::Failed(read_tight_string(reader).await?),
        other => return Err(Error::Protocol(format!("unknown TightVNC message {other:#010x}"))),
    })
}

/// A block that may be compressed: level, compressed and plain sizes,
/// data. The client always asks for level 0; a server that compresses
/// anyway sends zlib.
async fn read_tight_block<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Vec<u8>, Error> {
    let level = reader.read_u8().await?;
    let compressed = reader.read_u32().await?;
    let plain = reader.read_u32().await?;
    if compressed > MAX_TIGHT_BLOCK || plain > MAX_TIGHT_BLOCK {
        return Err(Error::Protocol(format!("TightVNC block of {compressed}/{plain} bytes")));
    }
    let mut data = vec![0u8; compressed as usize];
    reader.read_exact(&mut data).await?;
    if level == 0 {
        return Ok(data);
    }
    let mut inflated = Vec::with_capacity(plain as usize);
    flate2::read::ZlibDecoder::new(&data[..])
        .take(u64::from(plain))
        .read_to_end(&mut inflated)
        .map_err(|error| Error::Protocol(format!("TightVNC block: {error}")))?;
    Ok(inflated)
}

async fn read_tight_string<R: AsyncRead + Unpin>(reader: &mut R) -> Result<String, Error> {
    let length = reader.read_u32().await?;
    if length > MAX_TIGHT_STRING {
        return Err(Error::Protocol(format!("TightVNC string of {length} bytes")));
    }
    let mut bytes = vec![0u8; length as usize];
    reader.read_exact(&mut bytes).await?;
    Ok(tight_string(&bytes))
}

/// TightVNC writes its strings with the terminating zero.
fn tight_string(bytes: &[u8]) -> String {
    let end = bytes.iter().rposition(|&byte| byte != 0).map_or(0, |last| last + 1);
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn parse_tight_list(data: &[u8]) -> Result<Vec<RemoteEntry>, Error> {
    let short = || Error::Protocol("short TightVNC file list".into());
    let mut at = 0usize;
    let mut take = |count: usize| -> Result<&[u8], Error> {
        let slice = data.get(at..at + count).ok_or_else(short)?;
        at += count;
        Ok(slice)
    };
    let count = u32::from_be_bytes(take(4)?.try_into().expect("4 bytes"));
    let mut entries = Vec::with_capacity(count.min(4096) as usize);
    for _ in 0..count {
        let size = u64::from_be_bytes(take(8)?.try_into().expect("8 bytes"));
        take(8)?; // modification time
        let flags = u16::from_be_bytes(take(2)?.try_into().expect("2 bytes"));
        let length = u32::from_be_bytes(take(4)?.try_into().expect("4 bytes"));
        let name = tight_string(take(length as usize)?);
        if !name.is_empty() {
            entries.push(RemoteEntry { name, dir: flags & 1 != 0, size });
        }
    }
    Ok(entries)
}

/// TightVNC's paths: "/" and the drives below it, "/C:/Users".
fn tight_path(path: &[String]) -> String {
    format!("/{}", path.join("/"))
}

fn tight_utf8(message: &mut Vec<u8>, text: &str) {
    message.extend_from_slice(&(text.len() as u32 + 1).to_be_bytes());
    message.extend_from_slice(text.as_bytes());
    message.push(0);
}

fn tight_request(code: u32) -> Vec<u8> {
    code.to_be_bytes().to_vec()
}

// ---------------------------------------------------------------------------
// Shared by both protocols.

/// Where a dropped file goes on TightVNC, which runs as a service and so
/// has no user desktop of its own: the public desktop shows on every
/// user's.
fn public_desktop() -> Vec<String> {
    ["C:", "Users", "Public", "Desktop"].map(String::from).to_vec()
}

/// `name`, or "name (2).ext" and up when the folder already has it;
/// Windows compares names without case.
pub fn free_name(entries: &[RemoteEntry], name: &str) -> String {
    // Windows compares names without case, accents included.
    let taken = |candidate: &str| {
        let candidate = candidate.to_lowercase();
        entries.iter().any(|entry| entry.name.to_lowercase() == candidate)
    };
    if !taken(name) {
        return name.to_owned();
    }
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    (2..)
        .map(|number| format!("{stem} ({number}){extension}"))
        .find(|candidate| !taken(candidate))
        .unwrap_or_default()
}

fn part_path(local: &Path) -> PathBuf {
    let mut part = local.as_os_str().to_owned();
    part.push(".part");
    PathBuf::from(part)
}

/// `local` for 1, "name (2).ext" and up after it, as the app numbers a
/// download.
fn numbered(local: &Path, number: u32) -> PathBuf {
    if number < 2 {
        return local.to_path_buf();
    }
    let name = file_name(local);
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name.as_str(), String::new()),
    };
    local.with_file_name(format!("{stem} ({number}){extension}"))
}

/// Opens the partial file of a download to `local`, or to the first free
/// "name (n)" when a file or a partial file took the name after the app
/// chose it; returns that `n`, 1 for `local` itself.
fn create_part(local: &Path) -> std::io::Result<(u32, File)> {
    for number in 1.. {
        let candidate = numbered(local, number);
        if candidate.exists() {
            continue;
        }
        match OpenOptions::new().write(true).create_new(true).open(part_path(&candidate)) {
            Ok(file) => return Ok((number, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

/// Gives a finished download, partial under the name numbered `number`,
/// that name, or the next free one when a file took it during the
/// transfer. The standard library has no rename that refuses to
/// replace, so only a file made between the check and the rename would
/// be replaced.
fn save_part(local: &Path, number: u32) -> std::io::Result<()> {
    let part = part_path(&numbered(local, number));
    for number in number.. {
        let candidate = numbered(local, number);
        if !candidate.exists() {
            return std::fs::rename(&part, &candidate);
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

fn file_name(local: &Path) -> String {
    local.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Progress goes out at most this often, and on the last byte.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

struct Progress {
    id: TransferId,
    done: u64,
    total: u64,
    sent: Option<Instant>,
}

impl Progress {
    fn new(id: TransferId, total: u64) -> Self {
        Self { id, done: 0, total, sent: None }
    }

    fn add(&mut self, bytes: usize, emit: &Emit<'_>) {
        self.done += bytes as u64;
        let now = Instant::now();
        let due = self.sent.is_none_or(|sent| now - sent >= PROGRESS_EVERY) || self.done >= self.total;
        if due {
            self.sent = Some(now);
            emit(FileEvent::Progress { id: self.id, done: self.done, total: self.total.max(self.done) });
        }
    }
}

type Emit<'a> = dyn Fn(FileEvent) + Send + Sync + 'a;

/// What the listing that comes back is for.
#[derive(Debug, Clone, Copy)]
enum Purpose {
    /// The app's panel.
    Panel,
    /// The folder a dropped file goes to until one is chosen.
    Home,
    /// The destination of this upload, to pick a free name.
    Upload(TransferId),
}

/// Writes `block` to the end of `file` on a thread made for blocking work,
/// so a slow disk does not hold up the screen updates of the session. The
/// copy of the handle shares its position with `file`.
async fn write_blocking(file: &File, block: Vec<u8>) -> std::io::Result<()> {
    let mut file = file.try_clone()?;
    tokio::task::spawn_blocking(move || file.write_all(&block))
        .await
        .unwrap_or_else(|error| Err(std::io::Error::other(error)))
}

/// How the file task of one connection reaches the session.
pub(crate) struct Link<'a> {
    pub(crate) incoming: &'a mut mpsc::Receiver<Incoming>,
    pub(crate) out: &'a mpsc::Sender<Vec<u8>>,
    pub(crate) on_event: &'a (dyn Fn(Event) + Send + Sync),
}

/// Runs the file side of one connection; it never returns `Ok`, and the
/// connection ending drops it.
pub(crate) async fn run(files: &mut Files, tight: bool, link: Link<'_>) -> Result<(), Error> {
    let told = Arc::clone(&files.told);
    let emit = move |event: FileEvent| {
        if let FileEvent::Finished { id } | FileEvent::Failed { id, .. } | FileEvent::Cancelled { id } =
            &event
        {
            told.lock().unwrap_or_else(PoisonError::into_inner).insert(*id);
        }
        (link.on_event)(Event::Files(event))
    };
    let out = link.out;
    let mut driver = if tight { Driver::Tight(Tight::default()) } else { Driver::Unknown };
    if let Driver::Tight(tight) = &mut driver {
        tight.list(out, Purpose::Home, public_desktop()).await?;
    }
    loop {
        driver.tidy(files, out, &emit).await?;
        let wants_to_send = driver.wants_to_send();
        let deadline = driver.deadline();
        enum Wake<'p> {
            Command(Command),
            Incoming(Incoming),
            Send(mpsc::Permit<'p, Vec<u8>>),
            Deadline,
        }
        let wake = tokio::select! {
            Some(command) = files.commands.recv() => Wake::Command(command),
            Some(message) = link.incoming.recv() => Wake::Incoming(message),
            permit = out.reserve(), if wants_to_send => Wake::Send(permit.map_err(closed)?),
            () = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {
                Wake::Deadline
            }
            else => std::future::pending().await,
        };
        match wake {
            Wake::Command(command) => driver.command(files, command, out, &emit).await?,
            Wake::Incoming(message) => driver.incoming(files, message, out, &emit).await?,
            Wake::Send(permit) => driver.send(files, permit, &emit),
            Wake::Deadline => driver.expire(files, &emit),
        }
    }
}

enum Driver {
    /// No sign of a file extension yet; UltraVNC answers the encodings
    /// right after the setup, the others never do.
    Unknown,
    /// UltraVNC does file transfer and the session may not.
    Refused,
    Ultra(Ultra),
    Tight(Tight),
}

impl Driver {
    fn wants_to_send(&self) -> bool {
        match self {
            Driver::Ultra(ultra) => ultra.wants_to_send(),
            Driver::Tight(tight) => tight.wants_to_send(),
            Driver::Unknown | Driver::Refused => false,
        }
    }

    /// When the server's answer is due, if one is awaited.
    fn deadline(&self) -> Option<Instant> {
        match self {
            Driver::Ultra(ultra) => ultra.deadline(),
            Driver::Tight(_) | Driver::Unknown | Driver::Refused => None,
        }
    }

    fn expire(&mut self, files: &mut Files, emit: &Emit<'_>) {
        if let Driver::Ultra(ultra) = self {
            ultra.expire(files, emit);
        }
    }

    /// Winds down what ended and starts the next transfer.
    async fn tidy(
        &mut self,
        files: &mut Files,
        out: &mpsc::Sender<Vec<u8>>,
        emit: &Emit<'_>,
    ) -> Result<(), Error> {
        match self {
            Driver::Ultra(ultra) => {
                if ultra.ready
                    && files.running.is_none()
                    && ultra.active.is_none()
                    && let Some(job) = files.queue.pop_front()
                {
                    ultra.begin(files, job, out).await?;
                }
            }
            Driver::Tight(tight) => {
                tight.wind_down(files, out).await?;
                if tight.ready
                    && files.running.is_none()
                    && let Some(job) = files.queue.pop_front()
                {
                    tight.begin(files, job, out).await?;
                }
            }
            Driver::Unknown | Driver::Refused => {
                let refused = matches!(self, Driver::Refused);
                for job in files.queue.drain(..) {
                    let error = if refused { FileError::Refused } else { FileError::Unsupported };
                    emit(FileEvent::Failed { id: job.id(), error });
                }
            }
        }
        Ok(())
    }

    async fn command(
        &mut self,
        files: &mut Files,
        command: Command,
        out: &mpsc::Sender<Vec<u8>>,
        emit: &Emit<'_>,
    ) -> Result<(), Error> {
        if let Driver::Ultra(ultra) = self
            && !matches!(command, Command::Cancel(_))
        {
            ultra.ask(out).await?;
        }
        match command {
            Command::Home => match self {
                Driver::Ultra(ultra) if ultra.ready => {
                    emit(FileEvent::Ready { channel: Channel::UltraVnc, home: ultra.home.clone() });
                }
                Driver::Tight(tight) if tight.ready => {
                    emit(FileEvent::Ready { channel: Channel::TightVnc, home: tight.home.clone() });
                }
                Driver::Refused => emit(FileEvent::Refused { channel: Channel::UltraVnc }),
                // `Ready` comes once the server answers.
                Driver::Ultra(_) | Driver::Tight(_) | Driver::Unknown => {}
            },
            Command::List(path) => match self {
                Driver::Ultra(ultra) => ultra.list(out, Purpose::Panel, path).await?,
                Driver::Tight(tight) => tight.list(out, Purpose::Panel, path).await?,
                Driver::Refused => emit(FileEvent::ListingFailed { path, error: FileError::Refused }),
                Driver::Unknown => emit(FileEvent::ListingFailed { path, error: FileError::Unsupported }),
            },
            Command::Upload { id, local, dir } => files.queue.push_back(Job::Upload { id, local, dir }),
            Command::Download { id, remote, local } => {
                files.queue.push_back(Job::Download { id, remote, local });
            }
            Command::Cancel(id) => {
                if let Some(at) = files.queue.iter().position(|job| job.id() == id) {
                    files.queue.remove(at);
                    emit(FileEvent::Cancelled { id });
                } else if files.running_id() == Some(id) {
                    let cancelled = match self {
                        Driver::Ultra(ultra) => ultra.cancel(files, out).await?,
                        Driver::Tight(tight) => tight.cancel(files, out).await?,
                        Driver::Unknown | Driver::Refused => false,
                    };
                    if cancelled {
                        emit(FileEvent::Cancelled { id });
                    }
                }
            }
        }
        Ok(())
    }

    async fn incoming(
        &mut self,
        files: &mut Files,
        message: Incoming,
        out: &mpsc::Sender<Vec<u8>>,
        emit: &Emit<'_>,
    ) -> Result<(), Error> {
        match (message, &mut *self) {
            (Incoming::Ultra(message), Driver::Unknown) if message.kind == U_PROTOCOL_VERSION => {
                *self = Driver::Ultra(Ultra::new(message.param, message.size));
                emit(FileEvent::Available { channel: Channel::UltraVnc });
            }
            (Incoming::Ultra(message), Driver::Ultra(ultra)) if !ultra.asked_home => match message.kind {
                U_FILE_TRANSFER_ACCESS if message.size == 1 => {
                    ultra.asked_home = true;
                    // The server resolves "Desktop" to the desktop of the user
                    // it runs for.
                    ultra.list_raw(out, Purpose::Home, "Desktop".into(), Vec::new()).await?;
                }
                U_FILE_TRANSFER_ACCESS | U_ABORT => {
                    for (purpose, path) in ultra.waiting_lists.drain(..) {
                        if let Purpose::Panel = purpose {
                            emit(FileEvent::ListingFailed { path, error: FileError::Refused });
                        }
                    }
                    *self = Driver::Refused;
                    emit(FileEvent::Refused { channel: Channel::UltraVnc });
                }
                _ => {}
            },
            (Incoming::Ultra(message), Driver::Ultra(ultra)) => {
                ultra.incoming(files, message, out, emit).await?
            }
            (Incoming::Tight(reply), Driver::Tight(tight)) => tight.incoming(files, reply, out, emit).await?,
            _ => {}
        }
        Ok(())
    }

    fn send(&mut self, files: &mut Files, permit: mpsc::Permit<'_, Vec<u8>>, emit: &Emit<'_>) {
        match self {
            Driver::Ultra(ultra) => ultra.send(files, permit, emit),
            Driver::Tight(tight) => tight.send(files, permit, emit),
            Driver::Unknown | Driver::Refused => {}
        }
    }
}

impl Files {
    fn running_id(&self) -> Option<TransferId> {
        self.running.as_ref().map(|(id, _)| *id)
    }

    /// The transfer no longer holds the connection.
    fn release(&mut self) {
        if let Some((id, _)) = self.running.take() {
            self.told.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
        }
    }

    /// Deletes the partial file of the download that runs; its handle must
    /// be closed already, or Windows keeps the file.
    fn drop_part(&mut self) {
        if let Some((_, part)) = &mut self.running
            && let Some(part) = part.take()
        {
            let _ = std::fs::remove_file(part);
        }
    }
}

fn closed<T>(_: mpsc::error::SendError<T>) -> Error {
    Error::Protocol("writer closed".into())
}

/// A local file to upload: its handle, size and modification time.
fn open_upload(local: &Path) -> std::io::Result<(File, u64, SystemTime)> {
    let file = File::open(local)?;
    let metadata = file.metadata()?;
    if metadata.is_dir() {
        return Err(std::io::Error::new(std::io::ErrorKind::IsADirectory, "folder"));
    }
    Ok((file, metadata.len(), metadata.modified().unwrap_or(UNIX_EPOCH)))
}

/// The name an upload takes in `dir`, from the listing of `dir`, and the
/// local file opened.
struct Prepared {
    name: String,
    remote: Vec<String>,
    file: File,
    size: u64,
    modified: SystemTime,
}

fn prepare(
    local: &Path,
    dir: Vec<String>,
    listing: Result<Vec<RemoteEntry>, FileError>,
) -> Result<Prepared, FileError> {
    let entries = listing?;
    let (file, size, modified) = open_upload(local)?;
    let name = free_name(&entries, &file_name(local));
    let mut remote = dir;
    remote.push(name.clone());
    Ok(Prepared { name, remote, file, size, modified })
}

// ---------------------------------------------------------------------------

/// A listing the server is answering, UltraVNC's: first the folder's own
/// path, then an entry per message, then an empty message.
struct UltraListing {
    purpose: Purpose,
    path: Vec<String>,
    header_seen: bool,
    entries: Vec<RemoteEntry>,
    /// Past `MAX_LISTING_ENTRIES` or `MAX_ENTRY_NAME`: the rest is read
    /// and dropped, to stay in step with the server, and the listing fails.
    too_large: bool,
}

enum UltraActive {
    /// The listing of the destination comes first, for a free name.
    Listing {
        local: PathBuf,
        dir: Vec<String>,
    },
    /// The answer is due by `until`.
    Offered {
        file: File,
        progress: Progress,
        until: Instant,
    },
    Sending {
        file: File,
        progress: Progress,
    },
    Requested {
        local: PathBuf,
        until: Instant,
    },
    /// Cancelled before the server answered (`answer` is the kind of
    /// message awaited). The next transfer waits for that answer, or
    /// `until`, since nothing in it tells which request it is for.
    Abandoned {
        answer: u8,
        until: Instant,
    },
    /// Into the partial file of `local` numbered `number`.
    Receiving {
        local: PathBuf,
        number: u32,
        file: File,
        progress: Progress,
    },
    /// Cancelled or failed while the server sends; its packets are read
    /// until it ends or aborts.
    Draining,
}

struct Ultra {
    unicode: bool,
    block: usize,
    /// The permission was asked, with the first file action.
    asked: bool,
    asked_home: bool,
    /// Where uploads with no folder go: the user's desktop.
    home: Vec<String>,
    ready: bool,
    listing: Option<UltraListing>,
    waiting_lists: VecDeque<(Purpose, Vec<String>)>,
    active: Option<UltraActive>,
}

impl Ultra {
    fn new(version: u16, block: u32) -> Self {
        // Version 3 and later say their block size; the older ones read 8 KiB.
        let block = if version >= 3 && (4096..=1 << 20).contains(&block) { block as usize } else { 8192 };
        Self {
            unicode: version >= 4,
            block,
            asked: false,
            asked_home: false,
            home: Vec::new(),
            ready: false,
            listing: None,
            waiting_lists: VecDeque::new(),
            active: None,
        }
    }

    fn wants_to_send(&self) -> bool {
        matches!(self.active, Some(UltraActive::Sending { .. }))
    }

    fn deadline(&self) -> Option<Instant> {
        match self.active {
            Some(
                UltraActive::Offered { until, .. }
                | UltraActive::Requested { until, .. }
                | UltraActive::Abandoned { until, .. },
            ) => Some(until),
            _ => None,
        }
    }

    /// The server did not answer in time: the transfer fails and the next
    /// one starts.
    fn expire(&mut self, files: &mut Files, emit: &Emit<'_>) {
        if self.deadline().is_none_or(|until| Instant::now() < until) {
            return;
        }
        let id = match self.active.take() {
            Some(UltraActive::Offered { progress, .. }) => Some(progress.id),
            Some(UltraActive::Requested { .. }) => files.running_id(),
            _ => None,
        };
        if let Some(id) = id {
            emit(FileEvent::Failed { id, error: FileError::NoAnswer });
            files.release();
        }
    }

    /// Asks for permission the way viewers since 1.0 do: an abort that
    /// carries the version, which the server answers with its access.
    async fn ask(&mut self, out: &mpsc::Sender<Vec<u8>>) -> Result<(), Error> {
        if !self.asked {
            self.asked = true;
            out.send(ultra_message(U_ABORT, U_PERMISSION_VERSION, 0, &[])).await.map_err(closed)?;
        }
        Ok(())
    }

    async fn list(
        &mut self,
        out: &mpsc::Sender<Vec<u8>>,
        purpose: Purpose,
        path: Vec<String>,
    ) -> Result<(), Error> {
        // Before the access and the home, listings wait for them.
        if self.listing.is_some() || !self.ready {
            self.waiting_lists.push_back((purpose, path));
            return Ok(());
        }
        let raw = ultra_path(&path, true);
        self.list_raw(out, purpose, raw, path).await
    }

    async fn list_raw(
        &mut self,
        out: &mpsc::Sender<Vec<u8>>,
        purpose: Purpose,
        raw: String,
        path: Vec<String>,
    ) -> Result<(), Error> {
        let flag = if self.unicode { U_UNICODE } else { 0 };
        let message = if raw.is_empty() {
            ultra_message(U_DIR_CONTENT_REQUEST, U_R_DRIVES_LIST | flag, 0, &[])
        } else {
            ultra_message(U_DIR_CONTENT_REQUEST, U_R_DIR_CONTENT | flag, 0, &ultra_text(&raw, self.unicode))
        };
        out.send(message).await.map_err(closed)?;
        self.listing =
            Some(UltraListing { purpose, path, header_seen: false, entries: Vec::new(), too_large: false });
        Ok(())
    }

    async fn begin(&mut self, files: &mut Files, job: Job, out: &mpsc::Sender<Vec<u8>>) -> Result<(), Error> {
        files.running = Some((job.id(), None));
        match job {
            Job::Upload { id, local, dir } => {
                let dir = if dir.is_empty() { self.home.clone() } else { dir };
                self.active = Some(UltraActive::Listing { local, dir: dir.clone() });
                self.list(out, Purpose::Upload(id), dir).await?;
            }
            Job::Download { remote, local, .. } => {
                let path = ultra_text(&ultra_path(&remote, false), self.unicode);
                out.send(ultra_message(U_FILE_TRANSFER_REQUEST, 0, 0, &path)).await.map_err(closed)?;
                let until = Instant::now() + ULTRA_ANSWER_WITHIN;
                self.active = Some(UltraActive::Requested { local, until });
            }
        }
        Ok(())
    }

    async fn incoming(
        &mut self,
        files: &mut Files,
        message: UltraMessage,
        out: &mpsc::Sender<Vec<u8>>,
        emit: &Emit<'_>,
    ) -> Result<(), Error> {
        match message.kind {
            U_DIR_PACKET => self.dir_packet(files, message, out, emit).await?,
            U_FILE_ACCEPT_HEADER => self.accepted(files, message.size, out, emit).await?,
            U_FILE_HEADER => self.header(files, &message, out, emit).await?,
            U_FILE_PACKET => self.packet(files, &message, out, emit).await?,
            U_END_OF_FILE => self.end(files, emit, true),
            U_ABORT => self.end(files, emit, false),
            // Checksums of a file of the same name, for a delta upload; the
            // client sends every block, and its names never repeat anyway.
            _ => {}
        }
        Ok(())
    }

    async fn dir_packet(
        &mut self,
        files: &mut Files,
        message: UltraMessage,
        out: &mpsc::Sender<Vec<u8>>,
        emit: &Emit<'_>,
    ) -> Result<(), Error> {
        let Some(listing) = &mut self.listing else { return Ok(()) };
        let unicode = message.param & U_UNICODE != 0;
        let outcome = match message.param & !U_UNICODE {
            U_A_DRIVES_LIST => Ok(parse_drives(&message.payload)),
            U_A_DIR_INACCESSIBLE => Err(FileError::Inaccessible),
            U_A_DIRECTORY | U_A_FILE if !message.payload.is_empty() => {
                if listing.header_seen {
                    let fits = !listing.too_large
                        && listing.entries.len() < MAX_LISTING_ENTRIES
                        && message.payload.len() <= FIND_DATA_NAME_AT + MAX_ENTRY_NAME;
                    if fits {
                        listing.entries.extend(parse_find_data(&message.payload, unicode));
                    } else {
                        listing.too_large = true;
                        listing.entries = Vec::new();
                    }
                } else {
                    listing.header_seen = true;
                    let text = match unicode {
                        true => String::from_utf8_lossy(&message.payload).into_owned(),
                        false => latin1(&message.payload),
                    };
                    listing.path = split_windows(&text);
                }
                return Ok(());
            }
            _ if listing.too_large => Err(FileError::TooLarge),
            _ => Ok(std::mem::take(&mut listing.entries)),
        };
        let Some(listing) = self.listing.take() else { return Ok(()) };
        self.listed(files, listing.purpose, listing.path, outcome, out, emit).await?;
        if let Some((purpose, path)) = self.waiting_lists.pop_front() {
            self.list(out, purpose, path).await?;
        }
        Ok(())
    }

    async fn listed(
        &mut self,
        files: &mut Files,
        purpose: Purpose,
        path: Vec<String>,
        outcome: Result<Vec<RemoteEntry>, FileError>,
        out: &mpsc::Sender<Vec<u8>>,
        emit: &Emit<'_>,
    ) -> Result<(), Error> {
        match purpose {
            Purpose::Panel => emit(match outcome {
                Ok(entries) => FileEvent::Listing { path, entries },
                Err(error) => FileEvent::ListingFailed { path, error },
            }),
            Purpose::Home => {
                self.ready = true;
                self.home = if outcome.is_ok() && !path.is_empty() { path } else { public_desktop() };
                emit(FileEvent::Ready { channel: Channel::UltraVnc, home: self.home.clone() });
            }
            Purpose::Upload(id) => {
                if files.running_id() != Some(id) || !matches!(self.active, Some(UltraActive::Listing { .. }))
                {
                    return Ok(());
                }
                let Some(UltraActive::Listing { local, dir }) = self.active.take() else { return Ok(()) };
                let prepared = match prepare(&local, dir, outcome) {
                    Ok(prepared) => prepared,
                    Err(error) => {
                        files.release();
                        emit(FileEvent::Failed { id, error });
                        return Ok(());
                    }
                };
                let Prepared { name, remote, file, size, modified } = prepared;
                let mut payload = ultra_text(&ultra_path(&remote, false), self.unicode);
                payload.extend_from_slice(format!(",{}", ultra_timestamp(modified)).as_bytes());
                let mut message = ultra_message(U_FILE_TRANSFER_OFFER, 0, size as u32, &payload);
                message.extend_from_slice(&((size >> 32) as u32).to_be_bytes());
                out.send(message).await.map_err(closed)?;
                emit(FileEvent::Started { id, name, total: size });
                let progress = Progress::new(id, size);
                let until = Instant::now() + ULTRA_ANSWER_WITHIN;
                self.active = Some(UltraActive::Offered { file, progress, until });
            }
        }
        Ok(())
    }

    async fn accepted(
        &mut self,
        files: &mut Files,
        answer: u32,
        out: &mpsc::Sender<Vec<u8>>,
        emit: &Emit<'_>,
    ) -> Result<(), Error> {
        match self.active.take() {
            Some(UltraActive::Offered { file, progress, .. }) => {
                if answer != U_ERROR {
                    self.active = Some(UltraActive::Sending { file, progress });
                } else {
                    emit(FileEvent::Failed { id: progress.id, error: FileError::Rejected });
                    files.release();
                }
            }
            Some(UltraActive::Abandoned { answer: U_FILE_ACCEPT_HEADER, .. }) | None => {
                // Accepted after the cancel or the deadline: the abort makes
                // the server delete what it opened.
                if answer != U_ERROR {
                    out.send(ultra_message(U_ABORT, 0, 0, &[])).await.map_err(closed)?;
                }
            }
            other => self.active = other,
        }
        Ok(())
    }

    fn send(&mut self, files: &mut Files, permit: mpsc::Permit<'_, Vec<u8>>, emit: &Emit<'_>) {
        let Some(UltraActive::Sending { file, progress }) = &mut self.active else { return };
        let mut block = vec![0u8; self.block];
        let id = progress.id;
        match file.read(&mut block) {
            Ok(0) => {
                permit.send(ultra_message(U_END_OF_FILE, 0, 0, &[]));
                self.active = None;
                files.release();
                emit(FileEvent::Finished { id });
            }
            Ok(read) => {
                // Size 0: the block goes as it is, not compressed.
                permit.send(ultra_message(U_FILE_PACKET, 0, 0, &block[..read]));
                progress.add(read, emit);
            }
            Err(error) => {
                permit.send(ultra_message(U_ABORT, 0, 0, &[]));
                self.active = None;
                files.release();
                emit(FileEvent::Failed { id, error: error.into() });
            }
        }
    }

    async fn header(
        &mut self,
        files: &mut Files,
        message: &UltraMessage,
        out: &mpsc::Sender<Vec<u8>>,
        emit: &Emit<'_>,
    ) -> Result<(), Error> {
        let refused = message.size == U_ERROR && message.size_high == U_ERROR;
        // A header answered with -1 makes the server close the file.
        let refuse = ultra_message(U_FILE_HEADER, 0, U_ERROR, &[]);
        let local = match self.active.take() {
            Some(UltraActive::Requested { local, .. }) => local,
            Some(UltraActive::Abandoned { answer: U_FILE_HEADER, .. }) | None => {
                // Sent after the cancel or the deadline.
                if !refused {
                    out.send(refuse).await.map_err(closed)?;
                }
                return Ok(());
            }
            other => {
                self.active = other;
                return Ok(());
            }
        };
        let Some(id) = files.running_id() else { return Ok(()) };
        if refused {
            emit(FileEvent::Failed { id, error: FileError::Rejected });
            files.release();
            return Ok(());
        }
        let (number, file) = match create_part(&local) {
            Ok(created) => created,
            Err(error) => {
                out.send(refuse).await.map_err(closed)?;
                files.release();
                emit(FileEvent::Failed { id, error: error.into() });
                return Ok(());
            }
        };
        let free = numbered(&local, number);
        files.running = Some((id, Some(part_path(&free))));
        let total = (u64::from(message.size_high) << 32) | u64::from(message.size);
        emit(FileEvent::Started { id, name: file_name(&free), total });
        out.send(ultra_message(U_FILE_HEADER, 0, 0, &[])).await.map_err(closed)?;
        let progress = Progress::new(id, total);
        self.active = Some(UltraActive::Receiving { local, number, file, progress });
        Ok(())
    }

    async fn packet(
        &mut self,
        files: &mut Files,
        message: &UltraMessage,
        out: &mpsc::Sender<Vec<u8>>,
        emit: &Emit<'_>,
    ) -> Result<(), Error> {
        let Some(UltraActive::Receiving { file, progress, .. }) = &mut self.active else { return Ok(()) };
        let written = match message.size {
            1 => {
                let mut block = Vec::with_capacity(self.block);
                flate2::read::ZlibDecoder::new(&message.payload[..])
                    .take(MAX_ULTRA_BLOCK as u64)
                    .read_to_end(&mut block)
                    .map(|_| block)
            }
            _ => Ok(message.payload.clone()),
        };
        let written = match written {
            Ok(block) => {
                let bytes = block.len();
                write_blocking(file, block).await.map(|()| bytes)
            }
            Err(error) => Err(error),
        };
        match written {
            Ok(bytes) => progress.add(bytes, emit),
            Err(error) => {
                let id = progress.id;
                out.send(ultra_message(U_ABORT, 0, 0, &[])).await.map_err(closed)?;
                // Closes the partial file before it is deleted.
                self.active = Some(UltraActive::Draining);
                files.drop_part();
                emit(FileEvent::Failed { id, error: error.into() });
            }
        }
        Ok(())
    }

    /// The server ended a download (`completed`) or aborted it.
    fn end(&mut self, files: &mut Files, emit: &Emit<'_>, completed: bool) {
        match self.active.take() {
            Some(UltraActive::Receiving { local, number, file, progress }) => {
                let id = progress.id;
                // Closed before the rename or the delete.
                drop(file);
                if !completed {
                    files.drop_part();
                    emit(FileEvent::Failed { id, error: FileError::Rejected });
                } else if let Err(error) = save_part(&local, number) {
                    files.drop_part();
                    emit(FileEvent::Failed { id, error: error.into() });
                } else {
                    emit(FileEvent::Finished { id });
                }
                files.release();
            }
            Some(UltraActive::Draining) => files.release(),
            // An abort for an offer, a request or an upload: the server
            // refused or gave up on the file.
            Some(UltraActive::Offered { progress, .. } | UltraActive::Sending { progress, .. })
                if !completed =>
            {
                emit(FileEvent::Failed { id: progress.id, error: FileError::Rejected });
                files.release();
            }
            Some(UltraActive::Requested { .. }) if !completed => {
                if let Some(id) = files.running_id() {
                    emit(FileEvent::Failed { id, error: FileError::Rejected });
                }
                files.release();
            }
            Some(UltraActive::Abandoned { .. }) if !completed => {}
            other => self.active = other,
        }
    }

    /// Cancels the transfer that runs; true when it stopped for the app.
    async fn cancel(&mut self, files: &mut Files, out: &mpsc::Sender<Vec<u8>>) -> Result<bool, Error> {
        match &mut self.active {
            Some(UltraActive::Listing { .. }) => {
                // The listing still comes back and finds no upload to start.
                self.active = None;
                files.release();
            }
            Some(UltraActive::Offered { until, .. }) => {
                self.active = Some(UltraActive::Abandoned { answer: U_FILE_ACCEPT_HEADER, until: *until });
                files.release();
            }
            Some(UltraActive::Requested { until, .. }) => {
                self.active = Some(UltraActive::Abandoned { answer: U_FILE_HEADER, until: *until });
                files.release();
            }
            Some(UltraActive::Sending { .. }) => {
                // The server deletes what it received.
                out.send(ultra_message(U_ABORT, 0, 0, &[])).await.map_err(closed)?;
                self.active = None;
                files.release();
            }
            Some(UltraActive::Receiving { .. }) => {
                out.send(ultra_message(U_ABORT, 0, 0, &[])).await.map_err(closed)?;
                self.active = Some(UltraActive::Draining);
                files.drop_part();
            }
            Some(UltraActive::Draining | UltraActive::Abandoned { .. }) | None => return Ok(false),
        }
        Ok(true)
    }
}

// ---------------------------------------------------------------------------

/// The reply the server owes, in the order of the requests.
#[derive(Debug)]
enum Expect {
    List(Purpose, Vec<String>),
    UploadStart(TransferId),
    UploadData(TransferId),
    UploadEnd(TransferId),
    DownloadStart(TransferId),
    DownloadData(TransferId),
    /// The end and removal of an upload that will not finish.
    Ignore,
}

enum TightActive {
    Listing {
        local: PathBuf,
        dir: Vec<String>,
    },
    Sending(TightUpload),
    /// Into the partial file of `local` numbered `number`.
    Downloading {
        local: PathBuf,
        number: u32,
        file: Option<File>,
        progress: Progress,
        cancelled: bool,
    },
}

struct TightUpload {
    file: File,
    modified: SystemTime,
    remote: String,
    progress: Progress,
    /// The start was answered; data goes only after it.
    started: bool,
    /// Requests not yet answered: the start and the data blocks.
    unanswered: usize,
    end_of_file: bool,
    ended: bool,
    /// Cancelled, or failed after the server opened the file: once nothing
    /// is in flight, it is closed and removed on the server.
    abandoned: bool,
}

#[derive(Default)]
struct Tight {
    ready: bool,
    /// Where uploads with no folder go: the public desktop.
    home: Vec<String>,
    expect: VecDeque<Expect>,
    active: Option<TightActive>,
}

impl Tight {
    fn wants_to_send(&self) -> bool {
        matches!(&self.active, Some(TightActive::Sending(upload))
            if upload.started && !upload.end_of_file && !upload.abandoned && upload.unanswered < TIGHT_WINDOW)
    }

    async fn list(
        &mut self,
        out: &mpsc::Sender<Vec<u8>>,
        purpose: Purpose,
        path: Vec<String>,
    ) -> Result<(), Error> {
        let mut message = tight_request(T_FILE_LIST_REQUEST);
        message.push(0);
        tight_utf8(&mut message, &tight_path(&path));
        out.send(message).await.map_err(closed)?;
        self.expect.push_back(Expect::List(purpose, path));
        Ok(())
    }

    async fn begin(&mut self, files: &mut Files, job: Job, out: &mpsc::Sender<Vec<u8>>) -> Result<(), Error> {
        files.running = Some((job.id(), None));
        match job {
            Job::Upload { id, local, dir } => {
                let dir = if dir.is_empty() { self.home.clone() } else { dir };
                self.active = Some(TightActive::Listing { local, dir: dir.clone() });
                self.list(out, Purpose::Upload(id), dir).await?;
            }
            Job::Download { id, remote, local } => {
                let mut message = tight_request(T_DOWNLOAD_START_REQUEST);
                tight_utf8(&mut message, &tight_path(&remote));
                message.extend_from_slice(&0u64.to_be_bytes());
                out.send(message).await.map_err(closed)?;
                self.expect.push_back(Expect::DownloadStart(id));
                let progress = Progress::new(id, 0);
                self.active = Some(TightActive::Downloading {
                    local,
                    number: 1,
                    file: None,
                    progress,
                    cancelled: false,
                });
            }
        }
        Ok(())
    }

    async fn incoming(
        &mut self,
        files: &mut Files,
        reply: TightReply,
        out: &mpsc::Sender<Vec<u8>>,
        emit: &Emit<'_>,
    ) -> Result<(), Error> {
        let Some(expected) = self.expect.pop_front() else {
            return Err(Error::Protocol("TightVNC file reply without a request".into()));
        };
        let (reply, failure) = match reply {
            TightReply::Failed(text) => (None, Some(FileError::Server(text))),
            reply => (Some(reply), None),
        };
        match expected {
            Expect::List(purpose, path) => {
                let outcome = match (reply, failure) {
                    (Some(TightReply::FileList(entries)), _) => Ok(entries),
                    (_, Some(error)) => Err(error),
                    _ => return Err(unexpected()),
                };
                self.listed(files, purpose, path, outcome, out, emit).await?;
            }
            Expect::Ignore => {}
            Expect::UploadStart(id) | Expect::UploadData(id) => {
                let Some(TightActive::Sending(upload)) = &mut self.active else { return Ok(()) };
                upload.unanswered -= 1;
                let first = matches!(expected, Expect::UploadStart(_));
                match failure {
                    // Nothing opened on the server: the upload just ends.
                    Some(error) if first => {
                        let cancelled = upload.abandoned;
                        self.active = None;
                        files.release();
                        if !cancelled {
                            emit(FileEvent::Failed { id, error });
                        }
                    }
                    Some(error) => {
                        if !upload.abandoned {
                            upload.abandoned = true;
                            emit(FileEvent::Failed { id, error });
                        }
                    }
                    None if first => upload.started = true,
                    None => {}
                }
                self.end_upload(out).await?;
            }
            Expect::UploadEnd(id) => {
                self.active = None;
                files.release();
                emit(match failure {
                    Some(error) => FileEvent::Failed { id, error },
                    None => FileEvent::Finished { id },
                });
            }
            Expect::DownloadStart(id) | Expect::DownloadData(id) => {
                self.downloaded(files, id, reply, failure, out, emit).await?;
            }
        }
        Ok(())
    }

    async fn listed(
        &mut self,
        files: &mut Files,
        purpose: Purpose,
        path: Vec<String>,
        outcome: Result<Vec<RemoteEntry>, FileError>,
        out: &mpsc::Sender<Vec<u8>>,
        emit: &Emit<'_>,
    ) -> Result<(), Error> {
        match purpose {
            Purpose::Panel => emit(match outcome {
                Ok(entries) => FileEvent::Listing { path, entries },
                Err(error) => FileEvent::ListingFailed { path, error },
            }),
            Purpose::Home => {
                self.ready = true;
                self.home = if outcome.is_ok() { path } else { Vec::new() };
                emit(FileEvent::Ready { channel: Channel::TightVnc, home: self.home.clone() });
            }
            Purpose::Upload(id) => {
                if files.running_id() != Some(id) || !matches!(self.active, Some(TightActive::Listing { .. }))
                {
                    return Ok(());
                }
                let Some(TightActive::Listing { local, dir }) = self.active.take() else { return Ok(()) };
                let Prepared { name, remote, file, size, modified } = match prepare(&local, dir, outcome) {
                    Ok(prepared) => prepared,
                    Err(error) => {
                        files.release();
                        emit(FileEvent::Failed { id, error });
                        return Ok(());
                    }
                };
                let remote = tight_path(&remote);
                let mut message = tight_request(T_UPLOAD_START_REQUEST);
                tight_utf8(&mut message, &remote);
                // Flag 1 truncates: a file created under this name since the
                // listing is replaced whole rather than overwritten in part.
                message.push(1);
                message.extend_from_slice(&0u64.to_be_bytes());
                out.send(message).await.map_err(closed)?;
                self.expect.push_back(Expect::UploadStart(id));
                emit(FileEvent::Started { id, name, total: size });
                self.active = Some(TightActive::Sending(TightUpload {
                    file,
                    modified,
                    remote,
                    progress: Progress::new(id, size),
                    started: false,
                    unanswered: 1,
                    end_of_file: false,
                    ended: false,
                    abandoned: false,
                }));
            }
        }
        Ok(())
    }

    fn send(&mut self, _files: &mut Files, permit: mpsc::Permit<'_, Vec<u8>>, emit: &Emit<'_>) {
        let Some(TightActive::Sending(upload)) = &mut self.active else { return };
        let mut block = vec![0u8; TIGHT_CHUNK];
        let id = upload.progress.id;
        let read = match upload.file.read(&mut block) {
            Ok(read) => read,
            Err(error) => {
                upload.abandoned = true;
                emit(FileEvent::Failed { id, error: error.into() });
                return;
            }
        };
        if read == 0 {
            upload.end_of_file = true;
            // The end goes once the server answered every block.
            if upload.unanswered == 0 {
                upload.ended = true;
                permit.send(tight_upload_end(upload.modified));
                self.expect.push_back(Expect::UploadEnd(id));
            }
            return;
        }
        let mut message = tight_request(T_UPLOAD_DATA_REQUEST);
        message.push(0);
        message.extend_from_slice(&(read as u32).to_be_bytes());
        message.extend_from_slice(&(read as u32).to_be_bytes());
        message.extend_from_slice(&block[..read]);
        permit.send(message);
        upload.unanswered += 1;
        upload.progress.add(read, emit);
        self.expect.push_back(Expect::UploadData(id));
    }

    /// Sends the end of a finished upload once every block was answered.
    async fn end_upload(&mut self, out: &mpsc::Sender<Vec<u8>>) -> Result<(), Error> {
        let Some(TightActive::Sending(upload)) = &mut self.active else { return Ok(()) };
        if upload.unanswered == 0 && upload.end_of_file && !upload.ended && !upload.abandoned {
            upload.ended = true;
            out.send(tight_upload_end(upload.modified)).await.map_err(closed)?;
            self.expect.push_back(Expect::UploadEnd(upload.progress.id));
        }
        Ok(())
    }

    /// Closes on the server an upload that will not finish and removes
    /// what it wrote, once nothing is in flight; the next upload waits
    /// for it, since the server has a single open file.
    async fn wind_down(&mut self, files: &mut Files, out: &mpsc::Sender<Vec<u8>>) -> Result<(), Error> {
        let Some(TightActive::Sending(upload)) = &self.active else { return Ok(()) };
        if !upload.abandoned || upload.unanswered > 0 || upload.ended {
            return Ok(());
        }
        if upload.started {
            out.send(tight_upload_end(upload.modified)).await.map_err(closed)?;
            let mut remove = tight_request(T_REMOVE_REQUEST);
            tight_utf8(&mut remove, &upload.remote);
            out.send(remove).await.map_err(closed)?;
            self.expect.extend([Expect::Ignore, Expect::Ignore]);
        }
        self.active = None;
        files.release();
        Ok(())
    }

    async fn downloaded(
        &mut self,
        files: &mut Files,
        id: TransferId,
        reply: Option<TightReply>,
        failure: Option<FileError>,
        out: &mpsc::Sender<Vec<u8>>,
        emit: &Emit<'_>,
    ) -> Result<(), Error> {
        let Some(TightActive::Downloading { local, number, file, progress, cancelled }) = &mut self.active
        else {
            return Ok(());
        };
        if *cancelled {
            self.active = None;
            files.release();
            return Ok(());
        }
        if let Some(error) = failure {
            *file = None;
            files.drop_part();
            self.active = None;
            files.release();
            emit(FileEvent::Failed { id, error });
            return Ok(());
        }
        match reply {
            Some(TightReply::DownloadStart) => {
                match create_part(local) {
                    Ok((free, created)) => (*number, *file) = (free, Some(created)),
                    Err(error) => {
                        self.active = None;
                        files.release();
                        emit(FileEvent::Failed { id, error: error.into() });
                        return Ok(());
                    }
                }
                let free = numbered(local, *number);
                files.running = Some((id, Some(part_path(&free))));
                emit(FileEvent::Started { id, name: file_name(&free), total: progress.total });
            }
            Some(TightReply::DownloadData(data)) => {
                let bytes = data.len();
                let written = match file.as_ref() {
                    Some(file) => write_blocking(file, data).await,
                    None => Ok(()),
                };
                if let Err(error) = written {
                    *file = None;
                    files.drop_part();
                    self.active = None;
                    files.release();
                    emit(FileEvent::Failed { id, error: error.into() });
                    return Ok(());
                }
                progress.add(bytes, emit);
            }
            Some(TightReply::DownloadEnd) => {
                let saved = match file.take() {
                    Some(file) => {
                        drop(file);
                        save_part(local, *number)
                    }
                    None => Ok(()),
                };
                if saved.is_err() {
                    files.drop_part();
                }
                self.active = None;
                files.release();
                emit(match saved {
                    Ok(()) => FileEvent::Finished { id },
                    Err(error) => FileEvent::Failed { id, error: error.into() },
                });
                return Ok(());
            }
            _ => return Err(unexpected()),
        }
        let mut message = tight_request(T_DOWNLOAD_DATA_REQUEST);
        message.push(0);
        message.extend_from_slice(&(TIGHT_CHUNK as u32).to_be_bytes());
        out.send(message).await.map_err(closed)?;
        self.expect.push_back(Expect::DownloadData(id));
        Ok(())
    }

    /// Cancels the transfer that runs; true when it stopped for the app.
    async fn cancel(&mut self, files: &mut Files, out: &mpsc::Sender<Vec<u8>>) -> Result<bool, Error> {
        match &mut self.active {
            Some(TightActive::Listing { .. }) => {
                self.active = None;
                files.release();
            }
            Some(TightActive::Sending(upload)) => {
                if upload.ended {
                    return Ok(false);
                }
                upload.abandoned = true;
                self.wind_down(files, out).await?;
            }
            Some(TightActive::Downloading { cancelled, file, .. }) => {
                *cancelled = true;
                *file = None;
                files.drop_part();
            }
            None => return Ok(false),
        }
        Ok(true)
    }
}

fn tight_upload_end(modified: SystemTime) -> Vec<u8> {
    let millis = modified.duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as u64);
    let mut message = tight_request(T_UPLOAD_END_REQUEST);
    message.extend_from_slice(&0u16.to_be_bytes());
    message.extend_from_slice(&millis.to_be_bytes());
    message
}

fn unexpected() -> Error {
    Error::Protocol("TightVNC file reply out of order".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_written_off_the_task_follow_each_other() {
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let path = std::env::temp_dir().join(format!("trinect-rfb-write-{}", std::process::id()));
        let file = File::create(&path).unwrap();
        runtime.block_on(async {
            write_blocking(&file, b"primeiro ".to_vec()).await.unwrap();
            write_blocking(&file, b"segundo".to_vec()).await.unwrap();
        });
        drop(file);
        assert_eq!(std::fs::read(&path).unwrap(), b"primeiro segundo");
        std::fs::remove_file(&path).unwrap();
    }

    fn entry(name: &str) -> RemoteEntry {
        RemoteEntry { name: name.into(), dir: false, size: 0 }
    }

    #[test]
    fn free_name_numbers_a_taken_name() {
        let entries = [entry("relatorio.pdf"), entry("RELATORIO (2).PDF"), entry("notas")];
        assert_eq!(free_name(&entries, "novo.txt"), "novo.txt");
        assert_eq!(free_name(&entries, "relatorio.pdf"), "relatorio (3).pdf");
        assert_eq!(free_name(&entries, "notas"), "notas (2)");
        assert_eq!(free_name(&[entry(".bashrc")], ".bashrc"), ".bashrc (2)");
    }

    #[test]
    fn free_name_ignores_case_beyond_ascii() {
        assert_eq!(free_name(&[entry("ÁREA.txt")], "área.txt"), "área (2).txt");
    }

    fn temp_dir(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("trinect-files-unit-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn numbered_names_follow_the_app() {
        let dir = Path::new("downloads");
        assert_eq!(numbered(&dir.join("nota.txt"), 1), dir.join("nota.txt"));
        assert_eq!(numbered(&dir.join("nota.txt"), 2), dir.join("nota (2).txt"));
        assert_eq!(numbered(&dir.join("arquivo.tar.gz"), 3), dir.join("arquivo.tar (3).gz"));
        assert_eq!(numbered(&dir.join(".bashrc"), 2), dir.join(".bashrc (2)"));
    }

    #[test]
    fn a_download_never_replaces_a_file() {
        let dir = temp_dir("no-replace");
        let local = dir.join("nota.txt");
        // Taken after the app chose the name: the file and a partial file.
        std::fs::write(&local, b"antigo").unwrap();
        std::fs::write(dir.join("nota (2).txt.part"), b"outro").unwrap();
        let (number, mut file) = create_part(&local).unwrap();
        assert_eq!(number, 3);
        file.write_all(b"novo").unwrap();
        drop(file);
        // Taken during the transfer.
        let free = dir.join("nota (3).txt");
        std::fs::write(&free, b"durante").unwrap();
        save_part(&local, number).unwrap();
        assert_eq!(std::fs::read(&local).unwrap(), b"antigo");
        assert_eq!(std::fs::read(&free).unwrap(), b"durante");
        assert_eq!(std::fs::read(dir.join("nota (4).txt")).unwrap(), b"novo");
        assert!(!part_path(&free).exists());
    }

    #[test]
    fn a_share_keeps_its_server() {
        let path = split_windows("\\\\srv\\perfis\\ana\\Desktop");
        assert_eq!(path, ["\\\\srv", "perfis", "ana", "Desktop"]);
        assert_eq!(ultra_path(&path, true), "\\\\srv\\perfis\\ana\\Desktop\\");
    }

    #[test]
    fn timestamp_is_the_utc_date_ultravnc_reads() {
        let time = UNIX_EPOCH + Duration::from_secs(1_796_860_800 + 14 * 3600 + 7 * 60);
        assert_eq!(ultra_timestamp(time), "12/10/2026 14:07");
        assert_eq!(ultra_timestamp(UNIX_EPOCH + Duration::from_secs(951_782_400)), "02/29/2000 00:00");
    }

    #[test]
    fn find_data_reads_unicode_and_ansi_names() {
        let mut data = vec![0u8; 44];
        data[0] = 0x10;
        data[32..36].copy_from_slice(&5u32.to_le_bytes());
        data[28..32].copy_from_slice(&1u32.to_le_bytes());
        let mut unicode = data.clone();
        for unit in "Área".encode_utf16().chain([0]) {
            unicode.extend_from_slice(&unit.to_le_bytes());
        }
        let parsed = parse_find_data(&unicode, true).unwrap();
        assert_eq!(parsed, RemoteEntry { name: "Área".into(), dir: true, size: (1 << 32) + 5 });
        let mut ansi = data;
        ansi.extend_from_slice(b"notas.txt");
        assert_eq!(parse_find_data(&ansi, false).unwrap().name, "notas.txt");
    }

    #[test]
    fn dots_and_drives_are_parsed() {
        let mut dots = vec![0u8; 44];
        dots.extend_from_slice(b"..\0");
        assert!(parse_find_data(&dots, false).is_none());
        let drives = parse_drives(b"C:l\0D:c\0");
        assert_eq!(drives.iter().map(|drive| drive.name.as_str()).collect::<Vec<_>>(), ["C:", "D:"]);
    }

    #[test]
    fn paths_follow_each_server() {
        let path = ["C:", "Users", "Ana"].map(String::from);
        assert_eq!(ultra_path(&path, true), "C:\\Users\\Ana\\");
        assert_eq!(ultra_path(&path[..1], true), "C:\\");
        assert_eq!(ultra_path(&path, false), "C:\\Users\\Ana");
        assert_eq!(tight_path(&path), "/C:/Users/Ana");
        assert_eq!(tight_path(&[]), "/");
        assert_eq!(split_windows("C:\\Users\\Ana\\Desktop\\"), ["C:", "Users", "Ana", "Desktop"]);
    }

    #[test]
    fn tight_list_reads_names_with_their_zero() {
        let mut data = 2u32.to_be_bytes().to_vec();
        for (size, flags, name) in [(0u64, 1u16, "Pasta"), (12, 0, "nota.txt")] {
            data.extend_from_slice(&size.to_be_bytes());
            data.extend_from_slice(&0u64.to_be_bytes());
            data.extend_from_slice(&flags.to_be_bytes());
            tight_utf8(&mut data, name);
        }
        let entries = parse_tight_list(&data).unwrap();
        assert_eq!(entries[0], RemoteEntry { name: "Pasta".into(), dir: true, size: 0 });
        assert_eq!(entries[1], RemoteEntry { name: "nota.txt".into(), dir: false, size: 12 });
        assert!(parse_tight_list(&data[..data.len() - 1]).is_err());
    }
}
