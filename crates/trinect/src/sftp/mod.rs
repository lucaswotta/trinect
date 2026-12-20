//! The SFTP column: a folder tree of the server, the transfer queue and the
//! files open in the local editor, all on the session's SSH connection.

mod edit;
mod tree;

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, SystemTime};

use eframe::egui;
use tokio::runtime::Handle;
use trinect_ssh::sftp::{self, Entry, EntryKind, Sftp, Stamp};
use trinect_ssh::transfer::{self, Direction, JobState, Request};
use trinect_ssh::{Link, Transfers};

pub use edit::open_with_system;
use edit::{Edit, EditState};
pub use tree::Sort;
use tree::{COLUMNS, Listing, Note, Owners, Row, Selection, chain};

use crate::catalog::SftpStart;
use crate::components;
use crate::i18n::t;
use crate::icons::{self, Icon};
use crate::{bar, menu, style, theme};

/// A remote path dragged out of the tree, for the terminal to paste.
pub struct RemotePath(pub String);

/// `path` as one shell word: unchanged when it has no special characters,
/// single-quoted otherwise. A control character goes as `\xNN` inside
/// `$'...'`: the line editor acts on a raw one, such as Ctrl+U or CR, before
/// the shell sees any quote.
pub fn shell_quote(path: &str) -> String {
    let plain =
        !path.is_empty() && path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+,:@%=".contains(c));
    if plain {
        return path.to_string();
    }
    if !path.chars().any(char::is_control) {
        return format!("'{}'", path.replace('\'', r"'\''"));
    }
    let mut quoted = String::from("$'");
    for c in path.chars() {
        match c {
            '\\' | '\'' => {
                quoted.push('\\');
                quoted.push(c);
            }
            c if c.is_control() => {
                for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                    quoted.push_str(&format!("\\x{byte:02x}"));
                }
            }
            c => quoted.push(c),
        }
    }
    quoted.push('\'');
    quoted
}

enum Reply {
    Home(String),
    Owners(Owners),
    /// The end of a file for "Ver".
    Viewed(Viewer),
    /// The folder of the terminal's shell, read from the server.
    GoTo(String),
    /// The shell of `tag` and its folder, or `None` when not found.
    ShellDir {
        tag: String,
        found: Result<Option<(u32, String)>, String>,
    },
    Listed(String, Result<Vec<Entry>, String>),
    /// What the path typed in the field is.
    Resolved(Entry),
    /// An operation ended; the listed folders are read again.
    Changed {
        refresh: Vec<String>,
        error: Option<String>,
    },
    /// Files to download, and the remote names that were renamed or
    /// skipped to stay inside the local folder.
    Enqueue(Vec<Request>, Vec<String>),
    /// Local files and folders picked to be sent to the remote folder.
    Upload(String, Vec<PathBuf>),
    /// Items to download and the local folder picked for them.
    DownloadTo(Vec<Entry>, PathBuf),
    EditReady(Edit),
    EditSent {
        remote: String,
        stamp: Stamp,
        local_modified: SystemTime,
        /// Rewritten in place, as the server refused a temporary file beside it.
        in_place: bool,
    },
    EditConflict(String),
    EditFailed(String, String),
    Failed(String),
}

enum Dialog {
    NewFolder {
        parent: String,
        name: String,
    },
    Rename {
        path: String,
        name: String,
    },
    Delete {
        entries: Vec<Entry>,
    },
    Permissions {
        path: String,
        mode: u32,
        octal: String,
        uid: String,
        gid: String,
        original: (u32, String, String),
    },
}

impl Dialog {
    /// Whether what was typed can be sent to the server.
    fn ready(&self) -> bool {
        match self {
            Dialog::NewFolder { name, .. } => valid_name(name),
            Dialog::Rename { path, name } => valid_name(name) && name.trim() != sftp::file_name(path),
            Dialog::Delete { .. } | Dialog::Permissions { .. } => true,
        }
    }
}

/// An error that a new channel may fix, such as the channel the server
/// closed, goes back to `task` to reopen it; the server's answer, such as
/// permission denied, stays on the row of the folder.
fn listed(
    path: String,
    entries: Result<Vec<Entry>, trinect_ssh::Error>,
) -> Result<Reply, trinect_ssh::Error> {
    match entries {
        Err(error) if error.is_retryable() => Err(error),
        entries => Ok(Reply::Listed(path, entries.map_err(|error| readable(&error)))),
    }
}

/// The error in the user's language, with the server's reason when it
/// refused.
fn readable(error: &trinect_ssh::Error) -> String {
    match error.sftp_refusal() {
        Some(refusal) => refused(refusal),
        None => crate::failure::ssh_error(error),
    }
}

fn refused(refusal: trinect_ssh::SftpRefusal) -> String {
    use trinect_ssh::SftpRefusal;
    match refusal {
        SftpRefusal::Missing => t!("sftp-error-missing"),
        SftpRefusal::Denied => t!("sftp-error-denied"),
        SftpRefusal::Unsupported => t!("sftp-error-unsupported"),
        SftpRefusal::Failure => t!("sftp-error-failure"),
    }
}

/// Why a transfer attempt failed, in the user's language.
fn problem(problem: &transfer::Problem) -> String {
    use transfer::Problem;
    match problem {
        Problem::Missing(path) => t!("sftp-job-missing", path = path.as_str()),
        Problem::Incomplete { done, total } => {
            t!("sftp-job-incomplete", done = done.to_string(), total = total.to_string())
        }
        Problem::LocalChanged { done, total } => {
            t!("sftp-job-local-changed", done = done.to_string(), total = total.to_string())
        }
        Problem::Refused(refusal) => refused(*refusal),
        Problem::Ssh(error) => crate::failure::ssh_error(error),
        Problem::Other(error) => error.clone(),
    }
}

/// A name the server takes for one item of a folder.
fn valid_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && !name.contains('/') && name != "." && name != ".."
}

/// `~` and `~/…` as the folder the session starts in.
fn expand_home(typed: &str, home: Option<&str>) -> String {
    match (typed.strip_prefix('~'), home) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
            format!("{}{rest}", home.trim_end_matches('/'))
        }
        _ => typed.to_string(),
    }
}

/// What the system's file window picks for an upload: it cannot offer
/// files and folders at once.
#[derive(Clone, Copy)]
enum Pick {
    Files,
    Folders,
}

/// The speed of a running transfer, measured about once a second.
struct Rate {
    at: f64,
    done: u64,
    per_second: f64,
}

/// What a row of the tree asks for, applied after the tree is drawn.
enum Action {
    /// Keeps the folder for the next sessions, through the app.
    PinStart(StartPin),
    Select(String),
    /// Ctrl+click: the item joins or leaves the selection.
    ToggleSelect(String),
    /// Shift+click: everything from the last item clicked to this one.
    Extend(String),
    ClearSelection,
    Toggle(String),
    /// "Abrir como raiz": the tree starts at the folder.
    Root(String),
    Sort(Sort),
    Edit(Entry),
    Download(Entry),
    /// "Baixar para…": the system asks for the folder first.
    DownloadTo(Vec<Entry>),
    /// The system asks which files or folders go to the remote folder.
    Upload(String, Pick),
    Dialog(Dialog),
    CopyPath(String),
    View(Entry),
    /// "Acompanhar log": a terminal tab runs the command.
    Follow(Entry),
    /// A file dragged out of the window: downloaded first, then handed to
    /// the system's drag.
    DragOut(Entry),
}

/// The file of `DragOut` being downloaded while the button stays down.
struct DragOut {
    remote: String,
    local: PathBuf,
    job: u64,
    /// The download failed: nothing is tried again until the button is
    /// let go.
    failed: bool,
}

/// A file shown read-only, as "Ver" reads it.
pub struct Viewer {
    path: String,
    text: String,
    /// The file was longer than [`VIEW_MAX_BYTES`]: only its end is shown.
    cut: bool,
    search: String,
}

type Cache = Arc<tokio::sync::Mutex<Option<Arc<Sftp>>>>;

pub struct SftpColumn {
    link: Arc<Link>,
    runtime: Handle,
    session: Cache,
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
    ctx: egui::Context,
    /// Where the tree starts, `/` until "Abrir como raiz".
    root: Option<String>,
    /// The folder of the path field, open in the tree.
    path: Option<String>,
    path_input: String,
    /// Keeps the items of the open folder whose names match.
    filter: String,
    owners: Owners,
    viewer: Option<Viewer>,
    /// For the terminal column to run in a new tab.
    terminal_command: Option<String>,
    sort: (Sort, bool),
    /// Size, modified, permissions and owner shown.
    columns: [bool; 4],
    dirs: HashMap<String, Listing>,
    expanded: HashSet<String>,
    selection: Selection,
    /// The rows of the tree, built again after anything they show changes.
    rows: Option<Arc<Vec<Row>>>,
    /// Holds the keyboard focus of the tree.
    tree_id: egui::Id,
    /// The cursor row is scrolled into view on the next frame.
    reveal: bool,
    /// The UI the tree was last drawn in, and how far it was scrolled.
    tree_parent: egui::Id,
    tree_offset: egui::Vec2,
    /// A window of the column closed: the keyboard goes back to the tree
    /// on the next frame, once the window no longer holds the focus.
    refocus: bool,
    /// The bar of several selected items was shown in the last frame.
    batch_shown: bool,
    /// The folder the session starts in, what `~` stands for.
    home: Option<String>,
    /// Listings asked for and not answered yet.
    pending: usize,
    /// Bytes and time of each running transfer when its speed was last
    /// measured, and that speed in bytes per second.
    rates: HashMap<u64, Rate>,
    /// What was typed over the tree to jump to a name, and when.
    typed: (String, f64),
    show_hidden: bool,
    follow_terminal: bool,
    /// The terminal directory last followed.
    followed: Option<String>,
    /// The environment tag of the active terminal's shell.
    shell_tag: Option<String>,
    /// The pid of that shell on the server, once found in `/proc`.
    shell_pid: Option<u32>,
    /// A read of its folder is under way.
    probing: bool,
    probed_at: Option<std::time::Instant>,
    /// The shell was not found in `/proc`: only OSC 7 follows it.
    no_proc: bool,
    dialog: Option<Dialog>,
    error: Option<String>,
    transfers: Transfers,
    download_dir: String,
    edit_dir: PathBuf,
    edits: Vec<Edit>,
    drag_out: Option<DragOut>,
    /// Uploads already seen done, whose folders were read again.
    uploaded: HashSet<u64>,
    /// The folder of the catalog the tree opens in, instead of the home.
    start: Option<SftpStart>,
    /// The group of the catalog connection, `""` for none; `None` for a
    /// session outside the catalog, which has nowhere to keep a start.
    catalog_group: Option<String>,
    /// A folder picked to open the next sessions in, for the app to save.
    start_pin: Option<StartPin>,
}

/// "Abrir aqui ao conectar": the folder kept for the connection, or for
/// its group (with the group's name).
#[derive(Debug, Clone, PartialEq)]
pub enum StartPin {
    Connection(SftpStart),
    Group(String, SftpStart),
}

impl SftpColumn {
    pub fn new(link: Arc<Link>, runtime: Handle, ctx: &egui::Context) -> Self {
        let (tx, rx) = channel();
        let repaint = ctx.clone();
        let transfers = Transfers::start(Arc::clone(&link), &runtime, move || repaint.request_repaint());
        let download_dir = download_dir();
        static SESSIONS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = SESSIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let edit_dir = edit::session_dir();
        let column = Self {
            link,
            runtime,
            session: Arc::new(tokio::sync::Mutex::new(None)),
            tx,
            rx,
            ctx: ctx.clone(),
            root: None,
            path: None,
            path_input: String::new(),
            filter: String::new(),
            owners: Owners::default(),
            viewer: None,
            terminal_command: None,
            sort: (Sort::Name, true),
            columns: [true, false, false, false],
            dirs: HashMap::new(),
            expanded: HashSet::new(),
            selection: Selection::default(),
            rows: None,
            tree_id: egui::Id::unique(("sftp-tree", number)),
            reveal: false,
            tree_parent: egui::Id::NULL,
            tree_offset: egui::Vec2::ZERO,
            refocus: false,
            batch_shown: false,
            home: None,
            pending: 0,
            rates: HashMap::new(),
            typed: (String::new(), 0.0),
            show_hidden: false,
            follow_terminal: true,
            followed: None,
            shell_tag: None,
            shell_pid: None,
            probing: false,
            probed_at: None,
            no_proc: false,
            dialog: None,
            error: None,
            transfers,
            download_dir: download_dir.display().to_string(),
            edit_dir,
            edits: Vec::new(),
            drag_out: None,
            uploaded: HashSet::new(),
            start: None,
            catalog_group: None,
            start_pin: None,
        };
        column.open_home();
        column
    }

    fn open_home(&self) {
        self.task(Reply::Failed, |sftp| async move { Ok(Reply::Home(sftp.canonicalize(".").await?)) });
        // A server that does not let them be read keeps the numbers.
        self.task(
            |_| Reply::Owners(Owners::default()),
            |sftp| async move {
                let passwd = sftp.read_file("/etc/passwd").await.unwrap_or_default();
                let group = sftp.read_file("/etc/group").await.unwrap_or_default();
                let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
                Ok(Reply::Owners(Owners::parse(&text(&passwd), &text(&group))))
            },
        );
    }

    /// Runs `work` on the session's SFTP channel in the background. A stale
    /// channel (the connection was replaced) is reopened and `work` runs
    /// once more.
    fn task<F, Fut>(&self, fallback: impl FnOnce(String) -> Reply + Send + 'static, work: F)
    where
        F: Fn(Arc<Sftp>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Reply, trinect_ssh::Error>> + Send,
    {
        let (link, cache, tx, ctx) =
            (Arc::clone(&self.link), Arc::clone(&self.session), self.tx.clone(), self.ctx.clone());
        self.runtime.spawn(async move {
            let result = async {
                let mut cached = cache.lock().await;
                let reused = cached.is_some();
                let sftp = match cached.as_ref() {
                    Some(sftp) => Arc::clone(sftp),
                    None => Arc::new(link.connection().await?.sftp().await?),
                };
                *cached = Some(Arc::clone(&sftp));
                drop(cached);
                match work(sftp).await {
                    Err(error) if error.is_retryable() => {
                        *cache.lock().await = None;
                        if !reused {
                            return Err(error);
                        }
                        let sftp = Arc::new(link.connection().await?.sftp().await?);
                        *cache.lock().await = Some(Arc::clone(&sftp));
                        work(sftp).await
                    }
                    other => other,
                }
            }
            .await;
            let _ = tx.send(result.unwrap_or_else(|error| fallback(readable(&error))));
            ctx.request_repaint();
        });
    }

    fn load(&mut self, path: &str) {
        // A folder already shown keeps its items until the new ones arrive.
        if !matches!(self.dirs.get(path), Some(Listing::Loaded(_))) {
            self.dirs.insert(path.to_string(), Listing::Loading);
        }
        self.rows = None;
        self.pending += 1;
        let path = path.to_string();
        let failed = path.clone();
        self.task(
            move |error| Reply::Listed(failed, Err(error)),
            move |sftp| {
                let path = path.clone();
                async move { listed(path.clone(), sftp.list(&path).await) }
            },
        );
    }

    /// The tree starts at `path`, open there.
    fn set_root(&mut self, path: String) {
        self.expanded.clear();
        self.dirs.clear();
        self.load(&path);
        self.root = Some(path.clone());
        self.go(path);
    }

    /// Opens `path` in the tree, with each folder above it, and shows it in
    /// the path field, as `fsGo` of the mockup. A folder outside the root
    /// takes the tree back to `/`.
    fn go(&mut self, path: String) {
        let root = self.root.clone().unwrap_or_else(|| "/".into());
        if path != root && chain(&root, &path).is_empty() {
            self.expanded.clear();
            self.dirs.clear();
            self.root = Some("/".into());
            self.load("/");
            return self.go(path);
        }
        if !self.dirs.contains_key(&root) {
            self.load(&root);
        }
        for folder in chain(&root, &path) {
            self.expanded.insert(folder.clone());
            if !matches!(self.dirs.get(&folder), Some(Listing::Loaded(_))) {
                self.load(&folder);
            }
        }
        self.path_input = path.clone();
        self.selection.focus(&path);
        self.reveal = true;
        self.rows = None;
        self.path = Some(path);
    }

    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Reads the open folders again, keeping what is expanded.
    pub fn refresh(&mut self) {
        if self.root.is_none() {
            // The session never opened: try from the start.
            self.error = None;
            return self.open_home();
        }
        let open: Vec<String> = self.root.iter().cloned().chain(self.expanded.iter().cloned()).collect();
        for path in open {
            self.load(&path);
        }
    }

    /// Follows the terminal's directory: as its shell reports it (OSC 7),
    /// or else as the server's `/proc` shows it.
    pub fn follow(&mut self, cwd: Option<String>) {
        if !self.follow_terminal {
            return;
        }
        match cwd {
            Some(cwd) => self.followed_to(cwd),
            None => self.probe_terminal_dir(),
        }
    }

    fn followed_to(&mut self, cwd: String) {
        if self.follow_terminal && self.followed.as_ref() != Some(&cwd) {
            self.followed = Some(cwd.clone());
            if self.path.as_ref() != Some(&cwd) {
                self.go(cwd);
            }
        }
    }

    /// Reads the folder of a shell that does not report OSC 7, as Debian's
    /// bash, every [`FOLLOW_PROBE`]: by its pid once it is known, so the
    /// processes of the server are not all read each time.
    fn probe_terminal_dir(&mut self) {
        let Some(tag) = self.shell_tag.clone() else { return };
        if self.no_proc || self.probing {
            return;
        }
        if let Some(at) = self.probed_at
            && at.elapsed() < FOLLOW_PROBE
        {
            self.ctx.request_repaint_after(FOLLOW_PROBE - at.elapsed());
            return;
        }
        self.probing = true;
        self.probed_at = Some(std::time::Instant::now());
        let command = match self.shell_pid {
            Some(pid) => pid_cwd_command(pid),
            None => shell_cwd_command(&tag),
        };
        let (link, tx, ctx) = (Arc::clone(&self.link), self.tx.clone(), self.ctx.clone());
        self.runtime.spawn(async move {
            let result = async { link.connection().await?.exec(&command, None).await }.await;
            let found = result
                .map(|exec| shell_cwd(&String::from_utf8_lossy(&exec.output)))
                .map_err(|error| readable(&error));
            let _ = tx.send(Reply::ShellDir { tag, found });
            ctx.request_repaint();
        });
    }

    /// Sets the shell [`SftpColumn::follow`] reads, the active terminal
    /// tab's.
    pub fn set_shell_tag(&mut self, tag: Option<String>) {
        if self.shell_tag != tag {
            self.shell_pid = None;
            self.no_proc = false;
            self.probed_at = None;
        }
        self.shell_tag = tag;
    }

    /// Takes replies and sends edited files back; runs every frame, also
    /// while the column is minimized.
    pub fn poll(&mut self) {
        while let Ok(reply) = self.rx.try_recv() {
            self.reply(reply);
        }
        let saved: Vec<(usize, SystemTime)> = self
            .edits
            .iter()
            .enumerate()
            .filter_map(|(index, edit)| edit.saved().map(|time| (index, time)))
            .collect();
        for (index, time) in saved {
            self.send_edit(index, time, true);
        }
        if !self.edits.is_empty() {
            self.ctx.request_repaint_after(Duration::from_secs(1));
        }
        self.refresh_uploaded();
        self.conflict_ui();
    }

    /// The transfers still under way, as "download de app.log", which a
    /// disconnect would interrupt, and the parts that stopped ones leave
    /// behind until they are taken off the list.
    pub fn busy(&self) -> Vec<String> {
        let jobs = self.transfers.jobs();
        let running = jobs
            .iter()
            .filter(|job| {
                matches!(job.state, JobState::Waiting | JobState::Running | JobState::Retrying { .. })
            })
            .map(|job| match job.request.direction {
                Direction::Download => t!("sftp-busy-download", name = job.request.name()),
                Direction::Upload => t!("sftp-busy-upload", name = job.request.name()),
            });
        let parts = jobs.iter().filter_map(|job| {
            let part = job.left_part()?.to_string();
            Some(match job.request.direction {
                Direction::Download => t!("sftp-busy-part-local", path = part),
                Direction::Upload => t!("sftp-busy-part-remote", path = part),
            })
        });
        // Saves in the editor stop going to the server with the session.
        let edits = self.edits.iter().map(|edit| {
            t!("sftp-busy-edit", name = sftp::file_name(&edit.remote), dir = self.download_dir.as_str())
        });
        running.chain(parts).chain(edits).collect()
    }

    /// Reads again the shown folders that a finished upload went into.
    fn refresh_uploaded(&mut self) {
        let mut stale = HashSet::new();
        for job in self.transfers.jobs() {
            if job.state == JobState::Done
                && job.request.direction == Direction::Upload
                && self.uploaded.insert(job.id)
            {
                let shown = self.dirs.keys().filter(|dir| {
                    let prefix = if dir.ends_with('/') { dir.to_string() } else { format!("{dir}/") };
                    job.request.remote.starts_with(&prefix)
                });
                stale.extend(shown.cloned());
            }
        }
        for dir in stale {
            self.load(&dir);
        }
    }

    /// Asks what to do with a save whose remote file changed meanwhile;
    /// shown even with the column minimized.
    fn conflict_ui(&mut self) {
        let Some(index) = self.edits.iter().position(|edit| edit.state == EditState::Conflict) else {
            return;
        };
        let remote = self.edits[index].remote.clone();
        let mut answer = None;
        let ctx = self.ctx.clone();
        components::modal(&ctx, egui::Id::unique("sftp-edit-conflict")).show(&ctx, |ui| {
            ui.set_width(style::DIALOG_M);
            ui.heading(t!("sftp-conflict-title"));
            ui.label(t!("sftp-conflict-body", remote = remote.as_str()));
            ui.add_space(style::SPACE_2);
            ui.horizontal(|ui| {
                if ui.add(components::button(t!("sftp-conflict-send-mine"))).clicked() {
                    answer = Some(true);
                }
                if ui
                    .add(components::button(t!("sftp-conflict-keep-server")))
                    .on_hover_text(t!("sftp-conflict-keep-server-hint"))
                    .clicked()
                {
                    answer = Some(false);
                }
            });
        });
        match answer {
            Some(true) => {
                let time = std::fs::metadata(&self.edits[index].local)
                    .and_then(|metadata| metadata.modified())
                    .unwrap_or_else(|_| SystemTime::now());
                self.send_edit(index, time, false);
            }
            Some(false) => {
                self.edits.remove(index);
            }
            None => {}
        }
    }

    fn reply(&mut self, reply: Reply) {
        self.rows = None;
        match reply {
            Reply::Owners(owners) => self.owners = owners,
            Reply::Viewed(viewer) => self.viewer = Some(viewer),
            Reply::GoTo(path) => self.go(path),
            Reply::ShellDir { tag, found } => {
                self.probing = false;
                if self.shell_tag.as_ref() == Some(&tag) {
                    match found {
                        Ok(Some((pid, cwd))) => {
                            self.shell_pid = Some(pid);
                            self.followed_to(cwd);
                        }
                        // The shell ended: the next probe looks for it again.
                        Ok(None) if self.shell_pid.take().is_some() => {}
                        // A server without `/proc`, or that did not pass the
                        // tag on (`AcceptEnv`): only OSC 7 is left.
                        Ok(None) => self.no_proc = true,
                        // The connection is down: tried again later.
                        Err(error) => log::debug!("terminal folder: {error}"),
                    }
                }
            }
            Reply::Home(path) => {
                self.home = Some(path.clone());
                if self.root.is_none() {
                    self.root = Some("/".into());
                    match self.start.clone() {
                        Some(start) => self.go(start.dir),
                        None => self.go(path),
                    }
                }
            }
            Reply::Resolved(entry) => {
                if entry.kind == EntryKind::Dir {
                    self.go(entry.path);
                } else {
                    // A file: its folder opens with the file selected.
                    self.go(sftp::parent(&entry.path));
                    self.selection.only(&entry.path);
                }
            }
            Reply::Listed(path, result) => {
                self.pending = self.pending.saturating_sub(1);
                if self.dirs.contains_key(&path) {
                    let listing = match result {
                        Ok(entries) => Listing::Loaded(entries),
                        Err(error) => Listing::Failed(error),
                    };
                    self.dirs.insert(path, listing);
                }
            }
            Reply::Changed { refresh, error } => {
                self.error = error;
                for path in refresh {
                    if self.dirs.contains_key(&path) {
                        self.load(&path);
                    }
                }
            }
            Reply::Upload(dir, paths) => self.upload(&dir, &paths),
            Reply::DownloadTo(entries, folder) => {
                for entry in entries {
                    self.download(entry, &folder);
                }
            }
            Reply::Enqueue(requests, unsafe_names) => {
                for request in requests {
                    self.transfers.push(request);
                }
                if !unsafe_names.is_empty() {
                    self.error = Some(t!("sftp-unsafe-names", names = unsafe_names.join(", ")));
                }
            }
            Reply::EditReady(edit) => {
                self.error = edit::open_for_editing(&edit.local).err();
                self.edits.push(edit);
            }
            Reply::EditSent { remote, stamp, local_modified, in_place } => {
                if in_place {
                    self.error = Some(t!("sftp-edit-in-place", remote = remote.as_str()));
                }
                if let Some(edit) = self.edits.iter_mut().find(|edit| edit.remote == remote) {
                    edit.remote_stamp = stamp;
                    edit.local_modified = Some(local_modified);
                    edit.state = EditState::Watching;
                }
                let parent = sftp::parent(&remote);
                if self.dirs.contains_key(&parent) {
                    self.load(&parent);
                }
            }
            Reply::EditConflict(remote) => {
                if let Some(edit) = self.edits.iter_mut().find(|edit| edit.remote == remote) {
                    edit.state = EditState::Conflict;
                }
            }
            Reply::EditFailed(remote, error) => {
                if let Some(edit) = self.edits.iter_mut().find(|edit| edit.remote == remote) {
                    edit.state = EditState::Failed(error);
                }
            }
            Reply::Failed(error) => self.error = Some(error),
        }
    }

    /// Changes on the server, then reads `refresh` again; `what` names the
    /// change in the message of a failure.
    fn change<F, Fut>(&self, what: String, refresh: Vec<String>, work: F)
    where
        F: Fn(Arc<Sftp>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), trinect_ssh::Error>> + Send,
    {
        let failed = refresh.clone();
        let done = refresh.clone();
        let label = what.clone();
        self.task(
            move |error| Reply::Changed { refresh: failed, error: Some(format!("{label}: {error}")) },
            move |sftp| {
                let (done, what) = (done.clone(), what.clone());
                let step = work(sftp);
                async move {
                    let error = step.await.err().map(|error| format!("{what}: {}", readable(&error)));
                    Ok(Reply::Changed { refresh: done, error })
                }
            },
        );
    }

    fn open_in_editor(&self, entry: Entry) {
        let edit_dir = self.edit_dir.clone();
        let remote = entry.path.clone();
        self.task(
            move |error| {
                Reply::Failed(t!(
                    "sftp-open-remote-failed",
                    remote = remote.as_str(),
                    error = error.to_string()
                ))
            },
            move |sftp| {
                let (edit_dir, entry) = (edit_dir.clone(), entry.clone());
                async move {
                    let contents = sftp.read_file(&entry.path).await?;
                    let stamp = sftp.stamp(&entry.path).await?.unwrap_or(Stamp { size: 0, modified: None });
                    let local = edit::local_copy(&edit_dir, &entry.name, &contents)?;
                    Ok(Reply::EditReady(Edit::new(entry.path.clone(), local, stamp)))
                }
            },
        );
    }

    /// Sends the local copy back; with `check`, only if the remote file is
    /// as it was when last read or written.
    fn send_edit(&mut self, index: usize, local_modified: SystemTime, check: bool) {
        let edit = &mut self.edits[index];
        edit.state = EditState::Sending;
        let (remote, local, expected) = (edit.remote.clone(), edit.local.clone(), edit.remote_stamp);
        let failed = remote.clone();
        self.task(
            move |error| Reply::EditFailed(failed, error),
            move |sftp| {
                let (remote, local) = (remote.clone(), local.clone());
                async move {
                    if check && sftp.stamp(&remote).await? != Some(expected) {
                        return Ok(Reply::EditConflict(remote));
                    }
                    let contents = std::fs::read(&local)?;
                    let in_place = !sftp.write_file(&remote, &contents).await?;
                    let stamp = sftp.stamp(&remote).await?.unwrap_or(Stamp { size: 0, modified: None });
                    Ok(Reply::EditSent { remote, stamp, local_modified, in_place })
                }
            },
        );
    }

    /// Asks the system which files, or which folders, to send to `dir`.
    fn pick_upload(&self, dir: String, pick: Pick) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        let title = t!("sftp-upload-to", dir = dir.as_str());
        self.runtime.spawn(async move {
            let dialog = rfd::AsyncFileDialog::new().set_title(title);
            let picked = match pick {
                Pick::Files => dialog.pick_files().await,
                Pick::Folders => dialog.pick_folders().await,
            };
            if let Some(picked) = picked {
                let paths = picked.iter().map(|file| file.path().to_path_buf()).collect();
                let _ = tx.send(Reply::Upload(dir, paths));
                ctx.request_repaint();
            }
        });
    }

    /// Asks the system for the folder `entries` are downloaded to.
    fn pick_download(&self, entries: Vec<Entry>) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        let dialog = rfd::AsyncFileDialog::new()
            .set_title(t!("sftp-download-to-title"))
            .set_directory(&self.download_dir);
        self.runtime.spawn(async move {
            if let Some(folder) = dialog.pick_folder().await {
                let _ = tx.send(Reply::DownloadTo(entries, folder.path().to_path_buf()));
                ctx.request_repaint();
            }
        });
    }

    /// Queues `entry`, with what is in it when a folder, to be copied
    /// into the local `dir`.
    fn download(&mut self, entry: Entry, dir: &Path) {
        let name = safe_local_name(&entry.name);
        if name.as_deref() != Some(entry.name.as_str()) {
            self.error = Some(t!("sftp-unsafe-names", names = entry.path.as_str()));
        }
        let Some(name) = name else { return };
        // A download still to finish owns its path though nothing is on
        // the disk yet; `rename` at its end would replace the other file.
        let queued: Vec<PathBuf> = self
            .transfers
            .jobs()
            .into_iter()
            .filter(|job| job.request.direction == Direction::Download && job.state != JobState::Done)
            .map(|job| job.request.local)
            .collect();
        let target = unique_local(dir, &name, &queued);
        if entry.kind != EntryKind::Dir {
            self.transfers.push(Request {
                direction: Direction::Download,
                local: target,
                remote: entry.path,
            });
            return;
        }
        // Made before the listing, which runs apart: a second folder of the
        // same name downloaded meanwhile then finds it taken.
        if let Err(error) = std::fs::create_dir_all(&target) {
            let path = target.display().to_string();
            self.error =
                Some(t!("sftp-create-local-failed", path = path.as_str(), error = error.to_string()));
            return;
        }
        let path = entry.path.clone();
        self.task(
            move |error| {
                Reply::Failed(t!("sftp-read-failed", path = path.as_str(), error = error.to_string()))
            },
            move |sftp| {
                let (root, target) = (entry.path.clone(), target.clone());
                async move {
                    let mut requests = Vec::new();
                    let mut unsafe_names = Vec::new();
                    let mut folders = vec![(root, target)];
                    while let Some((remote, local)) = folders.pop() {
                        let listing = sftp.list(&remote).await?;
                        let targets = listing_targets(&local, listing.iter().map(|item| item.name.as_str()));
                        for (item, target) in listing.into_iter().zip(targets) {
                            let Some((name, local)) = target else {
                                unsafe_names.push(item.path);
                                continue;
                            };
                            if name != item.name {
                                unsafe_names.push(item.path.clone());
                            }
                            match item.kind {
                                // A link to a folder is not followed, so a
                                // loop of links cannot run forever.
                                EntryKind::Dir if !item.symlink => folders.push((item.path, local)),
                                EntryKind::File => requests.push(Request {
                                    direction: Direction::Download,
                                    local,
                                    remote: item.path,
                                }),
                                _ => {}
                            }
                        }
                    }
                    Ok(Reply::Enqueue(requests, unsafe_names))
                }
            },
        );
    }

    /// Goes to the folder of the terminal's shell as Linux shows it in
    /// `/proc`, for a shell that does not report OSC 7, as Debian's bash.
    fn go_to_terminal_dir(&self, tag: String) {
        let (link, tx, ctx) = (Arc::clone(&self.link), self.tx.clone(), self.ctx.clone());
        self.runtime.spawn(async move {
            let result = async { link.connection().await?.exec(&shell_cwd_command(&tag), None).await }.await;
            let reply = match result {
                Ok(exec) => match shell_cwd(&String::from_utf8_lossy(&exec.output)) {
                    Some((_, path)) => Reply::GoTo(path),
                    None => Reply::Failed(t!("sftp-terminal-dir-unknown")),
                },
                Err(error) => Reply::Failed(t!("sftp-terminal-dir-unknown-error", error = readable(&error))),
            };
            let _ = tx.send(reply);
            ctx.request_repaint();
        });
    }

    /// The command "Acompanhar log" asked for, taken once.
    /// Opens the tree in `start` of the catalog connection in `group`
    /// (`None` outside the catalog). The terminal is not followed then:
    /// its shell starts in the home folder and would take the tree there.
    pub fn set_start(&mut self, start: Option<SftpStart>, group: Option<String>) {
        if let Some(start) = &start {
            self.follow_terminal = false;
            self.sort = (start.sort, start.ascending);
            if let Some(column) = COLUMNS.iter().position(|sort| *sort == start.sort) {
                self.columns[column] = true;
            }
        }
        self.start = start;
        self.catalog_group = group;
    }

    /// A folder picked to open the next sessions in.
    pub fn take_start_pin(&mut self) -> Option<StartPin> {
        self.start_pin.take()
    }

    pub fn take_terminal_command(&mut self) -> Option<String> {
        self.terminal_command.take()
    }

    /// The session was opened without the SSH terminal to run it in.
    pub fn no_terminal(&mut self) {
        self.error = Some(t!("sftp-follow-no-terminal"));
    }

    /// Reads the end of `entry` for "Ver"; a `.gz` is unpacked on the
    /// server, which has `gzip` where it rotates logs.
    fn view(&self, entry: Entry) {
        let failed = entry.path.clone();
        if is_gzip(&entry.path) {
            let (link, tx, ctx) = (Arc::clone(&self.link), self.tx.clone(), self.ctx.clone());
            let quoted = shell_quote(&entry.path);
            let command = format!("gzip -dc -- {quoted} | tail -c {VIEW_MAX_BYTES}"); // shell
            self.runtime.spawn(async move {
                let result = async { link.connection().await?.exec(&command, None).await }.await;
                let reply = match result {
                    Ok(exec) => {
                        let cut = exec.output.len() as u64 >= VIEW_MAX_BYTES;
                        Reply::Viewed(Viewer::new(entry.path, &exec.output, cut))
                    }
                    Err(error) => Reply::Failed(t!(
                        "sftp-read-failed",
                        path = failed.as_str(),
                        error = readable(&error)
                    )),
                };
                let _ = tx.send(reply);
                ctx.request_repaint();
            });
            return;
        }
        self.task(
            move |error| Reply::Failed(t!("sftp-read-failed", path = failed.as_str(), error = error)),
            move |sftp| {
                let path = entry.path.clone();
                async move {
                    use tokio::io::AsyncReadExt;
                    let size = sftp.stamp(&path).await?.map_or(0, |stamp| stamp.size);
                    let start = size.saturating_sub(VIEW_MAX_BYTES);
                    let mut bytes = Vec::new();
                    // A log still being written stops at the size read here.
                    sftp.open_read(&path, start)
                        .await?
                        .take(size - start)
                        .read_to_end(&mut bytes)
                        .await
                        .map_err(trinect_ssh::Error::from)?;
                    Ok(Reply::Viewed(Viewer::new(path, &bytes, start > 0)))
                }
            },
        );
    }

    /// The window of "Ver": the text, read-only, and a field that keeps
    /// the lines with what is typed.
    fn viewer_ui(&mut self, ctx: &egui::Context) {
        let Some(viewer) = &mut self.viewer else { return };
        let mut close = false;
        let size = egui::vec2(style::DIALOG_L, ctx.content_rect().height());
        components::dialog_fixed(ctx, egui::Id::unique("sftp-viewer"), size, |ui| {
            close |= components::dialog_header(
                ui,
                Icon::Eye,
                sftp::file_name(&viewer.path),
                Some(&viewer.path),
                true,
            );
            components::dialog_body(ui, |ui| {
                if viewer.cut {
                    components::note(ui, &t!("sftp-view-cut", size = human_size(VIEW_MAX_BYTES)));
                }
                components::field(
                    ui,
                    egui::TextEdit::singleline(&mut viewer.search)
                        .desired_width(f32::INFINITY)
                        .hint_text(t!("sftp-view-search")),
                    None,
                );
                ui.add_space(style::SPACE_2);
                let shown = viewer.matching();
                egui::ScrollArea::both().auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut shown.as_str())
                            .font(style::monospace(style::TEXT_MONO))
                            .desired_width(f32::INFINITY),
                    );
                });
            });
        });
        if close || ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.viewer = None;
        }
    }

    /// Queues local files and folders to be sent into the remote `dir`.
    fn upload(&mut self, dir: &str, paths: &[PathBuf]) {
        let mut failures = Vec::new();
        for path in paths {
            match upload_requests(path, dir) {
                Ok(requests) => {
                    for request in requests {
                        self.transfers.push(request);
                    }
                }
                Err(error) => failures.push(format!("{}: {error}", path.display())),
            }
        }
        self.error = (!failures.is_empty()).then(|| failures.join("; "));
    }

    /// Sends `paths` to the folder new files go to, as a drop on the column
    /// does.
    pub fn upload_here(&mut self, paths: &[PathBuf]) {
        if let Some(dir) = self.target_dir() {
            self.upload(&dir, paths);
        }
    }

    /// The folder new files go to: the selected one, or the selected file's
    /// folder, or the root; `None` until the column has listed a folder.
    pub fn target_dir(&self) -> Option<String> {
        match self.selection.cursor().and_then(|path| self.find(path)) {
            Some(entry) if entry.kind == EntryKind::Dir => Some(entry.path.clone()),
            Some(entry) => Some(sftp::parent(&entry.path)),
            None => self.path.clone().or_else(|| self.root.clone()),
        }
    }

    /// The rows of the tree, top to bottom.
    fn tree_rows(&mut self) -> Arc<Vec<Row>> {
        if let Some(rows) = &self.rows {
            return Arc::clone(rows);
        }
        let filter = self.path.as_deref().filter(|_| !self.filter.trim().is_empty());
        let view = tree::View {
            expanded: &self.expanded,
            sort: self.sort,
            show_hidden: self.show_hidden,
            filter: filter.map(|open| (open, self.filter.as_str())),
        };
        let rows = Arc::new(match &self.root {
            Some(root) => tree::flatten(root, &self.dirs, &view),
            None => Vec::new(),
        });
        // An item the tree no longer shows (hidden, collapsed, removed)
        // leaves the selection; one in a folder still loading stays.
        let shown: HashSet<&str> = rows.iter().filter_map(Row::path).collect();
        let dirs = &self.dirs;
        self.selection.retain(|path| {
            shown.contains(path) || !matches!(dirs.get(&sftp::parent(path)), Some(Listing::Loaded(_)))
        });
        self.rows = Some(Arc::clone(&rows));
        rows
    }

    fn find(&self, path: &str) -> Option<&Entry> {
        match self.dirs.get(&sftp::parent(path))? {
            Listing::Loaded(entries) => entries.iter().find(|entry| entry.path == path),
            _ => None,
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        let column = ui.max_rect();
        let theme = theme::current(ui.ctx());
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::Frame::NONE
            .inner_margin(egui::Margin::same(style::SPACE_2 as i8))
            .show(ui, |ui| self.path_bar(ui));
        let mut actions = Vec::new();
        if let Some(root) = self.root.clone().filter(|root| root != "/") {
            self.root_bar(ui, &root, &mut actions);
        }
        if let Some(error) = self.error.clone() {
            ui.horizontal(|ui| {
                ui.add_space(style::SPACE_2);
                if bar::button(ui, Icon::X, None, false, &t!("sftp-dismiss-error")).clicked() {
                    self.error = None;
                }
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(error).color(theme.danger.color32()).size(style::TEXT_CAPTION),
                    )
                    .wrap(),
                );
            });
        }
        let transfers_max = transfers_max_height(ui.available_height());
        egui::Panel::bottom("sftp-transfers")
            .resizable(true)
            .frame(egui::Frame::NONE.fill(theme.panel.color32()))
            .default_size(style::TRANSFERS_PANEL.min(transfers_max))
            .size_range(style::COLUMN_BAR_HEIGHT.min(transfers_max)..=transfers_max)
            .show(ui, |ui| self.transfers_ui(ui));
        let shown: Vec<Sort> =
            COLUMNS.iter().zip(self.columns).filter(|(_, on)| *on).map(|(sort, _)| *sort).collect();
        let rows = self.tree_rows();
        let batch = self.selection.len() > 1;
        // The bar takes room from the tree: keep the cursor row in view.
        self.reveal |= std::mem::replace(&mut self.batch_shown, batch) != batch;
        if batch {
            egui::Panel::bottom("sftp-batch")
                .resizable(false)
                .frame(egui::Frame::NONE.fill(theme.selection.color32()))
                .show(ui, |ui| self.batch_bar(ui, &rows, &mut actions));
        }
        self.header(ui, &shown, &mut actions);
        // Under the rows, so a click on the empty part of the tree lands here.
        let area = ui.interact(ui.available_rect_before_wrap(), self.tree_id, egui::Sense::click());
        if area.clicked() {
            area.request_focus();
            actions.push(Action::ClearSelection);
        }
        if std::mem::take(&mut self.refocus) {
            area.request_focus();
        }
        let focused = area.has_focus();
        if focused {
            let filter = egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
                tab: false,
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(self.tree_id, filter));
        }
        let page = (ui.available_height() / TREE_ROW).floor().max(2.0) as isize - 1;
        let reveal = self
            .reveal
            .then(|| self.selection.cursor().and_then(|path| tree::position(&rows, path)))
            .flatten();
        // A row still to come (a new folder, a typed path) is shown once
        // its listing arrives.
        self.reveal &= reveal.is_none() && self.pending > 0;
        if self.root.is_none() {
            ui.add_space(style::SPACE_2);
            ui.horizontal(|ui| {
                ui.add_space(style::SPACE_2);
                ui.weak(t!("sftp-opening"));
            });
        } else {
            // Maximizing the column draws it in another panel, whose scroll
            // area would start at the top: the offset goes with the tree.
            let mut area = egui::ScrollArea::both().auto_shrink(false);
            if std::mem::replace(&mut self.tree_parent, ui.scope_id()) != ui.scope_id() {
                area = area.scroll_offset(self.tree_offset);
            }
            let scrolled = area.show_rows(ui, TREE_ROW, rows.len(), |ui, range| {
                if let Some(index) = reveal {
                    let top = ui.max_rect().top() + (index as f32 - range.start as f32) * TREE_ROW;
                    let row = egui::Rect::from_min_size(
                        egui::pos2(ui.clip_rect().left(), top),
                        egui::vec2(1.0, TREE_ROW),
                    );
                    ui.scroll_to_rect(row, None);
                }
                for row in &rows[range] {
                    self.row(ui, row, &shown, focused, &mut actions);
                }
            });
            self.tree_offset = scrolled.state.clamped_offset();
        }
        if focused && self.dialog.is_none() {
            self.keys(ui, &rows, page, &mut actions);
        }
        for action in actions {
            self.apply(ui.ctx(), action);
        }
        self.files_from_system(ui, column);
        self.poll_drag_out(ui.ctx());
        self.dialog_ui(ui.ctx());
        self.viewer_ui(ui.ctx());
    }

    /// `.root-bar`: the tree starts elsewhere than `/`, with the way back.
    fn root_bar(&self, ui: &mut egui::Ui, root: &str, actions: &mut Vec<Action>) {
        let theme = theme::current(ui.ctx());
        ui.horizontal(|ui| {
            ui.set_height(bar::SQUARE);
            ui.add_space(style::SPACE_2);
            ui.spacing_mut().item_spacing.x = 6.0;
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(bar::ICON), egui::Sense::hover());
            icons::paint(ui.painter(), rect, Icon::Folder, theme.text_weak.color32());
            ui.label(
                egui::RichText::new(t!("sftp-root"))
                    .size(style::TEXT_CAPTION)
                    .color(theme.text_weak.color32()),
            );
            ui.label(
                egui::RichText::new(root).monospace().size(style::TEXT_CAPTION).color(theme.text.color32()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(style::SPACE_2);
                if bar::button_text(ui, &t!("sftp-root-back"), "").clicked() {
                    actions.push(Action::Root("/".into()));
                }
            });
        });
    }

    /// The tools of the SFTP column bar, right to left as in `sftpCol` of
    /// the mockup: up, refresh, upload and the menu.
    pub fn toolbar(&mut self, ui: &mut egui::Ui) {
        let more = bar::button(ui, Icon::More, None, false, &t!("sftp-more"));
        egui::Popup::menu(&more).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            let dir = self.target_dir();
            let base =
                dir.as_deref().map(|dir| sftp::file_name(dir).to_string()).filter(|name| !name.is_empty());
            let label = t!("sftp-new-folder-in", dir = base.unwrap_or_else(|| "/".into()));
            if menu::item(ui, &label, menu::Item::new(Icon::Plus).enabled(dir.is_some())).clicked()
                && let Some(dir) = dir.clone()
            {
                self.dialog = Some(Dialog::NewFolder { parent: dir, name: String::new() });
            }
            if menu::item(
                ui,
                &t!("sftp-menu-upload-folder"),
                menu::Item::new(Icon::Upload).enabled(dir.is_some()),
            )
            .clicked()
                && let Some(dir) = dir
            {
                self.pick_upload(dir, Pick::Folders);
            }
            if menu::item(ui, &t!("sftp-go-home"), menu::Item::new(Icon::Home).enabled(self.home.is_some()))
                .clicked()
                && let Some(home) = self.home.clone()
            {
                self.follow_terminal = false;
                self.go(home);
            }
            menu::separator(ui);
            if menu::check(ui, &t!("sftp-hidden-hint"), self.show_hidden).clicked() {
                self.show_hidden = !self.show_hidden;
                self.rows = None;
            }
            let can_follow = self.followed.is_some()
                || !self.follow_terminal
                || (self.shell_tag.is_some() && !self.no_proc);
            let follow = ui
                .add_enabled_ui(can_follow, |ui| {
                    menu::check(ui, &t!("sftp-follow-hint"), self.follow_terminal)
                })
                .inner
                .on_disabled_hover_text(t!("sftp-follow-unavailable"));
            if follow.clicked() {
                self.follow_terminal = !self.follow_terminal;
                // Picks up the terminal's directory on the next frame.
                self.followed = None;
                self.probed_at = None;
            }
            let item = menu::Item::new(Icon::Terminal).enabled(self.shell_tag.is_some());
            if menu::item(ui, &t!("sftp-go-terminal-dir"), item)
                .on_hover_text(t!("sftp-go-terminal-dir-hint"))
                .clicked()
                && let Some(tag) = self.shell_tag.clone()
            {
                self.go_to_terminal_dir(tag);
            }
            menu::head(ui, None, &t!("sftp-columns"));
            for (index, sort) in COLUMNS.iter().enumerate() {
                if menu::check(ui, &sort.title(), self.columns[index]).clicked() {
                    self.columns[index] = !self.columns[index];
                }
            }
        });
        if bar::button(
            ui,
            Icon::Upload,
            None,
            false,
            &t!("sftp-upload-to", dir = self.target_dir().unwrap_or_default()),
        )
        .clicked()
            && let Some(dir) = self.target_dir()
        {
            self.pick_upload(dir, Pick::Files);
        }
        if bar::button(ui, Icon::Refresh, None, self.pending > 0, &t!("sftp-refresh")).clicked() {
            self.refresh();
        }
        if bar::button(ui, Icon::Up, None, false, &t!("sftp-up-hint")).clicked()
            && let Some(path) = self.path.clone()
        {
            self.go(sftp::parent(&path));
        }
    }

    /// The remote folder field under the bar (`.path` of the mockup): 24
    /// points high, in mono.
    fn path_bar(&mut self, ui: &mut egui::Ui) {
        let path = bar::field(
            ui,
            egui::TextEdit::singleline(&mut self.path_input)
                .font(style::monospace(style::TEXT_MONO))
                .desired_width(f32::INFINITY)
                .hint_text(t!("sftp-path-hint")),
        )
        .on_hover_text(t!("sftp-path-tip"));
        if path.lost_focus()
            && ui.input(|input| input.key_pressed(egui::Key::Enter))
            && !self.path_input.is_empty()
        {
            self.go_typed();
        }
        ui.add_space(style::SPACE_1);
        let filter = bar::field(
            ui,
            egui::TextEdit::singleline(&mut self.filter)
                .desired_width(f32::INFINITY)
                .hint_text(t!("sftp-filter-hint")),
        )
        .on_hover_text(t!("sftp-filter-tip"));
        if filter.changed() {
            self.rows = None;
        }
    }

    /// Opens what was typed in the path field once the server says it
    /// exists; `~` is the folder the session starts in.
    fn go_typed(&mut self) {
        let typed = self.path_input.trim();
        let path = expand_home(typed, self.home.as_deref());
        let shown = path.clone();
        self.error = None;
        self.task(
            move |error| Reply::Failed(t!("sftp-path-failed", path = shown.as_str(), error = error)),
            move |sftp| {
                let path = path.clone();
                async move {
                    let path = sftp.canonicalize(&path).await?;
                    Ok(match sftp.stat(&path).await? {
                        Some(entry) => Reply::Resolved(entry),
                        None => Reply::Failed(t!("sftp-path-missing", path = path.as_str())),
                    })
                }
            },
        );
    }

    /// The 24 point head of the tree: "Nome" and the other columns shown,
    /// each sorting the tree on click, with an arrow on the one in use.
    fn header(&self, ui: &mut egui::Ui, shown: &[Sort], actions: &mut Vec<Action>) {
        let theme = theme::current(ui.ctx());
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), TREE_ROW), egui::Sense::hover());
        let mut right = rect.right() - style::SPACE_2;
        let mut cells: Vec<(Sort, egui::Rect)> = shown
            .iter()
            .rev()
            .map(|&sort| {
                let cell = egui::Rect::from_x_y_ranges(right - sort.width()..=right, rect.y_range());
                right = cell.left() - style::SPACE_2;
                (sort, cell)
            })
            .collect();
        cells.push((
            Sort::Name,
            egui::Rect::from_x_y_ranges(rect.left() + style::SPACE_2..=right, rect.y_range()),
        ));
        for (sort, cell) in cells {
            let response =
                ui.interact(cell, ui.scope_id().with(("sftp-sort", sort as u8)), egui::Sense::click());
            let active = self.sort.0 == sort;
            let color = if response.hovered() || active { theme.text_strong } else { theme.text_weak };
            let mut title = sort.title();
            if active {
                title.push_str(if self.sort.1 { " ↑" } else { " ↓" });
            }
            let font = egui::FontId::new(style::TEXT_CAPTION, style::medium());
            let align =
                if sort == Sort::Name { egui::Align2::LEFT_CENTER } else { egui::Align2::RIGHT_CENTER };
            let at = if sort == Sort::Name { cell.left_center() } else { cell.right_center() };
            ui.painter().text(at, align, title, font, color.color32());
            if response.on_hover_text(t!("sftp-sort-hint")).clicked() {
                actions.push(Action::Sort(sort));
            }
        }
    }

    /// The keyboard over the tree: arrows, Home, End and the page keys move
    /// the cursor (with Shift, select up to it), right and left open and
    /// close a folder, Enter opens, and typing jumps to a name.
    fn keys(&mut self, ui: &egui::Ui, rows: &Arc<Vec<Row>>, page: isize, actions: &mut Vec<Action>) {
        use egui::{Key, Modifiers};
        let cursor = self.selection.cursor().and_then(|path| tree::position(rows, path));
        let last = rows.len().saturating_sub(1);
        let moves = [
            (Key::ArrowUp, cursor, -1),
            (Key::ArrowDown, cursor, 1),
            (Key::PageUp, cursor, -page),
            (Key::PageDown, cursor, page),
            (Key::Home, Some(0), 0),
            (Key::End, Some(last), 0),
        ];
        let mut target = None;
        ui.input_mut(|input| {
            for (key, from, by) in moves {
                // Shift first: a pattern without it also takes Shift+key.
                for (modifiers, extend) in [(Modifiers::SHIFT, true), (Modifiers::NONE, false)] {
                    if input.consume_key(modifiers, key) {
                        target = tree::step(rows, from, by).map(|index| (index, extend));
                    }
                }
            }
        });
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let current = cursor.map(|index| &rows[index]);
        if pressed(Key::ArrowRight)
            && let Some(Row::Entry { entry, expanded, .. }) = current
            && entry.kind == EntryKind::Dir
        {
            if *expanded {
                let inside = cursor.map(|index| index + 1).filter(|&next| rows[next].entry().is_some());
                target = inside.zip(Some(false));
            } else {
                actions.push(Action::Toggle(entry.path.clone()));
            }
        }
        if pressed(Key::ArrowLeft)
            && let Some(index) = cursor
        {
            match &rows[index] {
                Row::Entry { entry, expanded: true, .. } => actions.push(Action::Toggle(entry.path.clone())),
                _ => target = tree::parent_row(rows, index).zip(Some(false)),
            }
        }
        let entry = current.and_then(Row::entry);
        if pressed(Key::Enter)
            && let Some(entry) = entry
        {
            actions.push(match entry.kind {
                EntryKind::Dir => Action::Toggle(entry.path.clone()),
                _ => Action::Edit(entry.clone()),
            });
        }
        if pressed(Key::F2)
            && let Some(entry) = entry
        {
            actions
                .push(Action::Dialog(Dialog::Rename { path: entry.path.clone(), name: entry.name.clone() }));
        }
        if pressed(Key::Delete) {
            let entries = self.selection.entries(rows);
            if !entries.is_empty() {
                actions.push(Action::Dialog(Dialog::Delete { entries }));
            }
        }
        if pressed(Key::Backspace)
            && let Some(path) = self.path.clone()
        {
            self.go(sftp::parent(&path));
        }
        if pressed(Key::Escape)
            && let Some(entry) = entry
        {
            self.selection.only(&entry.path);
        }
        if pressed(Key::F5) {
            self.refresh();
        }
        if ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::A)) {
            self.selection.all(rows);
        }
        let (copy, typed, now) = ui.input(|input| {
            let copy = input.events.iter().any(|event| matches!(event, egui::Event::Copy));
            let typed: String = input
                .events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::Text(text) => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            (copy, typed, input.time)
        });
        if copy {
            let paths: Vec<String> =
                self.selection.entries(rows).into_iter().map(|entry| entry.path).collect();
            if !paths.is_empty() {
                actions.push(Action::CopyPath(paths.join("\n")));
            }
        }
        if !typed.is_empty() {
            let fresh = now - self.typed.1 > TYPE_AHEAD_SECONDS;
            if fresh {
                self.typed.0.clear();
            }
            self.typed.0.push_str(&typed);
            self.typed.1 = now;
            target = tree::find_prefix(rows, cursor, &self.typed.0, !fresh).zip(Some(false)).or(target);
        }
        if let Some((index, extend)) = target
            && let Some(path) = rows[index].path()
        {
            if extend {
                self.selection.extend(rows, path);
            } else {
                self.selection.only(path);
            }
            self.reveal = true;
        }
    }

    /// `.fs-batch` of the mockup: how many are selected, their size, and
    /// what can be done with all of them.
    fn batch_bar(&self, ui: &mut egui::Ui, rows: &[Row], actions: &mut Vec<Action>) {
        let theme = theme::current(ui.ctx());
        let entries = self.selection.entries(rows);
        let bytes: u64 =
            entries.iter().filter(|entry| entry.kind == EntryKind::File).map(|entry| entry.size).sum();
        let rect = ui.max_rect();
        ui.painter().hline(
            rect.x_range(),
            rect.top() + 0.5,
            egui::Stroke::new(style::STROKE_THIN, theme.accent.color32()),
        );
        egui::Frame::NONE.inner_margin(egui::Margin::same(style::SPACE_2 as i8)).show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(style::SPACE_1, style::SPACE_1);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if bar::button(ui, Icon::X, None, false, &t!("sftp-selection-clear")).clicked() {
                        actions.push(Action::ClearSelection);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let mut title = t!("sftp-selected", count = self.selection.len());
                        if bytes > 0 {
                            title = format!("{title} · {}", human_size(bytes));
                        }
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(title)
                                    .font(style::strong(style::TEXT_CAPTION))
                                    .color(theme.text_strong.color32()),
                            )
                            .truncate(),
                        );
                    });
                });
            });
            ui.horizontal(|ui| {
                let download = t!("sftp-download-in", dir = home_short(&self.download_dir));
                if bar::button_text(ui, &t!("sftp-download"), &download).clicked() {
                    actions.extend(entries.iter().cloned().map(Action::Download));
                }
                if bar::button_text(ui, &t!("sftp-menu-download-to"), "").clicked() {
                    actions.push(Action::DownloadTo(entries.clone()));
                }
                if bar::button_text(ui, &t!("sftp-menu-delete"), "").clicked() {
                    actions.push(Action::Dialog(Dialog::Delete { entries: entries.clone() }));
                }
            });
        });
    }

    /// A row of `.ftree`: 24 points, 14 of indent per level, the arrow of a
    /// folder, its icon, the name and the columns in mono at the right.
    fn row(&self, ui: &mut egui::Ui, row: &Row, shown: &[Sort], focused: bool, actions: &mut Vec<Action>) {
        let theme = theme::current(ui.ctx());
        let width = ui.available_width().max(self.min_width(shown));
        let (entry, depth, expanded) = match row {
            Row::Entry { entry, depth, expanded } => (entry, *depth, *expanded),
            Row::Note { depth, note } => {
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(width, TREE_ROW), egui::Sense::hover());
                let (text, color) = match note {
                    Note::Loading => (t!("sftp-loading"), theme.text_weak),
                    Note::Empty => (t!("sftp-empty"), theme.text_weak),
                    Note::Failed(error) => (error.clone(), theme.danger),
                };
                let x = rect.left() + style::SPACE_2 + (depth + 1) as f32 * style::TREE_INDENT + bar::ICON;
                let mut job = egui::text::LayoutJob::simple_singleline(
                    text.clone(),
                    style::proportional(style::TEXT_CAPTION),
                    color.color32(),
                );
                job.wrap = egui::text::TextWrapping::truncate_at_width(rect.right() - style::SPACE_2 - x);
                let galley = ui.painter().layout_job(job);
                let cut = galley.elided;
                ui.painter().galley(
                    egui::pos2(x, rect.center().y - galley.size().y / 2.0),
                    galley,
                    color.color32(),
                );
                if cut {
                    response.on_hover_text(text);
                }
                return;
            }
        };
        let dir = entry.kind == EntryKind::Dir;
        // Not focusable: the tree takes the keyboard as one widget.
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(width, TREE_ROW), egui::Sense::CLICK | egui::Sense::DRAG);
        let selected = self.selection.contains(&entry.path);
        let hovered = response.hovered();
        let painter = ui.painter();
        if selected || hovered {
            let fill = if selected { theme.selection } else { theme.hover };
            painter.rect_filled(rect, 0.0, fill.color32());
        }
        if focused && self.selection.cursor() == Some(entry.path.as_str()) {
            painter.rect_stroke(
                rect,
                0.0,
                egui::Stroke::new(style::STROKE_THIN, theme.accent.color32()),
                egui::StrokeKind::Inside,
            );
        }
        let color = if selected || hovered { theme.text_strong } else { theme.text };
        let y = rect.center().y;
        let mut x = rect.left() + style::SPACE_2 + depth as f32 * style::TREE_INDENT;
        let arrow =
            egui::Rect::from_center_size(egui::pos2(x + bar::ICON / 2.0, y), egui::Vec2::splat(bar::ICON));
        if dir {
            let toggle = ui.interact(arrow.expand(4.0), response.id.with("toggle"), egui::Sense::CLICK);
            let icon = if expanded { Icon::Down } else { Icon::Right };
            icons::paint(painter, arrow, icon, theme.text_weak.color32());
            if toggle.clicked() {
                actions.push(Action::Toggle(entry.path.clone()));
            }
        }
        x = arrow.right() + 6.0;
        let kind =
            egui::Rect::from_center_size(egui::pos2(x + bar::ICON / 2.0, y), egui::Vec2::splat(bar::ICON));
        let icon = match (dir, expanded, entry.symlink) {
            (true, true, _) => Icon::FolderOpen,
            (true, false, _) => Icon::Folder,
            (false, _, true) => Icon::Link,
            (false, _, false) => Icon::File,
        };
        icons::paint(painter, kind, icon, theme.text_weak.color32());
        x = kind.right() + 6.0;
        let mut right = rect.right() - style::SPACE_2;
        for &sort in shown.iter().rev() {
            let text = sort.text(entry, &self.owners);
            painter.text(
                egui::pos2(right, y),
                egui::Align2::RIGHT_CENTER,
                text,
                style::monospace(style::TEXT_MONO),
                theme.text_weak.color32(),
            );
            right -= sort.width() + style::SPACE_2;
        }
        let name = if entry.symlink { format!("{} →", entry.name) } else { entry.name.clone() };
        let mut job = egui::text::LayoutJob::simple_singleline(
            name,
            style::proportional(style::TEXT_CAPTION),
            color.color32(),
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - x).max(style::SPACE_6));
        let galley = painter.layout_job(job);
        painter.galley(egui::pos2(x, y - galley.size().y / 2.0), galley, color.color32());
        let response = response.on_hover_text(format!(
            "{}\n{} {}\n{}",
            entry.path,
            entry.mode.map(mode_string).unwrap_or_default(),
            self.owners.label(entry).unwrap_or_default(),
            date_utc(entry.modified)
        ));
        let modifiers = ui.input(|input| input.modifiers);
        if response.clicked() || response.secondary_clicked() || response.drag_started() {
            ui.memory_mut(|memory| memory.request_focus(self.tree_id));
        }
        if response.clicked() {
            actions.push(if modifiers.shift {
                Action::Extend(entry.path.clone())
            } else if modifiers.command {
                Action::ToggleSelect(entry.path.clone())
            } else {
                Action::Select(entry.path.clone())
            });
        }
        // The menu of several items acts on the selection; a click outside
        // it starts over with the item under the pointer.
        if response.secondary_clicked() && !selected {
            actions.push(Action::Select(entry.path.clone()));
        }
        if response.double_clicked() && !modifiers.shift && !modifiers.command {
            actions.push(match entry.kind {
                EntryKind::Dir => Action::Toggle(entry.path.clone()),
                _ => Action::Edit(entry.clone()),
            });
        }
        response.dnd_set_drag_payload(RemotePath(entry.path.clone()));
        if response.dragged() {
            let drag = self.drag_out.as_ref().filter(|drag| drag.remote == entry.path);
            if drag.is_some_and(|drag| !drag.failed) {
                drag_label(ui.ctx(), &t!("sftp-drag-out-waiting", name = entry.name.as_str()));
            } else {
                drag_label(ui.ctx(), &entry.name);
            }
            if cfg!(windows) && entry.kind == EntryKind::File && drag.is_none() && left_window(ui.ctx()) {
                actions.push(Action::DragOut(entry.clone()));
            }
        }
        response.context_menu(|ui| {
            if selected && self.selection.len() > 1 {
                self.menu_many(ui, actions);
            } else {
                self.menu(ui, entry, actions);
            }
        });
    }

    /// Narrowest row: the name and the columns shown, so the tree scrolls
    /// sideways instead of cutting them.
    fn min_width(&self, shown: &[Sort]) -> f32 {
        2.0 * style::SPACE_2 + 160.0 + shown.iter().map(|sort| sort.width() + style::SPACE_2).sum::<f32>()
    }

    /// The menu of a selection of several items.
    fn menu_many(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let entries = self.rows.as_ref().map(|rows| self.selection.entries(rows)).unwrap_or_default();
        menu::head(ui, None, &t!("sftp-selected", count = self.selection.len()));
        let download = t!("sftp-download-in", dir = home_short(&self.download_dir));
        if menu::item(ui, &download, menu::Item::new(Icon::Download)).clicked() {
            actions.extend(entries.iter().cloned().map(Action::Download));
        }
        if menu::item(ui, &t!("sftp-menu-download-to"), menu::Item::new(Icon::Download)).clicked() {
            actions.push(Action::DownloadTo(entries.clone()));
        }
        if menu::item(ui, &t!("sftp-menu-copy-paths"), menu::Item::new(Icon::Copy)).clicked() {
            let paths: Vec<&str> = entries.iter().map(|entry| entry.path.as_str()).collect();
            actions.push(Action::CopyPath(paths.join("\n")));
        }
        menu::separator(ui);
        if menu::item(ui, &t!("sftp-menu-delete"), menu::Item::new(Icon::Trash).danger()).clicked() {
            actions.push(Action::Dialog(Dialog::Delete { entries }));
        }
    }

    /// `fsMenu` of the mockup: the name, then what can be done with it.
    fn menu(&self, ui: &mut egui::Ui, entry: &Entry, actions: &mut Vec<Action>) {
        let dir = entry.kind == EntryKind::Dir;
        menu::head_as_written(ui, None, &entry.name);
        if dir && menu::item(ui, &t!("sftp-menu-open-as-root"), menu::Item::new(Icon::Folder)).clicked() {
            actions.push(Action::Root(entry.path.clone()));
        }
        if !dir && menu::item(ui, &t!("sftp-menu-open-in-editor"), menu::Item::new(Icon::Edit)).clicked() {
            actions.push(Action::Edit(entry.clone()));
        }
        if !dir && menu::item(ui, &t!("sftp-menu-view"), menu::Item::new(Icon::Eye)).clicked() {
            actions.push(Action::View(entry.clone()));
        }
        if !dir && menu::item(ui, &t!("sftp-menu-follow-log"), menu::Item::new(Icon::Terminal)).clicked() {
            actions.push(Action::Follow(entry.clone()));
        }
        if dir {
            if menu::item(ui, &t!("sftp-menu-upload-here"), menu::Item::new(Icon::Upload)).clicked() {
                actions.push(Action::Upload(entry.path.clone(), Pick::Files));
            }
            if menu::item(ui, &t!("sftp-menu-upload-folder"), menu::Item::new(Icon::Upload)).clicked() {
                actions.push(Action::Upload(entry.path.clone(), Pick::Folders));
            }
            if menu::item(ui, &t!("sftp-menu-new-folder"), menu::Item::new(Icon::Plus)).clicked() {
                actions.push(Action::Dialog(Dialog::NewFolder {
                    parent: entry.path.clone(),
                    name: String::new(),
                }));
            }
            if let Some(group) = &self.catalog_group {
                let start = SftpStart { dir: entry.path.clone(), sort: self.sort.0, ascending: self.sort.1 };
                if menu::item(ui, &t!("sftp-menu-start-here"), menu::Item::new(Icon::Folder)).clicked() {
                    actions.push(Action::PinStart(StartPin::Connection(start.clone())));
                }
                let label = t!("sftp-menu-start-here-group", group = group.as_str());
                if !group.is_empty() && menu::item(ui, &label, menu::Item::new(Icon::Folder)).clicked() {
                    actions.push(Action::PinStart(StartPin::Group(group.clone(), start)));
                }
            }
        }
        let download = t!("sftp-download-in", dir = home_short(&self.download_dir));
        if menu::item(ui, &download, menu::Item::new(Icon::Download)).clicked() {
            actions.push(Action::Download(entry.clone()));
        }
        if menu::item(ui, &t!("sftp-menu-download-to"), menu::Item::new(Icon::Download)).clicked() {
            actions.push(Action::DownloadTo(vec![entry.clone()]));
        }
        if menu::item(ui, &t!("sftp-menu-rename"), menu::Item::new(Icon::Edit).shortcut("F2")).clicked() {
            actions
                .push(Action::Dialog(Dialog::Rename { path: entry.path.clone(), name: entry.name.clone() }));
        }
        if menu::item(ui, &t!("sftp-menu-permissions"), menu::Item::new(Icon::Key)).clicked() {
            let mode = entry.mode.unwrap_or(0);
            let uid = entry.uid.map(|uid| self.owners.user(uid)).unwrap_or_default();
            let gid = entry.gid.map(|gid| self.owners.group(gid)).unwrap_or_default();
            actions.push(Action::Dialog(Dialog::Permissions {
                path: entry.path.clone(),
                mode,
                octal: format!("{:03o}", mode & 0o777),
                original: (mode, uid.clone(), gid.clone()),
                uid,
                gid,
            }));
        }
        if menu::item(ui, &t!("sftp-menu-copy-path"), menu::Item::new(Icon::Copy)).clicked() {
            actions.push(Action::CopyPath(entry.path.clone()));
        }
        menu::separator(ui);
        if menu::item(ui, &t!("sftp-menu-delete"), menu::Item::new(Icon::Trash).danger()).clicked() {
            actions.push(Action::Dialog(Dialog::Delete { entries: vec![entry.clone()] }));
        }
    }

    fn apply(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Select(path) => self.selection.only(&path),
            Action::ToggleSelect(path) => self.selection.toggle(&path),
            Action::Extend(path) => {
                let rows = self.tree_rows();
                self.selection.extend(&rows, &path);
            }
            Action::ClearSelection => self.selection.clear(),
            Action::PinStart(pin) => self.start_pin = Some(pin),
            Action::Toggle(path) => {
                if !self.expanded.remove(&path) {
                    self.expanded.insert(path.clone());
                    self.load(&path);
                }
                self.rows = None;
                self.selection.only(&path);
            }
            Action::Root(path) => {
                self.follow_terminal = false;
                self.set_root(path);
            }
            Action::Sort(sort) => {
                self.rows = None;
                self.sort = if self.sort.0 == sort { (sort, !self.sort.1) } else { (sort, true) };
            }
            Action::Edit(entry) if entry.size > EDIT_MAX_BYTES => {
                self.error = Some(t!(
                    "sftp-edit-too-large",
                    name = entry.name.as_str(),
                    size = human_size(entry.size),
                    limit = human_size(EDIT_MAX_BYTES)
                ));
            }
            Action::Edit(entry) => {
                if let Some(edit) = self.edits.iter().position(|edit| edit.remote == entry.path) {
                    self.error = edit::open_for_editing(&self.edits[edit].local).err();
                } else {
                    self.open_in_editor(entry);
                }
            }
            Action::Download(entry) => self.download(entry, &PathBuf::from(&self.download_dir)),
            Action::DownloadTo(entries) => self.pick_download(entries),
            Action::Upload(dir, pick) => self.pick_upload(dir, pick),
            Action::Dialog(dialog) => self.dialog = Some(dialog),
            Action::CopyPath(path) => ctx.copy_text(path),
            Action::View(entry) => self.view(entry),
            Action::Follow(entry) => self.terminal_command = Some(follow_command(&entry.path)),
            Action::DragOut(entry) => self.start_drag_out(entry),
        }
    }

    /// A file dragged past the window's edge is downloaded to a folder of
    /// its own under the session's copies, keeping its name for the place
    /// it is dropped on.
    fn start_drag_out(&mut self, entry: Entry) {
        let Some(name) = safe_local_name(&entry.name) else {
            self.error = Some(t!("sftp-unsafe-names", names = entry.path.as_str()));
            return;
        };
        static DRAGS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = DRAGS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = self.edit_dir.join(format!("drag-{number}"));
        if let Err(error) = std::fs::create_dir_all(&dir) {
            let path = dir.display().to_string();
            self.error =
                Some(t!("sftp-create-local-failed", path = path.as_str(), error = error.to_string()));
            return;
        }
        let local = dir.join(name);
        let job = self.transfers.push(Request {
            direction: Direction::Download,
            local: local.clone(),
            remote: entry.path.clone(),
        });
        self.drag_out = Some(DragOut { remote: entry.path, local, job, failed: false });
    }

    /// Hands the downloaded file to the system's drag while the button is
    /// still down; a release before the download ends cancels it, since the
    /// copy sits in a hidden folder that nobody else would use.
    fn poll_drag_out(&mut self, ctx: &egui::Context) {
        let Some(drag) = &mut self.drag_out else { return };
        let held = ctx.input(|input| input.pointer.primary_down())
            && egui::DragAndDrop::has_payload_of_type::<RemotePath>(ctx);
        if !held {
            let job = drag.job;
            self.drag_out = None;
            let finished =
                self.transfers.jobs().into_iter().any(|found| found.id == job && found.state.is_finished());
            if !finished {
                self.transfers.cancel(job);
            }
            return;
        }
        let state = self.transfers.jobs().into_iter().find(|job| job.id == drag.job).map(|job| job.state);
        match state {
            Some(JobState::Done) if !drag.failed => {
                let local = drag.local.clone();
                self.drag_out = None;
                #[cfg(windows)]
                if let Err(error) = crate::drag_out::drag_files(&[local]) {
                    self.error = Some(t!("sftp-drag-out-failed", error = error));
                }
                #[cfg(not(windows))]
                let _ = local;
                // The system's drag took the release of the button, which
                // egui never sees.
                ctx.stop_dragging();
                egui::DragAndDrop::clear_payload(ctx);
            }
            Some(JobState::Failed(_) | JobState::Cancelled) | None => drag.failed = true,
            Some(_) if drag.failed => {}
            Some(_) => ctx.request_repaint_after(Duration::from_millis(100)),
        }
    }

    /// Files dropped from the system's file manager go to the target folder.
    fn files_from_system(&mut self, ui: &egui::Ui, column: egui::Rect) {
        let (hovering, dropped) = ui.input(|input| {
            (
                !input.raw.hovered_files.is_empty(),
                input.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).collect::<Vec<_>>(),
            )
        });
        // A copy dragged out and let go over this window again goes nowhere,
        // rather than over the file it came from.
        let dropped: Vec<PathBuf> =
            dropped.into_iter().filter(|path| !lies_under(path, &self.edit_dir)).collect();
        let Some(dir) = self.target_dir() else { return };
        // Where the system tells where the drop is, the VNC screen takes
        // the files dropped on it.
        let ctx = ui.ctx();
        if crate::vnc_files::drop_point(ctx)
            .is_some_and(|point| crate::vnc_files::over_vnc_screen(ctx, point))
        {
            return;
        }
        if hovering {
            let painter = ui
                .ctx()
                .layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("sftp-drop")));
            painter.rect_filled(column, style::RADIUS_M, style::OVERLAY_SCRIM);
            painter.text(
                column.center(),
                egui::Align2::CENTER_CENTER,
                t!("sftp-drop-to-upload", dir = dir.as_str()),
                style::proportional(style::TEXT_EMPHASIS),
                style::OVERLAY_TEXT,
            );
        }
        if !dropped.is_empty() {
            self.upload(&dir, &dropped);
        }
    }

    /// `.transfers` of the mockup: a 32 point bar with the title, how many
    /// run, failed and ended, and "Limpar"; then one item per job.
    fn transfers_ui(&mut self, ui: &mut egui::Ui) {
        let theme = theme::current(ui.ctx());
        let jobs = self.transfers.jobs();
        let running = jobs
            .iter()
            .filter(|job| {
                matches!(job.state, JobState::Waiting | JobState::Running | JobState::Retrying { .. })
            })
            .count();
        let failed =
            jobs.iter().filter(|job| matches!(job.state, JobState::Failed(_) | JobState::Cancelled)).count();
        let done = jobs.iter().filter(|job| job.state == JobState::Done).count();
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), style::COLUMN_BAR_HEIGHT),
            egui::Sense::hover(),
        );
        let painter = ui.painter();
        painter.hline(
            rect.x_range(),
            rect.top() + 0.5,
            egui::Stroke::new(style::STROKE_THIN, theme.border.color32()),
        );
        painter.hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            egui::Stroke::new(style::STROKE_THIN, theme.border.color32()),
        );
        let inner = rect.shrink2(egui::vec2(style::SPACE_3, 0.0));
        let mut bar_ui = ui.new_child(
            egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        bar_ui.spacing_mut().item_spacing.x = style::SPACE_2;
        bar_ui.label(
            egui::RichText::new(t!("sftp-transfers"))
                .font(style::strong(style::TEXT_CAPTION))
                .color(theme.text_strong.color32()),
        );
        let parts: Vec<String> = [
            (running, t!("sftp-transfers-running", count = running)),
            (failed, t!("sftp-transfers-failed", count = failed)),
            (done, t!("sftp-transfers-done", count = done)),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(_, text)| text)
        .collect();
        let summary = if parts.is_empty() { t!("sftp-transfers-none") } else { parts.join(", ") };
        bar_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if done + failed > 0 && bar::button_text(ui, &t!("sftp-clear"), &t!("sftp-clear-hint")).clicked()
            {
                self.transfers.clear_finished();
            }
            ui.add(
                egui::Label::new(
                    egui::RichText::new(summary).size(style::TEXT_CAPTION).color(theme.text_weak.color32()),
                )
                .truncate(),
            );
        });
        egui::ScrollArea::vertical().id_salt("sftp-jobs").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if jobs.is_empty() && self.edits.is_empty() {
                self.empty_queue_ui(ui);
            }
            let now = ui.input(|input| input.time);
            self.rates.retain(|id, _| jobs.iter().any(|job| job.id == *id && job.state == JobState::Running));
            // Measured from `started`, which sets the total and the resumed
            // offset; before it `done` is 0 and a resume would look instant.
            for job in jobs.iter().filter(|job| job.state == JobState::Running && job.total.is_some()) {
                let rate =
                    self.rates.entry(job.id).or_insert(Rate { at: now, done: job.done, per_second: 0.0 });
                let elapsed = now - rate.at;
                if elapsed >= RATE_SECONDS {
                    let latest = job.done.saturating_sub(rate.done) as f64 / elapsed;
                    // Half of the last measure, so the time left does not jump.
                    let smooth =
                        if rate.per_second > 0.0 { (rate.per_second + latest) / 2.0 } else { latest };
                    *rate = Rate { at: now, done: job.done, per_second: smooth };
                }
            }
            if !self.rates.is_empty() {
                ui.ctx().request_repaint_after(Duration::from_secs_f64(RATE_SECONDS));
            }
            for job in jobs.iter().rev() {
                self.job_ui(ui, job);
            }
            self.edits_ui(ui);
        });
    }

    /// `.empty` of the queue: one line and the button that picks files to
    /// send where the tree's upload button would.
    fn empty_queue_ui(&mut self, ui: &mut egui::Ui) {
        let theme = theme::current(ui.ctx());
        let text = if drops_arrive() { t!("sftp-transfers-empty") } else { t!("sftp-transfers-empty-pick") };
        let dir = self.target_dir();
        egui::Frame::NONE.inner_margin(egui::Margin::same(style::SPACE_3 as i8)).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = style::SPACE_2;
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(text).size(style::TEXT_CAPTION).color(theme.text_weak.color32()),
                    )
                    .wrap(),
                );
                let button = components::button(t!("sftp-transfers-upload")).icon(Icon::Upload).small();
                let response = ui.add_enabled(dir.is_some(), button);
                if let Some(dir) = dir {
                    let hint = t!("sftp-upload-to", dir = dir.as_str());
                    if response.on_hover_text(hint).clicked() {
                        self.pick_upload(dir, Pick::Files);
                    }
                }
            });
        });
    }

    /// One transfer: icon, name in mono and its button, a thin bar and
    /// what came of it.
    fn job_ui(&mut self, ui: &mut egui::Ui, job: &trinect_ssh::transfer::Job) {
        let theme = theme::current(ui.ctx());
        let download = job.request.direction == Direction::Download;
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = style::SPACE_1;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(bar::ICON), egui::Sense::hover());
                let icon = if download { Icon::Download } else { Icon::Upload };
                icons::paint(ui.painter(), rect, icon, theme.text.color32());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if job.state.is_finished()
                        && bar::button(ui, Icon::X, None, false, &t!("sftp-job-remove")).clicked()
                    {
                        self.transfers.remove(job.id);
                    }
                    match &job.state {
                        JobState::Failed(_) | JobState::Cancelled => {
                            if bar::button_text(ui, &t!("sftp-retry"), "").clicked() {
                                self.transfers.retry(job.id);
                            }
                        }
                        JobState::Done if download => {
                            if bar::button_text(ui, &t!("sftp-open-folder"), &t!("sftp-open-folder-hint"))
                                .clicked()
                            {
                                let folder =
                                    job.request.local.parent().unwrap_or(Path::new(&self.download_dir));
                                self.error = edit::open_with_system(folder).err();
                            }
                        }
                        JobState::Done => {}
                        _ => {
                            if bar::button_text(ui, &t!("sftp-cancel-job"), "").clicked() {
                                self.transfers.cancel(job.id);
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let name = egui::RichText::new(job.request.name())
                            .monospace()
                            .size(style::TEXT_CAPTION)
                            .color(theme.text_strong.color32());
                        ui.add(egui::Label::new(name).truncate()).on_hover_text(format!(
                            "{}\n{}",
                            job.request.remote,
                            job.request.local.display()
                        ));
                    });
                });
            });
            let fraction = match job.total {
                Some(total) if total > 0 => job.done as f32 / total as f32,
                Some(_) => 1.0,
                None => 0.0,
            };
            let failed = matches!(job.state, JobState::Failed(_));
            let fill = match job.state {
                JobState::Done => theme.ok,
                JobState::Failed(_) | JobState::Cancelled => theme.danger,
                _ => theme.accent,
            };
            let (track, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 4.0), egui::Sense::hover());
            ui.painter().rect_filled(track, 2.0, theme.border.color32());
            let filled = egui::Rect::from_min_size(
                track.min,
                egui::vec2(track.width() * fraction.clamp(0.0, 1.0), track.height()),
            );
            ui.painter().rect_filled(filled, 2.0, fill.color32());
            let target = if download {
                home_short(
                    &job.request.local.parent().map(|dir| dir.display().to_string()).unwrap_or_default(),
                )
            } else {
                sftp::parent(&job.request.remote)
            };
            let status = match &job.state {
                JobState::Waiting => t!("sftp-job-waiting"),
                JobState::Running => {
                    let done = human_size(job.done);
                    let total = job.total.map(human_size).unwrap_or_else(|| "?".into());
                    let progress = match job.resumed_from {
                        Some(from) => t!(
                            "sftp-job-progress-resumed",
                            done = done,
                            total = total,
                            from = human_size(from)
                        ),
                        None => t!("sftp-job-progress", done = done, total = total),
                    };
                    match (self.rates.get(&job.id), job.total) {
                        (Some(rate), Some(all)) if rate.per_second >= 1.0 => {
                            let left = all.saturating_sub(job.done) as f64 / rate.per_second;
                            t!(
                                "sftp-job-rate",
                                progress = progress,
                                speed = human_size(rate.per_second as u64),
                                left = time_left(left)
                            )
                        }
                        _ => progress,
                    }
                }
                JobState::Retrying { attempt, error } => {
                    t!("sftp-job-retrying", error = problem(error), attempt = *attempt)
                }
                JobState::Done => t!("sftp-job-done", size = human_size(job.done), dir = target),
                JobState::Failed(error) => t!("sftp-job-failed", error = problem(error)),
                JobState::Cancelled => t!("sftp-job-cancelled"),
            };
            let color = if failed { theme.danger } else { theme.text_weak };
            ui.add(
                egui::Label::new(
                    egui::RichText::new(status).size(style::TEXT_CAPTION).color(color.color32()),
                )
                .wrap(),
            );
        });
        let rect = ui.min_rect();
        ui.painter().hline(
            rect.x_range(),
            ui.cursor().top() - 0.5,
            egui::Stroke::new(style::STROKE_THIN, theme.border.color32()),
        );
    }

    /// The files open in the local editor, drawn as the transfers are:
    /// icon, name in mono and its button, then what is going on.
    fn edits_ui(&mut self, ui: &mut egui::Ui) {
        let theme = theme::current(ui.ctx());
        let mut stop = None;
        let mut force = None;
        for (index, edit) in self.edits.iter().enumerate() {
            egui::Frame::NONE.inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = style::SPACE_1;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(bar::ICON), egui::Sense::hover());
                    icons::paint(ui.painter(), rect, Icon::Edit, theme.text.color32());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if bar::button_text(ui, &t!("sftp-edit-stop"), &t!("sftp-edit-stop-hint")).clicked() {
                            stop = Some(index);
                        }
                        if matches!(edit.state, EditState::Failed(_))
                            && bar::button_text(ui, &t!("sftp-edit-retry"), "").clicked()
                        {
                            force = Some(index);
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let name = egui::RichText::new(sftp::file_name(&edit.remote))
                                .monospace()
                                .size(style::TEXT_CAPTION)
                                .color(theme.text_strong.color32());
                            ui.add(egui::Label::new(name).truncate()).on_hover_text(format!(
                                "{}\n{}",
                                edit.remote,
                                t!("sftp-edit-local-copy", path = edit.local.display().to_string())
                            ));
                        });
                    });
                });
                let (status, color) = match &edit.state {
                    EditState::Watching => (t!("sftp-edit-watching"), theme.text_weak),
                    EditState::Sending => (t!("sftp-edit-sending"), theme.text_weak),
                    EditState::Conflict => (t!("sftp-edit-conflict"), theme.warn),
                    EditState::Failed(error) => {
                        (t!("sftp-edit-failed", error = error.as_str()), theme.danger)
                    }
                };
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(status).size(style::TEXT_CAPTION).color(color.color32()),
                    )
                    .wrap(),
                );
            });
            ui.painter().hline(
                ui.min_rect().x_range(),
                ui.cursor().top() - 0.5,
                egui::Stroke::new(style::STROKE_THIN, theme.border.color32()),
            );
        }
        if let Some(index) = force {
            let time = std::fs::metadata(&self.edits[index].local)
                .and_then(|metadata| metadata.modified())
                .unwrap_or_else(|_| SystemTime::now());
            self.send_edit(index, time, false);
        }
        if let Some(index) = stop {
            self.edits.remove(index);
        }
    }

    /// The windows of the column in the dialog frame of the mockup: 44
    /// point head with icon and X, body, and Cancelar before the action at
    /// the right.
    fn dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.dialog else { return };
        let theme = theme::current(ctx);
        let mut close = false;
        let mut confirm = false;
        let (icon, title, width) = match dialog {
            Dialog::NewFolder { .. } => (Icon::Plus, t!("sftp-new-folder-title"), style::DIALOG_S),
            Dialog::Rename { .. } => (Icon::Edit, t!("sftp-rename-title"), style::DIALOG_S),
            Dialog::Delete { .. } => (Icon::Trash, t!("sftp-delete-title"), style::DIALOG_S),
            Dialog::Permissions { .. } => (Icon::Key, t!("sftp-permissions-title"), style::DIALOG_M),
        };
        let count = match dialog {
            Dialog::Delete { entries } => match entries.as_slice() {
                [entry] if entry.kind == EntryKind::Dir => match self.dirs.get(entry.path.as_str()) {
                    Some(Listing::Loaded(items)) => Some(items.len()),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        let modal = components::dialog(ctx, egui::Id::unique("sftp-dialog"), width, |ui| {
            close |= components::dialog_header(ui, icon, &title, None, true);
            components::dialog_body(ui, |ui| match dialog {
                Dialog::NewFolder { parent, name } => {
                    in_folder(ui, parent);
                    confirm |= text_field(ui, name);
                }
                Dialog::Rename { path, name } => {
                    in_folder(ui, path);
                    confirm |= text_field(ui, name);
                }
                Dialog::Delete { entries } => {
                    let mut job = egui::text::LayoutJob::default();
                    let plain =
                        egui::TextFormat::simple(style::proportional(style::TEXT_BODY), theme.text.color32());
                    let mono = egui::TextFormat::simple(
                        style::monospace(style::TEXT_BODY),
                        theme.text_strong.color32(),
                    );
                    match entries.as_slice() {
                        [entry] => {
                            let after = match (entry.kind == EntryKind::Dir && !entry.symlink, count) {
                                (true, Some(count)) => t!("sftp-delete-folder-after", count = count),
                                (true, None) => t!("sftp-delete-folder-after-unknown"),
                                (false, _) => t!("sftp-delete-file-after"),
                            };
                            job.append(&t!("sftp-delete-before"), 0.0, plain.clone());
                            job.append(&entry.path, 0.0, mono);
                            job.append(&after, 0.0, plain);
                        }
                        many => {
                            job.append(&t!("sftp-delete-many", count = many.len()), 0.0, plain);
                            for entry in many.iter().take(DELETE_LIST) {
                                job.append(&format!("\n{}", entry.path), 0.0, mono.clone());
                            }
                            if many.len() > DELETE_LIST {
                                let more = t!("sftp-delete-more", count = many.len() - DELETE_LIST);
                                job.append(&format!("\n{more}"), 0.0, mono);
                            }
                        }
                    }
                    job.wrap.max_width = ui.available_width();
                    ui.label(job);
                    components::note(ui, &t!("sftp-delete-no-trash"));
                }
                Dialog::Permissions { path, mode, octal, uid, gid, .. } => {
                    egui::Frame::NONE
                        .fill(theme.panel.color32())
                        .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
                        .corner_radius(style::RADIUS_M)
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            mono_label(ui, path, theme.text_strong.color32());
                        });
                    permissions_grid(ui, mode, octal);
                    egui::Grid::new("sftp-owner")
                        .num_columns(2)
                        .spacing([style::SPACE_4, style::SPACE_2])
                        .min_col_width(104.0)
                        .show(ui, |ui| {
                            ui.label(t!("sftp-owner"));
                            components::field(
                                ui,
                                egui::TextEdit::singleline(uid).desired_width(style::FIELD_PORT),
                                None,
                            );
                            ui.end_row();
                            ui.label(t!("sftp-group"));
                            components::field(
                                ui,
                                egui::TextEdit::singleline(gid).desired_width(style::FIELD_PORT),
                                None,
                            );
                            ui.end_row();
                        });
                    components::note(ui, &t!("sftp-owner-note"));
                }
            });
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    close |= ui.add(components::button(t!("sftp-cancel"))).clicked();
                    let action = match dialog {
                        Dialog::Delete { .. } => components::danger(t!("sftp-delete")),
                        Dialog::NewFolder { .. } => components::primary(t!("sftp-create")),
                        Dialog::Rename { .. } => components::primary(t!("sftp-rename-apply")),
                        Dialog::Permissions { .. } => components::primary(t!("sftp-apply")),
                    };
                    confirm |= ui.add_enabled(dialog.ready(), action).clicked();
                },
            );
        });
        confirm &= dialog.ready();
        close |= modal.should_close();
        if confirm || close {
            self.refocus = true;
        }
        if confirm {
            let dialog = self.dialog.take();
            if let Some(dialog) = dialog {
                self.run_dialog(dialog);
            }
        } else if close {
            self.dialog = None;
        }
    }

    fn run_dialog(&mut self, dialog: Dialog) {
        match dialog {
            Dialog::NewFolder { parent, name } => {
                let path = sftp::join(&parent, name.trim());
                self.expanded.insert(parent.clone());
                self.selection.only(&path);
                self.reveal = true;
                let what = format!("{} {path}", t!("sftp-new-folder-title"));
                self.change(what, vec![parent], move |sftp| {
                    let path = path.clone();
                    async move { sftp.mkdir(&path).await }
                });
            }
            Dialog::Rename { path, name } => {
                let parent = sftp::parent(&path);
                let to = sftp::join(&parent, name.trim());
                self.selection.renamed(&path, &to);
                let what = format!("{} {path}", t!("sftp-rename-title"));
                self.change(what, vec![parent], move |sftp| {
                    let (from, to) = (path.clone(), to.clone());
                    async move { sftp.rename(&from, &to).await }
                });
            }
            Dialog::Delete { entries } => {
                let mut parents: Vec<String> =
                    entries.iter().map(|entry| sftp::parent(&entry.path)).collect();
                parents.sort();
                parents.dedup();
                let paths: Vec<String> = entries.into_iter().map(|entry| entry.path).collect();
                for path in &paths {
                    self.expanded.remove(path);
                }
                self.selection.clear();
                self.change(t!("sftp-delete"), parents, move |sftp| {
                    let paths = paths.clone();
                    async move {
                        for path in &paths {
                            sftp.remove(path).await?;
                        }
                        Ok(())
                    }
                });
            }
            Dialog::Permissions { path, mode, uid, gid, original, .. } => {
                let ids = if (uid.as_str(), gid.as_str()) != (original.1.as_str(), original.2.as_str()) {
                    match (self.owners.uid(&uid), self.owners.gid(&gid)) {
                        (Some(uid), Some(gid)) => Some((uid, gid)),
                        _ => {
                            self.error = Some(t!("sftp-ids-not-numbers"));
                            return;
                        }
                    }
                } else {
                    None
                };
                let mode = (mode != original.0).then_some(mode);
                let what = format!("{} {path}", t!("sftp-permissions-title"));
                self.change(what, vec![sftp::parent(&path)], move |sftp| {
                    let path = path.clone();
                    async move {
                        if let Some(mode) = mode {
                            sftp.chmod(&path, mode).await?;
                        }
                        if let Some((uid, gid)) = ids {
                            sftp.chown(&path, uid, gid).await?;
                        }
                        Ok(())
                    }
                });
            }
        }
    }
}

impl Drop for SftpColumn {
    fn drop(&mut self) {
        // The copies of files open in the editor go with the session; what
        // was saved and not sent is kept in the download folder, as the
        // close prompt says.
        edit::keep_unsent(&self.edits, Path::new(&self.download_dir));
        let _ = std::fs::remove_dir_all(&self.edit_dir);
    }
}

/// A single-line field focused when the dialog opens; `true` on Enter.
fn text_field(ui: &mut egui::Ui, text: &mut String) -> bool {
    let response = components::field(ui, egui::TextEdit::singleline(text).desired_width(f32::INFINITY), None);
    // Read before focusing again: Enter is what took the focus away.
    let submitted = response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
    if !submitted && !response.has_focus() && ui.memory(|memory| memory.focused().is_none()) {
        response.request_focus();
    }
    submitted
}

/// "em `pasta`" over the field of a window of the column.
fn in_folder(ui: &mut egui::Ui, path: &str) {
    let theme = theme::current(ui.ctx());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = style::SPACE_1;
        ui.label(egui::RichText::new(t!("sftp-in")).color(theme.text_weak.color32()));
        mono_label(ui, path, theme.text_strong.color32());
    });
}

fn mono_label(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    ui.add(
        egui::Label::new(egui::RichText::new(text).font(style::monospace(style::TEXT_MONO)).color(color))
            .wrap(),
    );
}

/// The grid of read, write and execute for owner, group and others, and
/// the octal value with the `rwxr-xr-x` it gives.
fn permissions_grid(ui: &mut egui::Ui, mode: &mut u32, octal: &mut String) {
    let theme = theme::current(ui.ctx());
    egui::Grid::new("sftp-permissions")
        .num_columns(4)
        .spacing([style::SPACE_4, style::SPACE_2])
        .min_col_width(64.0)
        .show(ui, |ui| {
            ui.label("");
            for title in
                [t!("sftp-permission-read"), t!("sftp-permission-write"), t!("sftp-permission-execute")]
            {
                ui.label(
                    egui::RichText::new(title).size(style::TEXT_CAPTION).color(theme.text_weak.color32()),
                );
            }
            ui.end_row();
            for (row, who) in
                [t!("sftp-permission-owner"), t!("sftp-permission-group"), t!("sftp-permission-others")]
                    .into_iter()
                    .enumerate()
            {
                ui.label(who);
                for column in 0..3 {
                    let bit = 1 << (8 - (row * 3 + column));
                    let mut on = *mode & bit != 0;
                    if ui.checkbox(&mut on, "").changed() {
                        *mode ^= bit;
                        *octal = format!("{:03o}", *mode & 0o777);
                    }
                }
                ui.end_row();
            }
            ui.label(t!("sftp-octal"));
            ui.horizontal(|ui| {
                let field = egui::TextEdit::singleline(octal)
                    .font(style::monospace(style::TEXT_MONO))
                    .desired_width(style::FIELD_TINY);
                if components::field(ui, field, None).changed()
                    && let Ok(parsed) = u32::from_str_radix(octal.trim(), 8)
                    && parsed <= 0o7777
                {
                    *mode = (*mode & !0o7777) | parsed;
                }
                ui.label(
                    egui::RichText::new(mode_string(*mode)).monospace().color(theme.text_weak.color32()),
                );
            });
            ui.end_row();
        });
}

/// `~/Downloads` for a folder under the home folder.
/// Whether files dropped from the file manager reach the window: `winit`
/// takes no drops in a Wayland session, which it picks over X11 whenever
/// `WAYLAND_DISPLAY` or `WAYLAND_SOCKET` is set and not empty.
fn drops_arrive() -> bool {
    let var = std::env::var_os;
    !cfg!(target_os = "linux") || !wayland_session([var("WAYLAND_DISPLAY"), var("WAYLAND_SOCKET")])
}

fn wayland_session(vars: [Option<std::ffi::OsString>; 2]) -> bool {
    vars.iter().flatten().any(|var| !var.is_empty())
}

fn home_short(path: &str) -> String {
    let home = directories::UserDirs::new().map(|dirs| dirs.home_dir().display().to_string());
    match home {
        Some(home) if path.starts_with(&home) && !home.is_empty() => format!("~{}", &path[home.len()..]),
        _ => path.to_string(),
    }
}

/// The pointer, held down on a dragged row, is past the window's edge.
fn left_window(ctx: &egui::Context) -> bool {
    ctx.input(|input| input.pointer.latest_pos().is_some_and(|pos| !input.viewport_rect().contains(pos)))
}

/// `path` lies under `folder`, also when the two are spelled apart: %TEMP%
/// may come in 8.3 form (`C:\Users\NOMELO~1`) and a drop with the long name.
fn lies_under(path: &Path, folder: &Path) -> bool {
    if path.starts_with(folder) {
        return true;
    }
    match (std::fs::canonicalize(path), std::fs::canonicalize(folder)) {
        (Ok(path), Ok(folder)) => path.starts_with(folder),
        _ => false,
    }
}

/// `rect` moved the least that puts it inside `window`.
fn keep_inside(rect: egui::Rect, window: egui::Rect) -> egui::Rect {
    rect.translate(egui::vec2(
        (window.right() - rect.right()).min(0.0) + (window.left() - rect.left()).max(0.0),
        (window.bottom() - rect.bottom()).min(0.0) + (window.top() - rect.top()).max(0.0),
    ))
}

fn drag_label(ctx: &egui::Context, name: &str) {
    let Some(pointer) = ctx.pointer_latest_pos() else { return };
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("sftp-drag")));
    let text =
        painter.layout_no_wrap(name.to_string(), style::proportional(style::TEXT_BODY), style::OVERLAY_TEXT);
    let rect = egui::Rect::from_min_size(pointer + egui::vec2(14.0, 6.0), text.size()).expand(style::SPACE_1);
    // Past the window's edge, where a drag out waits for its download, the
    // label would be cut away: it stays at the nearest edge inside.
    let rect = keep_inside(rect, ctx.content_rect());
    painter.rect_filled(rect, style::RADIUS_M, style::OVERLAY_SCRIM_STRONG);
    painter.galley(rect.min + egui::Vec2::splat(style::SPACE_1), text, style::OVERLAY_TEXT);
}

/// One request per file under `path`, keeping the folder structure below
/// `dir`.
fn upload_requests(path: &Path, dir: &str) -> std::io::Result<Vec<Request>> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| std::io::Error::other(t!("sftp-invalid-file-name")))?;
    let remote = sftp::join(dir, name);
    let metadata = std::fs::metadata(path)?;
    if !metadata.is_dir() {
        return Ok(vec![Request { direction: Direction::Upload, local: path.to_path_buf(), remote }]);
    }
    let mut requests = Vec::new();
    let mut entries: Vec<_> = std::fs::read_dir(path)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        requests.extend(upload_requests(&entry.path(), &remote)?);
    }
    Ok(requests)
}

/// A name the server sent made into one local file name, or `None` when
/// nothing usable is left. `Path::join` follows `..`, an absolute path or,
/// on Windows, `\` and a drive prefix such as `C:`, out of the folder the
/// file is meant for.
pub fn safe_local_name(name: &str) -> Option<String> {
    local_name(name, cfg!(windows))
}

fn local_name(name: &str, windows: bool) -> Option<String> {
    if name.contains('\0') {
        return None;
    }
    let forbidden =
        |c: char| c == '/' || c == '\\' || (windows && (c.is_control() || ":<>\"|?*".contains(c)));
    let replaced: String = name.chars().map(|c| if forbidden(c) { '_' } else { c }).collect();
    // Windows drops trailing dots and spaces, so `a.bat.` would run as `a.bat`.
    let name = if windows { replaced.trim_end_matches(['.', ' ']) } else { replaced.as_str() };
    let stem = name.split('.').next().unwrap_or(name).trim_end().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    let name = if windows && reserved { format!("_{name}") } else { name.to_string() };
    let mut components = Path::new(&name).components();
    match (components.next(), components.next()) {
        (Some(std::path::Component::Normal(_)), None) => Some(name),
        _ => None,
    }
}

/// The user's downloads folder, or the home folder without one.
pub fn download_dir() -> PathBuf {
    directories::UserDirs::new()
        .and_then(|dirs| {
            dirs.download_dir().map(Path::to_path_buf).or_else(|| Some(dirs.home_dir().to_path_buf()))
        })
        .unwrap_or_else(|| PathBuf::from("."))
}

/// `dir/name`, or `dir/name (2).ext` and so on when it exists or is in
/// `queued`. A name whose `.part` exists is taken too: the download would
/// overwrite that file.
pub fn unique_local(dir: &Path, name: &str, queued: &[PathBuf]) -> PathBuf {
    let free = |path: &PathBuf| {
        let mut part = path.as_os_str().to_owned();
        part.push(transfer::PART_SUFFIX);
        !path.exists() && !Path::new(&part).exists() && !queued.iter().any(|other| same_local(other, path))
    };
    let first = dir.join(name);
    if free(&first) {
        return first;
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name, String::new()),
    };
    (2..)
        .map(|number| dir.join([stem, &format!(" ({number})"), &extension].concat()))
        .find(free)
        .unwrap_or(first)
}

/// The safe name and local path in `dir` of each name of one remote
/// folder. Names unique on the server can meet on this disk: `a\b` and
/// `a_b` once made safe, or `App.log` and `app.log` where case does not
/// count; the later one gets `(2)`.
fn listing_targets<'a>(dir: &Path, names: impl Iterator<Item = &'a str>) -> Vec<Option<(String, PathBuf)>> {
    let mut taken = Vec::new();
    names
        .map(|name| {
            let name = safe_local_name(name)?;
            let local = unique_local(dir, &name, &taken);
            taken.push(local.clone());
            Some((name, local))
        })
        .collect()
}

/// Whether two local paths name one file: Windows and macOS ignore case
/// by default, so `App.log` would replace `app.log` there.
fn same_local(a: &Path, b: &Path) -> bool {
    if cfg!(any(windows, target_os = "macos")) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

/// Lists `pid cwd` of each process whose environment has the tag of the
/// shell; only the user's own processes can be read, others are skipped.
fn shell_cwd_command(tag: &str) -> String {
    let wanted = shell_quote(&format!("{}={tag}", crate::terminal::SHELL_TAG));
    let each = r#"for p in /proc/[0-9]*; do tr '\0' '\n' 2>/dev/null < "$p/environ" | grep -qx "#; // shell
    let print = r#" && printf '%s %s\n' "${p#/proc/}" "$(readlink "$p/cwd")"; done"#; // shell
    format!("{each}{wanted}{print}")
}

/// `pid cwd` of the shell found before, without reading every process
/// again; the folder is empty once the process is gone.
fn pid_cwd_command(pid: u32) -> String {
    format!(r#"printf '%s %s\n' {pid} "$(readlink /proc/{pid}/cwd)""#) // shell
}

/// The shell and its folder among the `pid cwd` lines: programs it runs
/// inherit the tag, and the shell started first, with the lowest pid.
fn shell_cwd(output: &str) -> Option<(u32, String)> {
    output
        .lines()
        .filter_map(|line| {
            let (pid, cwd) = line.split_once(' ')?;
            Some((pid.parse::<u32>().ok()?, cwd))
        })
        .filter(|(_, cwd)| cwd.starts_with('/'))
        .min_by_key(|(pid, _)| *pid)
        .map(|(pid, cwd)| (pid, cwd.to_string()))
}

/// How much of the end of a file "Ver" shows.
const VIEW_MAX_BYTES: u64 = 2 * 1024 * 1024;

fn is_gzip(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".gz")
}

/// The command of "Acompanhar log": `tail -F` keeps reading across a
/// rotation; a `.gz` no longer grows and is paged instead.
fn follow_command(path: &str) -> String {
    let quoted = shell_quote(path);
    if is_gzip(path) {
        format!("gzip -dc -- {quoted} | less") // shell
    } else {
        format!("tail -F -n 200 -- {quoted}")
    }
}

impl Viewer {
    /// The text of `bytes`; when `cut`, the first line, likely cut in
    /// half, is dropped.
    fn new(path: String, bytes: &[u8], cut: bool) -> Self {
        let mut text = String::from_utf8_lossy(bytes).into_owned();
        if cut && let Some(end) = text.find('\n') {
            text.drain(..=end);
        }
        Self { path, text, cut, search: String::new() }
    }

    /// The lines that contain the search, ignoring case; all without one.
    fn matching(&self) -> String {
        let search = self.search.trim().to_lowercase();
        if search.is_empty() {
            return self.text.clone();
        }
        let lines: Vec<&str> =
            self.text.lines().filter(|line| line.to_lowercase().contains(&search)).collect();
        lines.join("\n")
    }
}

/// The largest file "Abrir no editor local" reads: it goes whole through
/// memory, and a bigger one is better downloaded.
const EDIT_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// How often the speed of a transfer is measured.
const RATE_SECONDS: f64 = 1.0;

/// How often the folder of a shell without OSC 7 is read: a `cd` shows in
/// the tree within this time, at the cost of one command on the server.
const FOLLOW_PROBE: Duration = Duration::from_secs(2);

/// `45 s`, `3 min` or `1 h 05 min` for the time a transfer still takes.
fn time_left(seconds: f64) -> String {
    let seconds = seconds.ceil().max(1.0) as u64;
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min", seconds.div_ceil(60)),
        _ => format!("{} h {:02} min", seconds / 3600, seconds % 3600 / 60),
    }
}

/// How long a pause starts a new name when typing over the tree.
const TYPE_AHEAD_SECONDS: f64 = 1.0;

/// Paths the window of "Excluir" lists before "and N more".
const DELETE_LIST: usize = 8;

/// Rows and head of the tree, `.ftree` of the mockup.
const TREE_ROW: f32 = style::TREE_ROW_HEIGHT;

/// The transfer queue takes at most a third of the column below the path
/// bar, as `.transfers { max-height: 33% }`, so a short column keeps the tree.
fn transfers_max_height(below_path: f32) -> f32 {
    (below_path / 3.0).max(0.0)
}

pub fn human_size(bytes: u64) -> String {
    human_size_in(crate::i18n::locale(), bytes)
}

/// The decimal separator follows the interface language: "1,5 MB" in
/// Portuguese, "1.5 MB" in English.
fn human_size_in(locale: crate::i18n::Locale, bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        return format!("{bytes} B");
    }
    let text = format!("{value:.1} {}", UNITS[unit]);
    match locale {
        crate::i18n::Locale::PtBr => text.replace('.', ","),
        crate::i18n::Locale::En => text,
    }
}

/// `AAAA-MM-DD HH:MM` in the local time zone, as the file manager shows
/// local files.
fn date(modified: Option<u32>) -> String {
    date_in(modified, &chrono::Local)
}

/// `AAAA-MM-DD HH:MM UTC`, for the hint: the server's logs may be in UTC.
fn date_utc(modified: Option<u32>) -> String {
    let date = date_in(modified, &chrono::Utc);
    if date.is_empty() { date } else { format!("{date} UTC") }
}

fn date_in<Zone: chrono::TimeZone>(modified: Option<u32>, zone: &Zone) -> String
where
    Zone::Offset: std::fmt::Display,
{
    modified
        .and_then(|seconds| chrono::DateTime::from_timestamp(i64::from(seconds), 0))
        .map(|time| time.with_timezone(zone).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn mode_string(mode: u32) -> String {
    (0..9).map(|bit| if mode & (1 << (8 - bit)) != 0 { ['r', 'w', 'x'][bit % 3] } else { '-' }).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_drag_label_past_the_edge_stays_inside_the_window() {
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let label = |x: f32, y: f32| egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(120.0, 24.0));
        assert_eq!(keep_inside(label(900.0, 650.0), window), label(680.0, 576.0));
        assert_eq!(keep_inside(label(-40.0, -10.0), window), label(0.0, 0.0));
        assert_eq!(keep_inside(label(100.0, 100.0), window), label(100.0, 100.0));
    }

    #[test]
    fn a_copy_dropped_back_is_known_by_its_real_folder() {
        let folder = std::env::temp_dir().join(format!("trinect-in-folder-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("drag-0")).unwrap();
        let file = folder.join("drag-0").join("log.txt");
        std::fs::write(&file, b"x").unwrap();
        let spelled_apart = folder.join("drag-0").join("..").join("drag-0").join("log.txt");
        assert!(lies_under(&file, &folder));
        assert!(lies_under(&spelled_apart, &folder.join(".")));
        assert!(!lies_under(&std::env::temp_dir().join("other.txt"), &folder));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    use super::*;

    #[test]
    fn names_with_a_slash_or_nothing_are_refused() {
        assert!(valid_name("relatorio 2026.txt") && valid_name(" .config "));
        for name in ["", "  ", "a/b", "/", ".", ".."] {
            assert!(!valid_name(name), "{name:?}");
        }
        let rename = |name: &str| Dialog::Rename { path: "/home/ops/a.txt".into(), name: name.into() };
        assert!(rename("b.txt").ready() && !rename("a.txt").ready() && !rename("x/y").ready());
    }

    #[test]
    fn transfer_problems_follow_the_language() {
        use transfer::Problem;
        let missing = Problem::Missing("/srv/app.log".into());
        assert_eq!(problem(&missing), "/srv/app.log não existe no servidor");
        let changed = Problem::LocalChanged { done: 16, total: 8 };
        assert!(problem(&changed).contains("arquivo local mudou"), "{}", problem(&changed));
        let short = Problem::Incomplete { done: 3, total: 8 };
        assert_eq!(problem(&short), "3 de 8 bytes recebidos");
        let denied = Problem::Refused(trinect_ssh::SftpRefusal::Denied);
        assert_ne!(problem(&denied), denied.to_string());
        // A reconnect inside the queue fails with an SSH error, worded by the
        // app like any other.
        let timeout = Problem::Ssh(std::sync::Arc::new(trinect_ssh::Error::Timeout("10.0.0.1:22".into())));
        assert_eq!(problem(&timeout), "tempo esgotado ao conectar em 10.0.0.1:22");
    }

    #[test]
    fn the_tilde_is_the_home_folder() {
        assert_eq!(expand_home("~", Some("/home/ops")), "/home/ops");
        assert_eq!(expand_home("~/logs", Some("/home/ops")), "/home/ops/logs");
        assert_eq!(expand_home("~/logs", Some("/")), "/logs");
        assert_eq!(expand_home("~ops", Some("/home/ops")), "~ops");
        assert_eq!(expand_home("~/logs", None), "~/logs");
        assert_eq!(expand_home("/etc", Some("/home/ops")), "/etc");
    }

    #[test]
    fn the_time_left_reads_in_the_largest_unit() {
        assert_eq!(time_left(0.2), "1 s");
        assert_eq!(time_left(59.0), "59 s");
        assert_eq!(time_left(61.0), "2 min");
        assert_eq!(time_left(3900.0), "1 h 05 min");
    }

    #[test]
    fn quotes_paths_for_the_shell_only_when_needed() {
        assert_eq!(shell_quote("/var/log/syslog"), "/var/log/syslog");
        assert_eq!(shell_quote("/tmp/a b"), "'/tmp/a b'");
        assert_eq!(shell_quote("/tmp/it's"), r"'/tmp/it'\''s'");
        assert_eq!(shell_quote("/tmp/$HOME;rm"), "'/tmp/$HOME;rm'");
        // Ctrl+U, CR, LF and ESC would reach the line editor as keys.
        assert_eq!(shell_quote("/tmp/a\x15id > /tmp/pwned\r"), r"$'/tmp/a\x15id > /tmp/pwned\x0d'");
        assert_eq!(shell_quote("/tmp/a\nb\x1b[201~c"), r"$'/tmp/a\x0ab\x1b[201~c'");
        assert_eq!(shell_quote("/tmp/it's\\\x7f"), r"$'/tmp/it\'s\\\x7f'");
        assert_eq!(shell_quote("/tmp/\u{85}"), r"$'/tmp/\xc2\x85'");
    }

    #[test]
    fn a_short_column_keeps_two_thirds_for_the_tree() {
        assert_eq!(transfers_max_height(120.0), 40.0);
        assert_eq!(transfers_max_height(900.0), 300.0);
        assert_eq!(transfers_max_height(-8.0), 0.0);
    }

    #[test]
    fn formats_sizes_modes_and_dates() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1536), "1,5 KB");
        assert_eq!(human_size(1 << 30), "1,0 GB");
        // The comma used to show with the interface in English too.
        assert_eq!(human_size_in(crate::i18n::Locale::En, 1536), "1.5 KB");
        assert_eq!(human_size_in(crate::i18n::Locale::PtBr, 1536), "1,5 KB");
        assert_eq!(mode_string(0o754), "rwxr-xr--");
        assert_eq!(date_utc(Some(0)), "1970-01-01 00:00 UTC");
        assert_eq!(date_utc(None), "");
        // Shown in the local zone; a server in UTC used to look 3 hours
        // ahead in Brasília.
        let brasilia = chrono::FixedOffset::west_opt(3 * 3600).unwrap();
        assert_eq!(date_in(Some(0), &brasilia), "1969-12-31 21:00");
        assert_eq!(date_in(None, &brasilia), "");
    }

    #[test]
    fn the_shell_is_the_oldest_process_with_its_tag() {
        assert_eq!(
            shell_cwd("812 /var/log\n790 /home/ops/app\nx /tmp\n900 \n"),
            Some((790, "/home/ops/app".into()))
        );
        assert_eq!(shell_cwd(""), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_folder_of_a_known_shell_is_read_until_it_ends() {
        let mut child =
            std::process::Command::new("sleep").arg("30").current_dir(std::env::temp_dir()).spawn().unwrap();
        let read = |pid: u32| {
            let output =
                std::process::Command::new("sh").arg("-c").arg(pid_cwd_command(pid)).output().unwrap();
            shell_cwd(&String::from_utf8_lossy(&output.stdout))
        };
        let dir = std::env::temp_dir().canonicalize().unwrap();
        assert_eq!(read(child.id()), Some((child.id(), dir.display().to_string())));
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(read(child.id()), None);
    }

    #[test]
    fn a_wayland_session_is_told_drops_do_not_arrive() {
        assert!(!wayland_session([None, None]));
        assert!(!wayland_session([Some("".into()), None]), "the XWayland workaround");
        assert!(wayland_session([Some("wayland-0".into()), None]));
        assert!(wayland_session([None, Some("5".into())]));
    }

    #[test]
    fn the_tree_opens_in_the_start_folder_of_the_catalog() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let ctx = egui::Context::default();
        let mut column = offline_column(&runtime, &ctx);
        let start = SftpStart { dir: "/var/log".into(), sort: Sort::Modified, ascending: false };
        column.set_start(Some(start.clone()), Some("Filiais".into()));
        column.reply(Reply::Home("/home/ops".into()));
        assert_eq!(column.path.as_deref(), Some("/var/log"));
        assert_eq!(column.home.as_deref(), Some("/home/ops"));
        assert_eq!(column.sort, (Sort::Modified, false));
        assert!(column.columns[1], "the date the tree is sorted by is shown");
        assert!(!column.follow_terminal, "the shell would take the tree home");

        column.apply(&ctx, Action::PinStart(StartPin::Group("Filiais".into(), start.clone())));
        assert_eq!(column.take_start_pin(), Some(StartPin::Group("Filiais".into(), start)));
        assert_eq!(column.take_start_pin(), None);
    }

    #[test]
    fn the_tree_follows_a_shell_without_osc_7() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let ctx = egui::Context::default();
        let mut column = offline_column(&runtime, &ctx);
        column.root = Some("/".into());
        column.set_shell_tag(Some("aba-1".into()));
        let probed = |tag: &str, found: Option<(u32, &str)>| Reply::ShellDir {
            tag: tag.into(),
            found: Ok(found.map(|(pid, cwd)| (pid, cwd.to_string()))),
        };

        column.reply(probed("aba-1", Some((812, "/var/log"))));
        assert_eq!((column.path.as_deref(), column.shell_pid), (Some("/var/log"), Some(812)));
        // An answer about the shell of a tab no longer active is dropped.
        column.reply(probed("aba-0", Some((700, "/etc"))));
        assert_eq!(column.path.as_deref(), Some("/var/log"));
        // The shell went away: it is looked for again among the processes.
        column.reply(probed("aba-1", None));
        assert_eq!((column.shell_pid, column.no_proc), (None, false));
        // Not found among them either: a server without /proc.
        column.reply(probed("aba-1", None));
        assert!(column.no_proc);
        column.set_shell_tag(Some("aba-2".into()));
        assert!(!column.no_proc, "another shell is looked for");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_shell_folder_is_found_by_its_tag() {
        let dir = std::env::temp_dir();
        let tag = format!("teste-{}", std::process::id());
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .current_dir(&dir)
            .env(crate::terminal::SHELL_TAG, &tag)
            .spawn()
            .unwrap();
        let output =
            std::process::Command::new("sh").arg("-c").arg(shell_cwd_command(&tag)).output().unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        let found = shell_cwd(&String::from_utf8_lossy(&output.stdout));
        // Processes of other users are skipped quietly: the server merges
        // what the loop prints on stderr into the output of the command.
        assert_eq!(String::from_utf8_lossy(&output.stderr), "");
        assert_eq!(found.map(|(_, cwd)| std::path::PathBuf::from(cwd)), Some(dir.canonicalize().unwrap()));
    }

    #[test]
    fn a_log_is_followed_and_a_packed_one_paged() {
        assert_eq!(follow_command("/var/log/syslog"), "tail -F -n 200 -- /var/log/syslog");
        assert_eq!(follow_command("/var/log/a b.1.GZ"), "gzip -dc -- '/var/log/a b.1.GZ' | less");
    }

    #[test]
    fn the_viewer_drops_a_cut_line_and_keeps_matches() {
        let mut viewer = Viewer::new("/a.log".into(), b"meia linha\nERRO um\nok\nerro dois", true);
        assert_eq!(viewer.text, "ERRO um\nok\nerro dois");
        viewer.search = "erro".into();
        assert_eq!(viewer.matching(), "ERRO um\nerro dois");
        assert_eq!(Viewer::new("/a".into(), b"inteiro\n", false).text, "inteiro\n");
    }

    #[test]
    fn local_names_do_not_overwrite_existing_files() {
        let dir = std::env::temp_dir().join(format!("trinect-unique-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unique_local(&dir, "a.txt", &[]), dir.join("a.txt"));
        std::fs::write(dir.join("a.txt"), "").unwrap();
        std::fs::write(dir.join("a (2).txt"), "").unwrap();
        assert_eq!(unique_local(&dir, "a.txt", &[]), dir.join("a (3).txt"));
        std::fs::write(dir.join(".bashrc"), "").unwrap();
        assert_eq!(unique_local(&dir, ".bashrc", &[]), dir.join(".bashrc (2)"));
        // The download writes `<name>.part`, which may be a file of the user.
        std::fs::write(dir.join("app.log.part"), "").unwrap();
        assert_eq!(unique_local(&dir, "app.log", &[]), dir.join("app (2).log"));
        // Another download of the same name, still in the queue.
        assert_eq!(unique_local(&dir, "b.log", &[dir.join("b.log")]), dir.join("b (2).log"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_of_one_folder_that_meet_locally_stay_apart() {
        let dir = std::env::temp_dir().join(format!("trinect-listing-{}", std::process::id()));
        let targets = listing_targets(&dir, ["a\\b", "a_b", "..", "c"].into_iter());
        let paths: Vec<_> =
            targets.iter().map(|target| target.as_ref().map(|(_, path)| path.clone())).collect();
        assert_eq!(paths, [Some(dir.join("a_b")), Some(dir.join("a_b (2)")), None, Some(dir.join("c"))]);
    }

    #[cfg(windows)]
    #[test]
    fn queued_names_differing_in_case_are_taken_on_windows() {
        let dir = std::env::temp_dir().join(format!("trinect-case-{}", std::process::id()));
        // `/a/App.log` queued, then `/b/app.log`: NTFS holds one of them.
        assert_eq!(unique_local(&dir, "app.log", &[dir.join("App.log")]), dir.join("app (2).log"));
        // `a:b` is made `a_b` on Windows, the name of the other file.
        let name = safe_local_name("a:b").unwrap();
        assert_eq!(unique_local(&dir, &name, &[dir.join("A_B")]), dir.join("a_b (2)"));
    }

    #[test]
    fn remote_names_stay_inside_the_local_folder() {
        for windows in [false, true] {
            assert_eq!(local_name("relatorio.txt", windows).as_deref(), Some("relatorio.txt"));
            assert_eq!(local_name("../x", windows).as_deref(), Some(".._x"));
            assert_eq!(local_name("/etc/x", windows).as_deref(), Some("_etc_x"));
            assert_eq!(local_name("..\\..\\x", windows).as_deref(), Some(".._.._x"));
            for refused in ["", ".", "..", "a\0b"] {
                assert_eq!(local_name(refused, windows), None, "{refused:?}");
            }
        }
        assert_eq!(local_name("C:x", true).as_deref(), Some("C_x"));
        // `Path` parses a drive prefix on a Windows host whatever the flag says,
        // so the Unix rule for `C:x` only holds where the Unix parser runs.
        if !cfg!(windows) {
            assert_eq!(local_name("C:x", false).as_deref(), Some("C:x"));
        }
        assert_eq!(local_name("a.bat. ", true).as_deref(), Some("a.bat"));
        assert_eq!(local_name("...", true), None);
        assert_eq!(local_name("con.txt", true).as_deref(), Some("_con.txt"));
        assert_eq!(local_name("COM1", true).as_deref(), Some("_COM1"));
        assert_eq!(local_name("console.txt", true).as_deref(), Some("console.txt"));
        assert_eq!(local_name("con.txt", false).as_deref(), Some("con.txt"));
    }

    #[test]
    fn uploads_keep_the_folder_structure() {
        let dir = std::env::temp_dir().join(format!("trinect-upload-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("pasta/sub")).unwrap();
        std::fs::write(dir.join("pasta/a.txt"), "a").unwrap();
        std::fs::write(dir.join("pasta/sub/b.txt"), "b").unwrap();
        let remotes: Vec<String> = upload_requests(&dir.join("pasta"), "/tmp")
            .unwrap()
            .into_iter()
            .map(|request| request.remote)
            .collect();
        assert_eq!(remotes, ["/tmp/pasta/a.txt", "/tmp/pasta/sub/b.txt"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A column on a port nobody listens on, as no test reaches a server.
    fn offline_column(runtime: &tokio::runtime::Runtime, ctx: &egui::Context) -> SftpColumn {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let config = trinect_ssh::Config { port, ..trinect_ssh::Config::new("127.0.0.1", "ops").unwrap() };
        let link = Arc::new(Link::new(config, Arc::new(|_| Box::pin(async { false }))));
        SftpColumn::new(link, runtime.handle().clone(), ctx)
    }

    fn file(path: &str) -> Entry {
        Entry {
            name: sftp::file_name(path).to_string(),
            path: path.to_string(),
            kind: EntryKind::File,
            symlink: false,
            size: 1,
            modified: Some(0),
            mode: Some(0o644),
            uid: None,
            gid: None,
        }
    }

    #[test]
    fn a_channel_closed_by_the_server_is_reopened_and_a_refusal_shown() {
        use russh_sftp::{client::error::Error as SftpError, protocol};
        let closed = trinect_ssh::Error::Sftp(SftpError::UnexpectedBehavior("session closed".into()));
        assert!(listed("/srv".into(), Err(closed)).is_err());

        let denied = trinect_ssh::Error::Sftp(SftpError::Status(protocol::Status {
            id: 1,
            status_code: protocol::StatusCode::PermissionDenied,
            error_message: String::new(),
            language_tag: String::new(),
        }));
        let reply = listed("/root".into(), Err(denied));
        assert!(matches!(reply, Ok(Reply::Listed(path, Err(_))) if path == "/root"));

        let reply = listed("/srv".into(), Ok(vec![file("/srv/a.txt")]));
        assert!(matches!(reply, Ok(Reply::Listed(_, Ok(entries))) if entries.len() == 1));
    }

    #[test]
    fn the_tree_keeps_its_scroll_when_the_column_is_maximized() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let ctx = egui::Context::default();
        let mut column = offline_column(&runtime, &ctx);
        let files = (0..300).map(|index| file(&format!("/f{index:03}"))).collect();
        column.root = Some("/".into());
        column.dirs.insert("/".into(), Listing::Loaded(files));
        column.selection.focus("/f250");
        column.reveal = true;
        // The side panel and the central one of the session, by their ids.
        let frame = |column: &mut SftpColumn, place: &str| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0))),
                ..egui::RawInput::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                ui.push_id(place, |ui| column.show(ui));
            });
            output.textures_delta.clear();
        };
        for _ in 0..30 {
            frame(&mut column, "side");
        }
        let revealed = column.tree_offset.y;
        assert!(revealed > 0.0);
        frame(&mut column, "maximized");
        assert_eq!(column.tree_offset.y, revealed);
        frame(&mut column, "side");
        assert_eq!(column.tree_offset.y, revealed);
    }
}
