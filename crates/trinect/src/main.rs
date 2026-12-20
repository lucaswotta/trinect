// A release build on Windows opens no console window next to the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod address;
mod bar;
mod catalog;
mod catalog_list;
mod catalog_view;
mod color_picker;
mod components;
mod connection_form;
mod credentials;
mod detect;
#[cfg(windows)]
mod drag_out;
mod failure;
mod fonts;
mod form;
mod grab;
mod host_key;
mod http;
mod i18n;
mod icons;
mod import;
mod import_view;
mod keyboard;
mod link;
mod local_vault;
mod logging;
mod machine_summary;
mod mcp;
mod menu;
mod migrate;
mod multi_run;
mod multi_view;
mod notices;
mod open_queue;
mod opener;
mod port_check;
mod ports;
mod prefs;
mod publish_view;
mod renderer;
mod screens;
mod service_help;
mod session_layout;
mod settings_view;
mod sftp;
mod shortcuts;
mod shortcuts_view;
mod shown;
mod single_instance;
mod snapshot;
mod ssh_import_view;
mod style;
mod tab_drag;
mod tabs;
mod target;
mod team;
mod team_publish;
mod team_seal;
mod terminal;
mod theme;
mod theme_editor;
mod update;
mod vault;
mod vnc_files;
mod vnc_view;
mod wall;
mod window_chrome;

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use eframe::egui;
use tokio::net::TcpStream;
use tokio::runtime::Runtime;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use trinect_rfb::{Config, Event, ReconnectPolicy, Session, TlsConfig, Transport};
use trinect_ssh::{HostKeyPrompt, Link, UnknownHostKey, known_hosts};

use crate::catalog::{Catalog, Connection, GroupCredential, SavedCommand, Services};
use crate::catalog_list::UndoStack;
use crate::catalog_view::{CatalogAction, CatalogView, RowState, controls};
use crate::connection_form::{ConnectionForm, FormResult};
use crate::fonts::MonoFont;
use crate::form::ConnectForm;
use crate::grab::KeyboardGrab;
use crate::i18n::t;
use crate::icons::Icon;
use crate::machine_summary::MachineSummary;
use crate::notices::{Kind as NoticeKind, Notices};
use crate::prefs::{Language, Preferences};
use crate::settings_view::SettingsView;
use crate::sftp::{SftpColumn, StartPin};
use crate::tabs::{CtrlHold, TabId, Tabs};
use crate::target::{Jump, Secrets, Target};
use crate::terminal::{TerminalColumn, TerminalSettings};
use crate::vault::{Change, Secret};
use crate::vnc_view::VncView;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The VNC server as the SSH server reaches it.
const TUNNEL_HOST: &str = "localhost";
/// Leaves room for a new SSH login within one RFB reconnect attempt (2 s).
const TUNNEL_OPEN_TIMEOUT: Duration = Duration::from_secs(1);
const CATALOG_FILE: &str = "catalog.toml";
const PREFERENCES_FILE: &str = "preferences.toml";
const EXPORT_FILE: &str = "trinect-catalogo.toml";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Before the console is attached: the AI client gives its own pipes
    // as standard input and output.
    if args.first().is_some_and(|arg| arg == "mcp") {
        return mcp::server::run();
    }
    #[cfg(all(windows, not(debug_assertions)))]
    if !args.is_empty() {
        // Without a console of its own the app writes the version and the
        // argument errors to the console it was started from.
        // SAFETY: AttachConsole takes a process id and fails harmlessly
        // when the parent has no console.
        unsafe {
            windows_sys::Win32::System::Console::AttachConsole(
                windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
            )
        };
    }
    if args.len() == 1 && args[0] == "--version" {
        println!("trinect {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let runtime = Runtime::new().expect("failed to start the Tokio runtime");
    // Before anything reads the folders: preferences, known_hosts, logs.
    let migration = migrate::run();
    // The log starts before the folders are checked, so the preference is
    // read here once more; a file that cannot be read keeps the default.
    let verbose_log =
        config_dir().is_some_and(|dir| Preferences::load(&dir.join(PREFERENCES_FILE)).0.verbose_log);
    // Without the copy the new folder would start empty and the next start
    // would no longer copy the old one, so nothing is saved this time.
    let config_dir = config_dir().filter(|dir| !migration.failed_into(dir));
    // Argument errors and the usage text come before the window, in the
    // language of the preferences.
    if let Some(dir) = &config_dir {
        i18n::set_locale(i18n::Locale::of(Preferences::load(&dir.join(PREFERENCES_FILE)).0.language));
    }
    // The desktop entry's `%u` is empty when the app opens without a link.
    let args = if args == [link::FLAG] { Vec::new() } else { args };
    // A link comes from a click, with no console to read an error in: the
    // window shows what is wrong with it.
    let opening_link = link::in_args(&args).map(str::to_owned);
    let quick = if args.is_empty() || opening_link.is_some() {
        None
    } else {
        match ConnectForm::from_args(args.clone()) {
            Ok(parsed) => Some(parsed),
            Err(message) => {
                eprintln!("{message}\n{}", form::usage());
                std::process::exit(2);
            }
        }
    };
    // After the arguments are checked, so a mistyped command line gets its
    // error here instead of reaching the window already open.
    let incoming = match single_instance::claim(&args, runtime.handle()) {
        single_instance::Start::Handed => return ExitCode::SUCCESS,
        single_instance::Start::First(incoming) => Some(incoming),
        single_instance::Start::Alone => None,
    };
    // Only now: opening the log turns the earlier files over, which a start
    // that hands its command line on would do to the running instance.
    logging::init(verbose_log);
    if incoming.is_none() {
        log::warn!("instance.alone");
    }
    for failed in &migration.failed {
        log::error!("{} -> {}: {}", failed.from.display(), failed.to.display(), failed.error);
    }
    if let Some(dir) = &config_dir {
        local_vault::init(dir);
    }
    // Taken by the first renderer that gets as far as creating the app; a
    // renderer that fails before that leaves it for the next one.
    let startup = Cell::new(Some((runtime, config_dir, quick, opening_link, incoming)));
    let mut last_error = String::new();
    for &attempt in renderer::ORDER {
        let mut options = native_options();
        attempt.apply(&mut options);
        let run = std::panic::catch_unwind(AssertUnwindSafe(|| {
            eframe::run_native(
                "Trinect",
                options,
                Box::new(|cc| {
                    let (runtime, config_dir, quick, opening_link, incoming) =
                        startup.take().expect("the app is created once");
                    log::info!("renderer: {}", renderer::describe(cc));
                    let mut app = Trinect::new(runtime, config_dir);
                    if let Some(incoming) = &incoming {
                        incoming.attach(cc);
                    }
                    app.incoming = incoming;
                    app.report_migration(&migration);
                    style::apply(&cc.egui_ctx);
                    app.sync_theme(&cc.egui_ctx);
                    // The terminal family must exist before the first frame; the
                    // chosen font replaces it once the installed fonts are read.
                    let _ = fonts::install(&cc.egui_ctx, None);
                    app.read_fonts(&cc.egui_ctx);
                    if let Some(url) = opening_link {
                        app.open_link(&cc.egui_ctx, &url);
                    }
                    if let Some((form, connect_now)) = quick {
                        app.quick = Some(form);
                        if connect_now {
                            app.start_quick_connect(&cc.egui_ctx);
                        }
                    }
                    Ok(Box::new(app))
                }),
            )
        }));
        last_error = match run {
            Ok(Ok(())) => return ExitCode::SUCCESS,
            Ok(Err(error)) => error.to_string(),
            // The panic hook has written the message and the backtrace.
            Err(payload) => panic_message(payload.as_ref()),
        };
        log::error!("renderer {attempt:?}: {last_error}");
        // The app was running: the failure is not one of drawing the first
        // frame, and another renderer would start it a second time.
        let state = startup.take();
        let created = state.is_none();
        startup.set(state);
        if created {
            break;
        }
    }
    start_failed(&last_error);
    ExitCode::FAILURE
}

fn native_options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("trinect")
            // The app id names the .desktop file, so the dock shows its icon.
            .with_app_id("io.github.lucaswotta.Trinect")
            .with_icon(app_icon())
            // Opens maximized; the size is what restoring it gives.
            .with_inner_size([1280.0, 860.0])
            .with_maximized(true)
            .with_min_inner_size([style::WINDOW_MIN_WIDTH, 480.0])
            .with_decorations(false),
        ..Default::default()
    }
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic".to_owned())
}

/// A release build on Windows has no console, so without a message box a
/// start that fails looks like a click that did nothing.
fn start_failed(error: &str) {
    let folder = logging::dir().map_or_else(String::new, |dir| dir.display().to_string());
    let message = t!("app-start-failed", error = error, folder = folder);
    eprintln!("{message}");
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let text = wide(&message);
        let caption = wide(&t!("app-start-failed-title"));
        // SAFETY: both strings end in a NUL and outlive the call.
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), MB_OK | MB_ICONERROR) };
    }
}

/// `$XDG_CONFIG_HOME/trinect` on Linux, `%APPDATA%\trinect` on Windows,
/// the same folder as the `known_hosts`.
fn config_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|dirs| dirs.config_dir().join("trinect"))
}

/// A target ready to open, or a catalog connection whose secrets are read
/// from the vault first.
enum PendingTarget {
    Ready(Box<Target>),
    /// The services given, when the catalog asked for only some of them,
    /// are the columns the session shows; the login and the tunnel stay.
    FromVault(Box<Connection>, Option<target::Jump>, Option<Services>),
}

/// The SSH connection of a session, kept for the terminal and SFTP.
struct SshLink {
    link: Arc<Link>,
}

struct OpenSession {
    name: String,
    /// `user@host:port` of SSH, or `host:port` of VNC, for the header.
    address: String,
    services: Services,
    vnc: Option<(Session, Box<VncView>)>,
    ssh: Option<SshLink>,
    terminal: Option<TerminalColumn>,
    sftp: Option<SftpColumn>,
    columns: Columns,
    /// The forwards, the `auto` ones started on connect; `None` without SSH.
    ports: Option<ports::Ports>,
    /// The host of the SSH login, where a `-R` listens.
    host: String,
    /// The jump the SSH login goes through.
    jump: Option<target::Jump>,
    /// Through the SSH tunnel, the VNC port and the SSH port, with VNC.
    vnc_route: Option<(bool, u16, u16)>,
    /// Why the screen of the connection is not in this session: the login
    /// worked and VNC did not open.
    vnc_failed: Option<String>,
    /// Why the terminal and SFTP of the connection are not in this
    /// session: the screen opened and the SSH login did not.
    ssh_failed: Option<SshFailed>,
    /// Read once after the SSH login, when the preferences ask for it.
    summary: Option<machine_summary::MachineSummary>,
}

impl OpenSession {
    /// The screen alone coming back would leave the shells and the file
    /// list that went down with the host, as after a reboot.
    fn host_back(&mut self) {
        if let Some(terminal) = &mut self.terminal {
            terminal.reopen_lost();
        }
        if let Some(sftp) = &mut self.sftp {
            sftp.refresh();
        }
    }
}

/// The SSH login that did not open in a session that has its screen.
struct SshFailed {
    reason: String,
    /// The server refused the login, as opposed to not answering.
    refused: bool,
    password_tried: bool,
}

/// Which session columns are minimized.
#[derive(Default)]
struct Columns {
    sftp: bool,
    vnc: bool,
    ssh: bool,
    /// Stacked in the last frame, for the slack of `session_layout`.
    stacked: bool,
    /// The column F6 moved to last, 0 to 2 as in `COLUMN_TITLES`.
    focus: usize,
    /// Width side by side and height stacked each divider set, 0 until
    /// one is moved.
    widths: [f32; 3],
    heights: [f32; 3],
    /// The default layout of the preferences when the session opened,
    /// for the dividers not moved yet.
    defaults: prefs::Layout,
    /// The maximized column and which were minimized before it.
    maximized: Option<(usize, [bool; 3])>,
}

/// The release key matters only while the screen is shown and may take
/// the keyboard: in view-only nothing is captured.
fn takes_keyboard(view: Option<&VncView>, minimized: bool) -> bool {
    view.is_some_and(|view| !view.view_only) && !minimized
}

/// Applies a maximize asked in a column bar; showing or minimizing a
/// column by hand ends the maximized layout, as `toggleCol` of the mockup.
fn settle_maximized(columns: &mut Columns, before: [bool; 3], request: Option<usize>) {
    let now = [columns.sftp, columns.vnc, columns.ssh];
    if let Some(position) = request {
        [columns.sftp, columns.vnc, columns.ssh] =
            session_layout::toggle_maximized(now, &mut columns.maximized, position);
    } else if now != before {
        columns.maximized = None;
    }
}

/// Drops the host key questions no login waits for any more: a stopped
/// batch or a closed tab ended it, and its answer would go nowhere.
fn drop_abandoned(questions: &mut VecDeque<(UnknownHostKey, oneshot::Sender<bool>)>) {
    questions.retain(|(_, reply)| !reply.is_closed());
}

/// Trusts every host key question waiting, each fingerprint to the log as
/// "Aceitar e gravar" writes it.
fn trust_waiting(questions: &mut VecDeque<(UnknownHostKey, oneshot::Sender<bool>)>) {
    for (question, reply) in questions.drain(..) {
        log::info!(
            "host_key.trusted {}:{} {} {}",
            question.host,
            question.port,
            question.algorithm,
            question.fingerprint
        );
        let _ = reply.send(true);
    }
}

/// The stored size of each position, or its default where none is stored.
fn stored_or(stored: [f32; 3], defaults: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|position| if stored[position] > 0.0 { stored[position] } else { defaults[position] })
}

enum Message {
    Connected(TabId, Box<OpenSession>),
    Failed(TabId, String),
    HostKey(UnknownHostKey, oneshot::Sender<bool>),
    /// The SSH server of the tab offered another key; the tab fails too.
    HostKeyChanged(TabId, Box<host_key::ChangedKey>),
    /// The SSH server refused the login of the tab; `true` when a password
    /// was tried. The tab fails too.
    LoginRefused(TabId, bool),
    Session(TabId, Event),
    /// The machine the SSH login of the tab reaches.
    Summary(TabId, machine_summary::MachineSummary),
    /// A vault operation in the background ended.
    Vault(Result<(), String>),
    Fonts(Vec<MonoFont>),
    /// A team sync ended: the team id, its part of the catalog when the
    /// sync started, and what came of it.
    TeamSynced(String, bool, Box<Catalog>, Result<Box<team::Synced>, String>),
    /// The team password typed for a team opened its sealed passwords, or
    /// not.
    TeamUnlocked(String, team_seal::Unlock),
    /// A group was published for a team: how many connections went.
    TeamPublished(String, Result<usize, String>),
}

/// The personal connections with the host of one of a team just joined,
/// offered to leave in its favor.
struct TeamMigrate {
    team: String,
    /// Each personal connection with the team connection it gives way to.
    pairs: Vec<(String, String)>,
}

/// The team password asked for a team file with sealed group passwords.
struct TeamPasswordAsk {
    /// Empty for a file imported as a copy, which names `import`.
    team: String,
    /// The file imported: its passwords go to the vault, the team
    /// password is not kept.
    import: Option<String>,
    locked: team_seal::Locked,
    /// The password kept in the vault no longer opens the file.
    changed: bool,
    typed: String,
    error: Option<String>,
    /// Opening it runs in the background: PBKDF2 takes a moment.
    opening: bool,
    focus: bool,
}

fn team_copy_notes(notes: &str, team: &str) -> String {
    let copied = t!("team-copied-note", team = team);
    if notes.is_empty() { copied } else { format!("{notes} {copied}") }
}

/// A session tab: connecting, then open.
struct Tab {
    name: String,
    /// The host it connects to, for the hint of the tab.
    host: String,
    /// The catalog connection it came from, to reopen it; `None` for a
    /// quick connection.
    connection: Option<String>,
    /// The quick connection form a failed tab keeps for "Try again"; the
    /// dialog closes when the connection fails.
    form: Option<ConnectForm>,
    state: TabState,
}

enum TabState {
    Connecting(JoinHandle<()>),
    Open(Box<OpenSession>),
    Failed(failure::Failure),
}

/// What a click on the failure screen asks for.
enum FailureClick {
    Retry,
    Edit,
    Copy,
}

/// What a click on the tab bar asks for.
enum TabClick {
    Catalog,
    /// The wall of this number.
    Wall(usize),
    CloseWall(usize),
    Activate(TabId),
    Close(TabId),
    /// Show or hide the groups sidebar: beside the session, or as the
    /// rail of the catalog.
    Sidebar,
    /// The "+" after the tabs: open a connection without leaving this one.
    Open,
    /// From the menu of a tab.
    Reconnect(TabId),
    Duplicate(TabId),
    CloseOthers(TabId),
    SaveQuick(TabId),
    /// Into a window of its own, or back into the tab bar of the main
    /// window.
    Detach(TabId),
    Attach(TabId),
    /// A tab held and let go somewhere else.
    Drop(tab_drag::Drag),
    /// The answers to closing a session window: close its sessions, or
    /// bring them back to the main window.
    CloseWindow(u64),
    AttachWindow(u64),
    /// A wall into a window of its own, or back to its tab.
    DetachWall(usize, Option<egui::Pos2>),
    AttachWall(usize),
}

/// The action of a notice of the status bar.
#[derive(Debug, Clone, PartialEq)]
enum NoticeAction {
    /// Opens the catalog connection again.
    Reopen(String),
    /// Undoes the last catalog change.
    Undo,
    /// Puts back the preferences replaced by "Restore default settings".
    RestorePrefs(Box<Preferences>),
    RestoreLayout(prefs::Layout),
    /// Opens the settings at "Atualizações".
    OpenUpdates,
    /// Copies a path the notice named.
    Copy(String),
    /// "Parar" of "Abrir todas": the connections still waiting stay closed.
    StopOpening,
}

struct ConfirmCommand {
    tab: TabId,
    command: SavedCommand,
    /// Name and `user@host:port` of the session, for the question.
    name: String,
    address: String,
}

/// Import or export of the catalog, with the file path being typed.
enum FileDialog {
    Import(String),
    /// The path typed, and the file found there once Export was clicked:
    /// a second click on the same path replaces it.
    Export(String, Option<PathBuf>),
}

/// The changed host key dialog, and the host being typed once "Remove the
/// old key" is asked.
struct KeyChanged {
    tab: TabId,
    name: String,
    key: host_key::ChangedKey,
    forget: Option<String>,
}

/// Sessions in a window of their own: a viewport of this process, so
/// their connections, transfers and terminal history stay as they are.
struct SessionWindow {
    key: u64,
    /// In the order of the window's tab bar; never empty while it lives.
    tabs: Vec<TabId>,
    active: TabId,
    /// No system shortcut capture: the platform grab belongs to the main
    /// window, and the keys reach the remote screen through egui.
    grab: Option<KeyboardGrab>,
    /// Where it opens; the builder keeps it, so moving the window later
    /// is not undone.
    place: prefs::WindowPlace,
    /// Where it is now, kept for its connections when they leave it.
    now: Option<prefs::WindowPlace>,
    /// Its close button was clicked: it asks what to do with the sessions.
    asking: bool,
}

impl SessionWindow {
    fn viewport(&self) -> egui::ViewportId {
        egui::ViewportId::from_hash_of(("session-window", self.key))
    }
}

fn wall_viewport(number: usize) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("wall-window", number))
}

/// The size of a session window the first time, in interface points.
const SESSION_WINDOW_SIZE: [f32; 2] = [1100.0, 720.0];

/// Where a new session window opens: under the pointer that dragged its
/// tab out, or where the connection's last window was if that is still on
/// a monitor (`shows` says `Some(false)` when it is not), in its size.
fn window_place(
    kept: Option<prefs::WindowPlace>,
    at: Option<egui::Pos2>,
    pixels_per_point: f32,
    shows: impl Fn(screens::Area) -> Option<bool>,
) -> prefs::WindowPlace {
    let [width, height] = kept.map_or(SESSION_WINDOW_SIZE, |kept| [kept.width, kept.height]);
    // The tab's title under the pointer, as if it were held.
    let (x, y) = match (at, kept.and_then(|kept| kept.x.zip(kept.y))) {
        (Some(at), _) => (Some(at.x - 60.0), Some(at.y - 18.0)),
        (None, Some((x, y))) => {
            let physical = |points: f32| (points * pixels_per_point).round() as i32;
            let area = screens::Area {
                x: physical(x),
                y: physical(y),
                width: physical(width),
                height: physical(height),
            };
            if shows(area) == Some(false) { (None, None) } else { (Some(x), Some(y)) }
        }
        (None, None) => (None, None),
    };
    prefs::WindowPlace { x, y, width, height }
}

fn app_icon() -> Arc<egui::IconData> {
    static ICON: std::sync::LazyLock<Arc<egui::IconData>> = std::sync::LazyLock::new(|| {
        Arc::new(
            eframe::icon_data::from_png_bytes(include_bytes!(
                "../assets/icon/io.github.lucaswotta.Trinect.png"
            ))
            .expect("embedded icon is a valid PNG"),
        )
    });
    Arc::clone(&ICON)
}

struct Trinect {
    runtime: Runtime,
    /// The TCP test of each machine, on request.
    checker: port_check::Checker,
    /// Input held for the next frame, after a click or Tab that moves the
    /// focus.
    deferred_input: Vec<egui::Event>,
    sessions: Tabs<Tab>,
    /// Sessions moved to a window of their own, out of the tab bar.
    windows: Vec<SessionWindow>,
    /// The key of the next session window.
    next_window: u64,
    /// The release the status bar already told about.
    update_told: Option<String>,
    /// Closing the main window with session windows open asks first.
    quit_asking: bool,
    quit_confirmed: bool,
    /// The tab shown in the last frame, to release the keyboard and set the
    /// window title when it changes.
    shown: Option<Option<TabId>>,
    ctrl: CtrlHold,
    config_dir: Option<PathBuf>,
    catalog: Catalog,
    /// `catalog.toml` and `preferences.toml`; `None` without a
    /// configuration folder.
    catalog_file: Option<catalog::Store<Catalog>>,
    prefs_file: Option<catalog::Store<Preferences>>,
    prefs: Preferences,
    saved_prefs: Preferences,
    /// The preferences whose save failed, not tried again every frame.
    prefs_failed: Option<Preferences>,
    catalog_view: CatalogView,
    /// Last screen of each VNC connection, drawn by the catalog grid.
    gallery: snapshot::Gallery,
    editor: Option<ConnectionForm>,
    group_credential: Option<connection_form::GroupCredentialForm>,
    /// The team passwords asked, one dialog at a time.
    team_password: VecDeque<TeamPasswordAsk>,
    publish: Option<publish_view::PublishForm>,
    /// The offers to take out personal copies, one dialog at a time.
    team_migrate: VecDeque<TeamMigrate>,
    /// Open while the quick connection dialog is shown.
    quick: Option<ConnectForm>,
    /// "Open a connection", the "+" of the tab bar.
    opener: Option<opener::Opener>,
    /// Why a session lacks the service clicked in its header.
    service_help: Option<service_help::ServiceHelp>,
    /// The tab of the quick connection dialog: the one it waits on while
    /// connecting, or the failed one it opens again. The dialog stays open
    /// until the tab connects, or fails for another cause than the login.
    quick_tab: Option<TabId>,
    /// The command lines of later starts of the app, handed to this one.
    incoming: Option<single_instance::Incoming>,
    /// The channel of `trinect mcp`, open while MCP is on.
    mcp: Option<mcp::channel::Listener>,
    /// The channel did not open; tried again when MCP is turned on again.
    mcp_failed: bool,
    /// The AI clients connected, by the name each gave.
    mcp_clients: BTreeMap<mcp::channel::ClientId, String>,
    /// The tabs `abrir_conexao` waits on.
    mcp_waits: Vec<mcp::OpenWait>,
    /// `aguardar` calls looking at a terminal.
    mcp_text_waits: Vec<mcp::TextWait>,
    /// Commands and typing waiting for Permitir, one question at a time.
    mcp_asks: VecDeque<mcp::Ask>,
    /// Tabs where the user allowed the AI's commands for the session.
    mcp_session_allowed: std::collections::HashSet<TabId>,
    /// The tabs whose screen the user let the AI see.
    mcp_screens: HashMap<TabId, mcp::ScreenGrant>,
    /// The task the user let in on each tab.
    mcp_tasks: HashMap<TabId, mcp::Task>,
    confirm_delete: Option<Vec<String>>,
    undo: UndoStack,
    /// The team being synced; one at a time, as `ui.syncing` of the mockup.
    team_syncing: Option<String>,
    /// `local.toml` of each team that loaded; a team missing here is
    /// `unloaded` and is not written.
    team_files: HashMap<String, catalog::Store<Catalog>>,
    /// Teams waiting for their sync, run one after the other; `true` when
    /// the user asked, so a sync that changed nothing still says so.
    team_queue: std::collections::VecDeque<(String, bool)>,
    file_dialog: Option<FileDialog>,
    import: Option<import_view::ImportWizard>,
    bulk: Option<import_view::BulkForm>,
    /// Host keys waiting for the user, one dialog at a time; each SSH
    /// handshake waits on its reply.
    host_key_questions: VecDeque<(UnknownHostKey, oneshot::Sender<bool>)>,
    /// The blocked connection of a changed host key.
    key_changed: Option<KeyChanged>,
    login_prompt: Option<credentials::LoginPrompt>,
    /// A folder picked in the SFTP tree of a session, with the id of its
    /// connection, to keep in the catalog.
    sftp_pin: Option<(String, StartPin)>,
    /// The connections of "Abrir todas" not opened yet.
    open_queue: open_queue::OpenQueue,
    /// The progress last shown of `open_queue`, so the notice changes only
    /// when it moves.
    open_progress_shown: Option<(usize, usize)>,
    /// A session whose disconnect would stop transfers, asked first
    /// (`closeSession` of the mockup), with what it would stop.
    close_prompt: Option<(TabId, Vec<String>)>,
    /// Sessions whose disconnect no longer asks.
    close_no_ask: std::collections::HashSet<TabId>,
    /// While a dialog is open: the widget focused before it, to give the
    /// focus back on closing.
    focus_before_dialog: Option<Option<egui::Id>>,
    /// The widget given the focus back last frame, asked once more.
    focus_returning: Option<egui::Id>,
    logins: HashMap<TabId, credentials::Attempt>,
    /// Passwords typed in the login prompt, by connection: they last until
    /// Trinect closes, and reach the vault only after a login works.
    session_passwords: HashMap<String, String>,
    notices: Notices<NoticeAction>,
    tx: mpsc::Sender<Message>,
    rx: mpsc::Receiver<Message>,
    /// Created on the first frame, when the window handle exists.
    grab: Option<KeyboardGrab>,
    /// The groups sidebar beside the sessions, off until Ctrl+B or the
    /// button before the tabs.
    session_side: bool,
    /// Live screens, only while the user keeps each wall open.
    walls: Vec<OpenWall>,
    /// The number of the wall whose tab is shown in place of the Catalog.
    wall_shown: Option<usize>,
    wall_ask: Option<wall::WallAsk>,
    multi: Option<multi_view::MultiWizard>,
    /// A saved command waiting for "Confirmar o comando".
    confirm_command: Option<ConfirmCommand>,
    /// Installed monospace fonts, once read in the background.
    fonts: Option<Vec<MonoFont>>,
    /// The terminal font family installed in egui.
    installed_font: Option<String>,
    /// The settings window over an open session.
    settings: Option<SettingsView>,
    /// The shortcut sheet of F1 is open.
    shortcut_sheet: bool,
    /// The window of "Importar do ~/.ssh/config".
    ssh_import: Option<ssh_import_view::SshImport>,
    /// The language the text is formatted in.
    language: Language,
    /// The app and terminal themes in use, to apply a change once.
    themes: Option<(theme::AppTheme, theme::TerminalTheme)>,
}

impl Trinect {
    fn new(runtime: Runtime, config_dir: Option<PathBuf>) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut problems = Vec::new();
        let mut team_files = HashMap::new();
        let mut legacy_removed = false;
        let (prefs, catalog, prefs_file, catalog_file) = match &config_dir {
            Some(dir) => {
                let (prefs_file, prefs, error) =
                    catalog::Store::<Preferences>::open(dir.join(PREFERENCES_FILE));
                problems.extend(error.map(|error| t!("app-file-unreadable", error = error)));
                let (catalog_file, mut catalog, error) =
                    catalog::Store::<Catalog>::open(dir.join(CATALOG_FILE));
                problems.extend(error.map(|error| t!("app-file-unreadable", error = error)));
                // Trinect 1.0 also read teams from git, sheets, lists at an
                // address and commands; only the team TOML is read now. Few
                // people used those, so they go without a notice.
                for source in catalog.teams.iter().filter(|source| source.is_legacy()) {
                    if let Err(error) = std::fs::remove_dir_all(team::dir(dir, &source.id))
                        && error.kind() != std::io::ErrorKind::NotFound
                    {
                        problems.push(error.to_string());
                    }
                    legacy_removed = true;
                }
                catalog.teams.retain(|source| !source.is_legacy());
                for index in 0..catalog.teams.len() {
                    let id = catalog.teams[index].id.clone();
                    match team::open_local(&team::dir(dir, &id)) {
                        Ok((file, part)) => {
                            team::attach(&mut catalog, &id, &part);
                            team_files.insert(id, file);
                        }
                        Err(error) => {
                            let name = &catalog.teams[index].name;
                            problems.push(t!("team-local-unreadable", team = name, error = error));
                            catalog.teams[index].unloaded = true;
                        }
                    }
                }
                (prefs, catalog, Some(prefs_file), Some(catalog_file))
            }
            None => (Preferences::default(), Catalog::default(), None, None),
        };
        i18n::set_locale(i18n::Locale::of(prefs.language));
        if config_dir.is_none() {
            problems.push(t!("app-no-config-dir"));
        }
        let mut notices = Notices::default();
        if !problems.is_empty() {
            notices.error(problems.join("; "), Instant::now());
        }
        let team_queue = catalog
            .teams
            .iter()
            .filter(|source| !source.unloaded)
            .map(|source| (source.id.clone(), false))
            .collect();
        let mut app = Self {
            runtime,
            checker: port_check::Checker::default(),
            deferred_input: Vec::new(),
            sessions: Tabs::default(),
            windows: Vec::new(),
            next_window: 0,
            update_told: None,
            quit_asking: false,
            quit_confirmed: false,
            shown: None,
            ctrl: CtrlHold::default(),
            config_dir,
            catalog,
            catalog_file,
            prefs_file,
            saved_prefs: prefs.clone(),
            prefs_failed: None,
            language: prefs.language,
            themes: None,
            settings: None,
            shortcut_sheet: false,
            ssh_import: None,
            prefs,
            catalog_view: CatalogView::default(),
            session_side: false,
            gallery: snapshot::Gallery::new(snapshot::default_dir()),
            editor: None,
            group_credential: None,
            team_password: VecDeque::new(),
            publish: None,
            team_migrate: VecDeque::new(),
            quick: None,
            opener: None,
            service_help: None,
            quick_tab: None,
            incoming: None,
            mcp: None,
            mcp_failed: false,
            mcp_clients: BTreeMap::new(),
            mcp_waits: Vec::new(),
            mcp_text_waits: Vec::new(),
            mcp_asks: VecDeque::new(),
            mcp_session_allowed: Default::default(),
            mcp_screens: HashMap::new(),
            mcp_tasks: HashMap::new(),
            confirm_delete: None,
            walls: Vec::new(),
            wall_shown: None,
            wall_ask: None,
            multi: None,
            confirm_command: None,
            undo: UndoStack::default(),
            team_syncing: None,
            team_files,
            team_queue,
            file_dialog: None,
            import: None,
            bulk: None,
            host_key_questions: VecDeque::new(),
            key_changed: None,
            login_prompt: None,
            sftp_pin: None,
            open_queue: open_queue::OpenQueue::default(),
            open_progress_shown: None,
            close_prompt: None,
            close_no_ask: std::collections::HashSet::new(),
            focus_before_dialog: None,
            focus_returning: None,
            logins: HashMap::new(),
            session_passwords: HashMap::new(),
            notices,
            tx,
            rx,
            grab: None,
            fonts: None,
            installed_font: None,
        };
        if legacy_removed {
            app.save_catalog();
        }
        app
    }

    /// Tells once that the folders of the former name were copied, or why
    /// one was not.
    fn report_migration(&mut self, report: &migrate::Report) {
        let now = Instant::now();
        if !report.copied.is_empty() {
            let folders: Vec<String> =
                report.copied.iter().map(|copied| copied.to.display().to_string()).collect();
            let first = folders[0].clone();
            let copy = notices::Action { label: t!("app-copy-path"), run: NoticeAction::Copy(first) };
            self.notices.push(
                NoticeKind::Info,
                t!("app-migrated", folders = folders.join(", ")),
                Some(copy),
                now,
            );
        }
        for failed in &report.failed {
            let text = t!(
                "app-migration-failed",
                from = failed.from.display().to_string(),
                to = failed.to.display().to_string(),
                error = failed.error.to_string()
            );
            self.notices.error(text, now);
        }
    }

    fn read_fonts(&self, ctx: &egui::Context) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.runtime.spawn_blocking(move || {
            let _ = tx.send(Message::Fonts(fonts::system_monospace()));
            ctx.request_repaint();
        });
    }

    /// Installs the terminal font of the preferences when it changed and
    /// the installed fonts are known.
    fn sync_terminal_font(&mut self, ctx: &egui::Context) {
        let Some(fonts) = &self.fonts else { return };
        if self.installed_font == self.prefs.terminal_font {
            return;
        }
        self.installed_font = self.prefs.terminal_font.clone();
        let chosen =
            self.prefs.terminal_font.as_ref().map(|family| fonts.iter().find(|font| &font.family == family));
        let result = match chosen {
            Some(None) => {
                Err(t!("app-font-missing", font = self.prefs.terminal_font.as_deref().unwrap_or_default()))
            }
            Some(Some(font)) => fonts::install(ctx, Some(font)),
            None => fonts::install(ctx, None),
        };
        if let Err(error) = result {
            let _ = fonts::install(ctx, None);
            self.notices.error(error, Instant::now());
        }
    }

    /// A language picked in the settings applies from the next frame on.
    fn sync_language(&mut self) {
        if self.language != self.prefs.language {
            self.language = self.prefs.language;
            i18n::set_locale(i18n::Locale::of(self.language));
        }
    }

    /// A theme picked or edited in the settings applies from the next
    /// frame on.
    fn sync_theme(&mut self, ctx: &egui::Context) {
        let chosen = self.prefs.app_theme();
        let terminal = self.prefs.terminal_theme_for(&chosen);
        let wanted = (chosen, terminal);
        if self.themes.as_ref() == Some(&wanted) {
            return;
        }
        let (chosen, terminal) = &wanted;
        ctx.set_visuals_of(chosen.egui_theme(), chosen.visuals());
        ctx.set_theme(chosen.egui_theme());
        theme::set_current(ctx, chosen.clone(), chosen.clone());
        terminal::palette::set_current(terminal.colors());
        ctx.request_repaint();
        self.themes = Some(wanted);
    }

    /// `catalog.toml` keeps only this person's connections; each team part
    /// goes to its own `local.toml`. Returns the teams whose `local.toml`
    /// could not be written.
    fn save_catalog(&mut self) -> Vec<String> {
        self.undo.settle(&self.catalog);
        let Some(file) = &mut self.catalog_file else { return Vec::new() };
        let personal = match file.save(&self.catalog.personal()) {
            Ok(saved) => {
                if let Some(merged) = saved.merged {
                    self.adopt_catalog(merged);
                }
                Ok(saved.kept)
            }
            Err(error) => Err(error),
        };
        let ids: Vec<String> = self.catalog.teams.iter().map(|source| source.id.clone()).collect();
        let teams = ids.iter().map(|id| self.save_team(id)).collect::<Vec<_>>();
        let failed =
            ids.iter().zip(&teams).filter(|(_, saved)| saved.is_err()).map(|(id, _)| id.clone()).collect();
        for saved in std::iter::once(personal).chain(teams) {
            match saved {
                Ok(kept) => self.notify_kept(kept),
                Err(error) => self.notices.error(t!("app-catalog-not-saved", error = error), Instant::now()),
            }
        }
        failed
    }

    /// Writes the `local.toml` of team `id`, merged first with what another
    /// window wrote there: the copy in memory may lack a connection that
    /// window synced, which the next sync here would publish as deleted.
    fn save_team(&mut self, id: &str) -> Result<Option<PathBuf>, String> {
        let Some(dir) = &self.config_dir else { return Ok(None) };
        if self.catalog.teams.iter().any(|source| source.id == id && source.unloaded) {
            return Ok(None);
        }
        let file = match self.team_files.entry(id.to_string()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(team::open_local(&team::dir(dir, id))?.0)
            }
        };
        let saved = file.save(&team::part(&self.catalog, id))?;
        if let Some(merged) = saved.merged {
            team::attach(&mut self.catalog, id, &merged);
        }
        Ok(saved.kept)
    }

    fn save_prefs_if_changed(&mut self) {
        // A failure is already in the status bar.
        if prefs_pending(&self.prefs, &self.saved_prefs, self.prefs_failed.as_ref()) {
            let _ = self.save_prefs();
        }
    }

    /// `saved_prefs` moves only once the file has them: after a failure
    /// the same preferences go again on the next change or on exit.
    fn save_prefs(&mut self) -> Result<(), String> {
        let Some(file) = &mut self.prefs_file else {
            self.saved_prefs = self.prefs.clone();
            return Ok(());
        };
        match file.save(&self.prefs) {
            Ok(saved) => {
                self.prefs_failed = None;
                self.saved_prefs = self.prefs.clone();
                if let Some(merged) = saved.merged {
                    self.saved_prefs = merged.clone();
                    self.prefs = merged;
                }
                self.notify_kept(saved.kept);
                Ok(())
            }
            Err(error) => {
                self.prefs_failed = Some(self.prefs.clone());
                self.notices.error(t!("app-settings-not-saved", error = error.as_str()), Instant::now());
                Err(error)
            }
        }
    }

    /// Takes the personal catalog merged with what another window wrote,
    /// with the team parts this window has in memory; `save_team` then
    /// merges each with its `local.toml`.
    fn adopt_catalog(&mut self, mut merged: Catalog) {
        for index in 0..merged.teams.len() {
            let id = merged.teams[index].id.clone();
            let part = match self.catalog.teams.iter().find(|known| known.id == id) {
                Some(known) if known.unloaded => Err(None),
                Some(_) => Ok(team::part(&self.catalog, &id)),
                None => match &self.config_dir {
                    Some(dir) => team::open_local(&team::dir(dir, &id))
                        .map(|(file, part)| {
                            self.team_files.insert(id.clone(), file);
                            part
                        })
                        .map_err(Some),
                    None => Ok(Catalog::default()),
                },
            };
            match part {
                Ok(part) => team::attach(&mut merged, &id, &part),
                Err(error) => {
                    let source = &mut merged.teams[index];
                    source.unloaded = true;
                    if let Some(error) = error {
                        let text = t!("team-local-unreadable", team = source.name.as_str(), error = error);
                        self.notices.error(text, Instant::now());
                    }
                }
            }
        }
        self.team_files.retain(|id, _| merged.teams.iter().any(|source| &source.id == id));
        self.catalog = merged;
    }

    /// Says where a file that did not load at startup was copied before
    /// the first save wrote over it.
    fn notify_kept(&mut self, kept: Option<PathBuf>) {
        let Some(kept) = kept else { return };
        let path = kept.display().to_string();
        let copy = notices::Action { label: t!("app-copy-path"), run: NoticeAction::Copy(path.clone()) };
        self.notices.push(NoticeKind::Warn, t!("app-file-kept", path = path), Some(copy), Instant::now());
    }

    /// Runs a vault operation off the UI thread; failures reach the status
    /// line.
    fn vault_task(&self, ctx: &egui::Context, work: impl FnOnce() -> Result<(), String> + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.runtime.spawn_blocking(move || {
            let _ = tx.send(Message::Vault(work()));
            ctx.request_repaint();
        });
    }

    /// Another start of the app brought its command line here: the window
    /// comes forward, and an address opens as a quick connection.
    fn open_handed(&mut self, ctx: &egui::Context) {
        let Some(incoming) = &self.incoming else { return };
        let handed: Vec<_> = std::iter::from_fn(|| incoming.try_recv()).collect();
        for args in handed {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            if !args.is_empty() {
                self.open_args(ctx, args);
            }
        }
    }

    /// A command line as at start: the quick connection dialog, connecting
    /// at once when it names an address. A new tab, never the failed one
    /// the dialog last came back from.
    fn open_args(&mut self, ctx: &egui::Context, args: Vec<String>) {
        if let Some(url) = link::in_args(&args) {
            return self.open_link(ctx, url);
        }
        match ConnectForm::from_args(args) {
            Ok((form, connect_now)) => {
                self.quick_tab = None;
                self.quick = Some(form);
                if connect_now {
                    self.start_quick_connect(ctx);
                }
            }
            Err(message) => self.notices.error(message, Instant::now()),
        }
    }

    /// A `trinect://` link: a catalog connection opens as from the catalog,
    /// or its tab comes forward when it is open; the link changes nothing
    /// in it. A host outside the catalog fills the quick connection dialog
    /// without connecting: Conectar there is the confirmation, and the
    /// password is typed there.
    fn open_link(&mut self, ctx: &egui::Context, url: &str) {
        let now = Instant::now();
        let link = match link::parse(url) {
            Ok(link) => link,
            Err(message) => {
                log::warn!("link.refused: {message}");
                return self.notices.error(message, now);
            }
        };
        if let Some(id) = link.find(&self.catalog.connections).map(|connection| connection.id.clone()) {
            let open = self.sessions.iter().find(|(_, tab)| tab.connection.as_deref() == Some(id.as_str()));
            match open.map(|(tab, _)| tab) {
                Some(tab) => self.sessions.activate(tab),
                None => self.open_connection(ctx, &id),
            }
            return;
        }
        let Some(host) = &link.host else { return self.notices.error(t!("link-unknown-id"), now) };
        self.notices.push(NoticeKind::Info, t!("link-review", host = host.as_str()), None, now);
        self.quick_tab = None;
        self.quick = Some(ConnectForm::from_link(&link));
    }

    fn start_quick_connect(&mut self, ctx: &egui::Context) {
        let Some(form) = &self.quick else { return };
        let mut target = match form.target() {
            Ok(target) => target,
            Err(message) => return self.notices.error(message, Instant::now()),
        };
        target.apply(&self.prefs);
        let (name, host) = (target.name.clone(), target.host.clone());
        let target = PendingTarget::Ready(Box::new(target));
        // A failed tab the dialog came back from opens again in place, and
        // so does a session that opened without its SSH login.
        let failed = self.quick_tab.filter(|id| match self.sessions.get(*id).map(|tab| &tab.state) {
            Some(TabState::Failed(_)) => true,
            Some(TabState::Open(session)) => session.ssh_failed.is_some(),
            _ => false,
        });
        let Some(id) = failed else {
            self.quick_tab = Some(self.start_connect(ctx, name, None, target));
            return;
        };
        let spawn = self.connect_task(ctx, target);
        if let Some(tab) = self.sessions.get_mut(id) {
            (tab.name, tab.host) = (name, host);
            tab.state = TabState::Connecting(spawn(id));
        }
        self.sessions.activate(id);
    }

    /// Closes the quick connection dialog; its tab keeps the form for
    /// "Try again" and "Edit".
    fn close_quick(&mut self) {
        let form = self.quick.take();
        if let Some(tab) = self.quick_tab.take().and_then(|id| self.sessions.get_mut(id)) {
            tab.form = form;
        }
    }

    /// Opens the quick connection dialog again with the form a tab kept.
    fn edit_quick(&mut self, id: TabId) {
        let Some(form) = self.sessions.get_mut(id).and_then(|tab| tab.form.take()) else { return };
        self.quick = Some(form);
        self.quick_tab = Some(id);
    }

    fn save_sftp_pin(&mut self) {
        let Some((id, pin)) = self.sftp_pin.take() else { return };
        let Some(connection) = self.catalog.get(&id).cloned() else { return };
        let dir = match &pin {
            StartPin::Connection(start) | StartPin::Group(_, start) => start.dir.clone(),
        };
        pin_sftp_start(&mut self.catalog, connection, pin);
        self.save_catalog();
        self.notices.push(NoticeKind::Ok, t!("sftp-start-saved", dir = dir), None, Instant::now());
    }

    fn open_connection(&mut self, ctx: &egui::Context, id: &str) {
        self.open_connection_only(ctx, id, None);
    }

    /// Opens what "Abrir todas" left waiting, up to `open_queue::BATCH`
    /// sessions connecting at once, and shows the progress with "Parar".
    fn pump_open_queue(&mut self, ctx: &egui::Context) {
        // After the first batch the screen stays where the user put it.
        let keep = self.open_queue.underway().then(|| self.sessions.active());
        // A login asked for waits for its answer, which a second would replace.
        while self.login_prompt.is_none() {
            let connecting =
                self.sessions.iter().filter(|(_, tab)| matches!(tab.state, TabState::Connecting(_))).count();
            let Some(id) = self.open_queue.next(connecting) else { break };
            self.open_connection(ctx, &id);
        }
        match keep {
            Some(Some(tab)) => self.sessions.activate(tab),
            Some(None) => self.sessions.show_catalog(),
            None => {}
        }
        let progress = self.open_queue.progress();
        if progress != self.open_progress_shown {
            // "Parar" must stay reachable for as long as the queue waits,
            // however long the batch takes to connect, and go with it.
            self.notices.withdraw(|run| matches!(run, NoticeAction::StopOpening));
            if let Some((started, total)) = progress {
                let stop = notices::Action { label: t!("open-many-stop"), run: NoticeAction::StopOpening };
                let text = t!("open-many-progress", started = started, total = total);
                self.notices.push_lasting(NoticeKind::Info, text, Some(stop), Instant::now());
            }
        }
        self.open_progress_shown = progress;
    }

    fn open_connection_only(&mut self, ctx: &egui::Context, id: &str, only: Option<Services>) {
        let Some(connection) = self.catalog.get(id).cloned() else { return };
        if credentials::missing_user(&connection) {
            self.login_prompt = Some(credentials::LoginPrompt::user(&connection, None));
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|time| time.as_secs())
            .ok();
        self.catalog.upsert(Connection { last_used: now, ..connection.clone() });
        self.save_catalog();
        let name = connection.name.clone();
        let id = Some(connection.id.clone());
        let jump = target::Jump::resolve(&connection.ssh.jump, &self.catalog.connections);
        self.start_connect(ctx, name, id, PendingTarget::FromVault(Box::new(connection), jump, only));
    }

    /// Opens a tab for the session and shows it. `target` is ready (quick
    /// connection) or read from the vault in the background first (catalog).
    fn start_connect(
        &mut self,
        ctx: &egui::Context,
        name: String,
        connection: Option<String>,
        target: PendingTarget,
    ) -> TabId {
        let host = match &target {
            PendingTarget::Ready(target) => target.host.clone(),
            PendingTarget::FromVault(connection, _, _) => connection.host.clone(),
        };
        let spawn = self.connect_task(ctx, target);
        self.sessions.open_with(|tab| Tab {
            name,
            host,
            connection,
            form: None,
            state: TabState::Connecting(spawn(tab)),
        })
    }

    /// Opens the session again in the failed tab: the catalog connection as
    /// saved now, or the quick connection form the tab kept.
    fn retry_tab(&mut self, ctx: &egui::Context, id: TabId) {
        let Some(tab) = self.sessions.get_mut(id) else { return };
        let target = match &tab.connection.clone() {
            Some(connection) => match self.catalog.get(connection) {
                Some(connection) if credentials::missing_user(connection) => {
                    self.login_prompt = Some(credentials::LoginPrompt::user(connection, Some(id)));
                    return;
                }
                Some(connection) => PendingTarget::FromVault(
                    Box::new(connection.clone()),
                    target::Jump::resolve(&connection.ssh.jump, &self.catalog.connections),
                    None,
                ),
                None => return,
            },
            None => match tab.form.as_ref().map(ConnectForm::target) {
                Some(Ok(mut target)) => {
                    target.apply(&self.prefs);
                    PendingTarget::Ready(Box::new(target))
                }
                Some(Err(message)) => return self.notices.error(message, Instant::now()),
                None => return,
            },
        };
        let spawn = self.connect_task(ctx, target);
        if let Some(tab) = self.sessions.get_mut(id) {
            let state = std::mem::replace(&mut tab.state, TabState::Connecting(spawn(id)));
            remember_layout(&mut self.prefs.column_layouts, tab.connection.as_deref(), &state);
        }
    }

    /// Turns the tab into its failure screen; the session it held closes.
    fn fail(&mut self, id: TabId, stage: failure::Stage, reason: String) {
        let Some(tab) = self.sessions.get_mut(id) else { return };
        let state = std::mem::replace(&mut tab.state, TabState::Failed(failure::Failure::new(stage, reason)));
        let (name, connection) = (tab.name.clone(), tab.connection.clone());
        if let TabState::Connecting(task) = &state {
            task.abort();
        }
        // A session that drops before its tab closes keeps its columns too.
        remember_layout(&mut self.prefs.column_layouts, connection.as_deref(), &state);
        self.keep_snapshot(&name, connection.as_deref(), &state);
    }

    /// The task that opens the session of `target` for a tab.
    fn connect_task(
        &self,
        ctx: &egui::Context,
        target: PendingTarget,
    ) -> impl FnOnce(TabId) -> JoinHandle<()> + use<> {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let prompt = self.host_key_prompt(&ctx);
        let known_hosts = self.prefs.known_hosts_path();
        let options = VncOptions {
            jpeg_quality: self.prefs.jpeg_quality,
            compress_level: self.prefs.compress_level,
            reconnect: self.prefs.auto_reconnect,
            update_interval: None,
        };
        let release_key = self.prefs.release_key();
        let prefs = self.prefs.clone();
        let runtime = self.runtime.handle().clone();
        let typed_password = match &target {
            PendingTarget::FromVault(connection, ..) => self.session_passwords.get(&connection.id).cloned(),
            PendingTarget::Ready(_) => None,
        };
        move |tab| {
            runtime.spawn(async move {
                let loaded = match target {
                    PendingTarget::Ready(target) => Ok((*target, None)),
                    // The vault error is kept for the failure message: a missing
                    // password then explains a refused login.
                    PendingTarget::FromVault(connection, jump, only) => {
                        tokio::task::spawn_blocking(move || {
                            let (mut secrets, vault_error) =
                                Secrets::load(&connection.id, &connection.inherited_vaults);
                            if typed_password.is_some() {
                                secrets.ssh_password = typed_password;
                            }
                            Target::from_connection(&connection, &prefs, secrets, jump).map(|mut target| {
                                if let Some(only) = only {
                                    target.services = only;
                                }
                                (target, vault_error)
                            })
                        })
                        .await
                        .unwrap_or_else(|error| Err(error.to_string()))
                    }
                };
                let message = match loaded {
                    Ok((target, vault_error)) => {
                        match open_session(tab, target, prompt, known_hosts, options, release_key, &tx, &ctx)
                            .await
                        {
                            Ok(session) => Message::Connected(tab, Box::new(session)),
                            Err(error) => Message::Failed(
                                tab,
                                match vault_error {
                                    Some(vault) => format!("{error} ({vault})"),
                                    None => error,
                                },
                            ),
                        }
                    }
                    Err(error) => Message::Failed(tab, error),
                };
                let _ = tx.send(message);
                ctx.request_repaint();
            })
        }
    }

    /// The Open in the wall dialog for the picked connections that have VNC
    /// and are on no wall yet; `into` is the wall picked first.
    fn ask_wall(&mut self, ids: &[String], into: Option<usize>) {
        let walls = &self.walls;
        // In the order the catalog list shows, whatever order the picks came in.
        let candidates: Vec<_> = self
            .catalog_view
            .list_order(&self.catalog, ids)
            .iter()
            .filter_map(|id| self.catalog.get(id))
            .filter(|connection| {
                connection.services.vnc && !walls.iter().any(|wall| wall.view.contains(&connection.id))
            })
            .map(|connection| {
                let checked = self.checker.results.get(&connection.id);
                let up = checked.is_some_and(|result| result.state == port_check::CheckState::Up);
                let down = checked.filter(|result| result.state == port_check::CheckState::Down);
                let down = down.map(|result| {
                    let at = chrono::DateTime::from_timestamp(result.at as i64, 0)
                        .map(|at| at.with_timezone(&chrono::Local).format("%H:%M").to_string())
                        .unwrap_or_default();
                    t!("wall-down-at", at = at)
                });
                wall::Candidate {
                    id: connection.id.clone(),
                    name: connection.name.clone(),
                    host: connection.host.clone(),
                    tags: connection.tags.clone(),
                    down,
                    up,
                    checked: false,
                }
            })
            .collect();
        if candidates.is_empty() {
            let text = if walls.is_empty() { t!("wall-no-vnc") } else { t!("wall-already-in") };
            self.notices.error(text, Instant::now());
            return;
        }
        let skipped = ids.len() - candidates.len();
        let destinations = walls
            .iter()
            .filter(|wall| wall.view.len() < wall::WALL_MAX)
            .map(|wall| wall::Destination {
                number: wall.number,
                name: wall.name(),
                len: wall.view.len(),
                rate: wall.view.rate(),
            })
            .collect();
        let ask = wall::WallAsk::new(candidates, skipped, None, wall::WallRate::default());
        self.wall_ask = Some(ask.toward(destinations, into.or(self.wall_shown)));
    }

    /// The SSH connections of the open tabs, for "Executar em várias".
    fn open_sessions(&self) -> Vec<multi_view::OpenSession> {
        self.sessions
            .iter()
            .filter_map(|(_, tab)| {
                let id = tab.connection.clone()?;
                let ended = (tab_state(tab) == "lost").then(|| t!("multi-session-lost"));
                Some(multi_view::OpenSession { id, ended })
            })
            .collect()
    }

    fn multi_ui(&mut self, ctx: &egui::Context) {
        if self.multi.is_none() {
            return;
        }
        let sessions = self.open_sessions();
        let prompt = self.host_key_prompt(ctx);
        let handle = self.runtime.handle().clone();
        let Some(multi) = &mut self.multi else { return };
        match multi.show(ctx, &self.catalog, &sessions, &self.prefs, &handle, &prompt) {
            Some(multi_view::MultiAction::Close) => self.multi = None,
            Some(multi_view::MultiAction::Notice(text)) => {
                self.notices.push(notices::Kind::Ok, text, None, Instant::now())
            }
            None => {}
        }
    }

    /// `runSaved` of the mockup: a dangerous or marked command asks first.
    fn confirm_command_ui(&mut self, ctx: &egui::Context) {
        let Some(ask) = &self.confirm_command else { return };
        let words = multi_run::danger_words(&ask.command.command);
        let mut close = false;
        let mut run = false;
        let modal = components::dialog(ctx, egui::Id::unique("confirm-command"), style::DIALOG_M, |ui| {
            if components::dialog_header(ui, Icon::Alert, &t!("terminal-confirm-title"), None, true) {
                close = true;
            }
            components::dialog_body(ui, |ui| {
                let question = t!(
                    "terminal-confirm-question",
                    command = ask.command.name.as_str(),
                    name = ask.name.as_str()
                );
                ui.label(question);
                ui.weak(egui::RichText::new(&ask.address).font(style::monospace(style::TEXT_CAPTION)));
                components::fingerprint_box(ui, &ask.command.command);
                if words.is_empty() {
                    components::note(ui, &t!("terminal-confirm-marked"));
                } else {
                    let bold = t!("terminal-confirm-contains");
                    components::danger_box(ui, &bold, &words.join(", "), &t!("terminal-confirm-danger"));
                }
            });
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    if ui.add(components::button(t!("app-cancel"))).clicked() {
                        close = true;
                    }
                    let label = t!("terminal-confirm-run", name = ask.name.as_str());
                    if ui.add(components::danger(label)).clicked() {
                        run = true;
                    }
                },
            );
        });
        if modal.should_close() {
            close = true;
        }
        if !(run || close) {
            return;
        }
        let ask = self.confirm_command.take().expect("dialog shown");
        if run
            && let Some(Tab { state: TabState::Open(session), .. }) = self.sessions.get_mut(ask.tab)
            && let Some(column) = &mut session.terminal
        {
            column.type_command(&ask.command.command, true);
        }
    }

    fn wall_ask_ui(&mut self, ctx: &egui::Context) {
        let Some(ask) = &mut self.wall_ask else { return };
        let Some(open) = ask.show(ctx) else { return };
        let ask = self.wall_ask.take().expect("dialog shown");
        if !open {
            return;
        }
        let connections: Vec<_> = ask
            .checked()
            .iter()
            .filter_map(|id| self.catalog.get(id).cloned())
            .map(|connection| {
                let jump = target::Jump::resolve(&connection.ssh.jump, &self.catalog.connections);
                (connection, jump)
            })
            .collect();
        let number = match ask.target.filter(|number| self.walls.iter().any(|wall| wall.number == *number)) {
            Some(number) => number,
            None => {
                let used: Vec<usize> = self.walls.iter().map(|wall| wall.number).collect();
                let number = free_wall_number(&used);
                let prompt = self.host_key_prompt(ctx);
                let view = wall::WallView::new(self.runtime.handle().clone(), prompt, ask.rate);
                self.walls.push(OpenWall { number, view, window: None });
                number
            }
        };
        let Some(wall) = self.walls.iter_mut().find(|wall| wall.number == number) else { return };
        wall.view.add(ctx, connections, &self.prefs);
        self.catalog_view.clear_selection();
        if wall.window.is_some() {
            ctx.send_viewport_cmd_to(wall_viewport(number), egui::ViewportCommand::Focus);
            return;
        }
        self.sessions.show_catalog();
        self.wall_shown = Some(number);
    }

    /// Disconnects the screens of the wall `number`, and only them.
    fn close_wall(&mut self, number: usize) {
        let Some(index) = self.walls.iter().position(|wall| wall.number == number) else { return };
        let wall = self.walls.remove(index);
        let count = wall.view.len();
        self.keep_wall_pictures(wall.view.close());
        if self.wall_shown == Some(number) {
            self.wall_shown = None;
        }
        if count > 0 {
            self.notices.push(NoticeKind::Info, t!("wall-closed", count = count), None, Instant::now());
        }
    }

    /// A screen no window drew in the last pass asks for no frames until it
    /// is drawn again: a tab in the background, a minimized column.
    fn pause_hidden_screens(&self, ctx: &egui::Context) {
        for (_, tab) in self.sessions.iter() {
            if let TabState::Open(session) = &tab.state
                && let Some((vnc, view)) = &session.vnc
            {
                vnc.set_paused(view.shown.viewport(ctx).is_none());
            }
        }
    }

    /// The wall shown in place of the Catalog, if it is not in a window.
    fn shown_wall(&self) -> Option<&OpenWall> {
        self.walls.iter().find(|wall| Some(wall.number) == self.wall_shown && wall.window.is_none())
    }

    fn wall_ui(&mut self, ui: &mut egui::Ui, click: &mut Option<TabClick>, numbers: bool, number: usize) {
        let away = self.away();
        let view = BarView::main(&self.sessions, &away, self.wall_tabs(), numbers, None);
        tab_bar_panel(ui, &self.sessions, &view, click);
        self.wall_body(ui, number);
    }

    /// Each wall in a window of its own, with a way back to its tab.
    /// Closing the window brings it back too: the wall goes on.
    fn wall_windows_ui(&mut self, ctx: &egui::Context, click: &mut Option<TabClick>) {
        let windows: Vec<_> = self
            .walls
            .iter()
            .filter_map(|wall| wall.window.map(|place| (wall.number, place, wall.title())))
            .collect();
        for (number, place, title) in windows {
            self.wall_window_ui(ctx, click, number, place, &title);
        }
    }

    fn wall_window_ui(
        &mut self,
        ctx: &egui::Context,
        click: &mut Option<TabClick>,
        number: usize,
        place: prefs::WindowPlace,
        title: &str,
    ) {
        let mut builder = egui::ViewportBuilder::default()
            .with_title(t!("session-window-title", name = title))
            .with_app_id("io.github.lucaswotta.Trinect")
            .with_icon(app_icon())
            .with_inner_size([place.width, place.height])
            .with_min_inner_size([480.0, 320.0])
            .with_decorations(false);
        if let (Some(x), Some(y)) = (place.x, place.y) {
            builder = builder.with_position([x, y]);
        }
        ctx.show_viewport_immediate(wall_viewport(number), builder, |ui, _| {
            if ui.input(|input| input.viewport().close_requested()) {
                *click = Some(TabClick::AttachWall(number));
            }
            egui::Panel::top(egui::Id::unique(("wall-window-bar", number)))
                .exact_size(style::TAB_BAR_HEIGHT)
                .resizable(false)
                .frame(egui::Frame::NONE.fill(theme::current(ui.ctx()).panel.color32()))
                .show(ui, |ui| {
                    window_chrome::title_bar(ui, |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.add_space(style::SPACE_3);
                            if ui.add(components::button(t!("tab-menu-back")).icon(Icon::Home)).clicked() {
                                *click = Some(TabClick::AttachWall(number));
                            }
                        });
                    });
                });
            self.wall_body(ui, number);
            window_chrome::resize_edges(ui.ctx());
        });
    }

    fn wall_body(&mut self, ui: &mut egui::Ui, number: usize) {
        let ctx = ui.ctx().clone();
        let others: Vec<_> = self
            .catalog
            .connections
            .iter()
            .filter(|connection| connection.services.vnc)
            .map(|connection| (connection.id.clone(), connection.name.clone(), connection.host.clone()))
            .collect();
        let total_kb = (self.walls.len() > 1).then(|| self.walls.iter().map(|wall| wall.view.cost()).sum());
        let Some(wall) = self.walls.iter_mut().find(|wall| wall.number == number) else { return };
        let name = wall.name();
        let action = wall.view.show(ui, &self.prefs, &others, &name, total_kb);
        let pictures = wall.view.take_pictures();
        self.keep_wall_pictures(pictures);
        match action {
            Some(wall::WallAction::Close) => self.close_wall(number),
            Some(wall::WallAction::Open(id)) => self.open_connection(&ctx, &id),
            Some(wall::WallAction::Add(ids)) => self.ask_wall(&ids, Some(number)),
            None => {}
        }
    }

    /// The tabs of the walls not in a window, after the Catalog: title,
    /// hover text and whether it is shown.
    fn wall_tabs(&self) -> Vec<WallTab> {
        self.walls
            .iter()
            .filter(|wall| wall.window.is_none())
            .map(|wall| WallTab {
                number: wall.number,
                title: wall.title(),
                hint: t!("wall-tab-hint", name = wall.name(), summary = wall.view.summary()),
                close: t!("wall-tab-close", count = wall.view.len()),
                active: self.wall_shown == Some(wall.number) && self.sessions.active().is_none(),
            })
            .collect()
    }

    /// Hands the question to the UI thread and waits for the answer; closing
    /// the dialog any other way refuses the key.
    fn host_key_prompt(&self, ctx: &egui::Context) -> HostKeyPrompt {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        Arc::new(move |question| {
            let (reply, answer) = oneshot::channel();
            let _ = tx.send(Message::HostKey(question, reply));
            ctx.request_repaint();
            Box::pin(async move { answer.await.unwrap_or(false) })
        })
    }

    fn handle_messages(&mut self, ctx: &egui::Context) {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                Message::TeamSynced(id, asked, before, result) => {
                    self.team_synced(ctx, id, asked, *before, result.map(|synced| *synced))
                }
                Message::TeamUnlocked(id, unlock) => self.team_unlocked(id, unlock),
                Message::TeamPublished(group, result) => self.team_published(group, result),
                Message::Connected(id, session) => {
                    // A tab closed while connecting drops the session here.
                    let Some(tab) = self.sessions.get_mut(id) else { continue };
                    let mut session = session;
                    session.columns.defaults = tab
                        .connection
                        .as_ref()
                        .and_then(|id| self.prefs.column_layouts.get(id))
                        .copied()
                        .unwrap_or(self.prefs.layout);
                    let saved = tab.connection.as_ref().and_then(|id| self.catalog.get(id));
                    if let (Some(connection), Some((_, view))) = (saved, session.vnc.as_mut()) {
                        view.view_only = self.catalog.opens_view_only(connection);
                    }
                    if let Some(sftp) = &mut session.sftp {
                        // A team connection is not saved from here.
                        let personal = saved.filter(|connection| team::team_id(&connection.folder).is_none());
                        sftp.set_start(
                            saved.and_then(|connection| self.catalog.sftp_start(connection)).cloned(),
                            personal.map(|connection| connection.folder.clone()),
                        );
                    }
                    let pinned = tab.connection.as_ref().and_then(|id| self.prefs.pinned_layouts.get(id));
                    if let Some(pinned) = pinned {
                        let services = session.services;
                        let present = [services.sftp, services.vnc, services.ssh];
                        let minimized: [bool; 3] =
                            std::array::from_fn(|position| pinned.minimized[position] || !present[position]);
                        let columns = &mut session.columns;
                        [columns.sftp, columns.vnc, columns.ssh] = minimized;
                        columns.defaults = pinned.layout;
                    }
                    if let Some(failed) = &session.ssh_failed {
                        let reason = failed.reason.as_str();
                        let text = t!("session-ssh-failed", name = tab.name.as_str(), reason = reason);
                        self.notices.error(text, Instant::now());
                    }
                    if let Some(reason) = &session.vnc_failed {
                        let text =
                            t!("session-vnc-failed", name = tab.name.as_str(), reason = reason.as_str());
                        self.notices.error(text, Instant::now());
                    }
                    let failed = session.ports.as_ref().map(ports::Ports::errors).unwrap_or_default();
                    if !failed.is_empty() {
                        self.notices.error(failed.join(" "), Instant::now());
                    }
                    if self.prefs.machine_summary
                        && let Some(ssh) = &session.ssh
                    {
                        read_summary(&self.runtime, &self.tx, ctx, id, Arc::clone(&ssh.link));
                    }
                    tab.state = TabState::Open(session);
                    let connection = tab.connection.clone();
                    if let Some(attempt) = self.logins.remove(&id)
                        && attempt.keep
                        && let Some(connection) = connection
                        && let Some(password) = self.session_passwords.remove(&connection)
                    {
                        // An inherited login would read the group's password
                        // first; the prompt promised this one is for the
                        // connection.
                        let inherits = self
                            .catalog
                            .get(&connection)
                            .is_some_and(|saved| !saved.inherited_vaults.is_empty());
                        let secret = if inherits { Secret::SshOwnPassword } else { Secret::SshPassword };
                        let change = Change::Set(password);
                        self.vault_task(ctx, move || vault::apply(&connection, secret, &change));
                    }
                    // The tab keeps the form, to open the host again with
                    // a service it lacks.
                    if self.quick_tab == Some(id) {
                        self.close_quick();
                    }
                }
                Message::HostKey(question, reply) => self.host_key_questions.push_back((question, reply)),
                Message::LoginRefused(tab, password_tried) => self.login_refused(tab, password_tried),
                Message::HostKeyChanged(tab, key) => {
                    let name = self.sessions.get_mut(tab).map(|tab| tab.name.clone()).unwrap_or_default();
                    self.key_changed = Some(KeyChanged { tab, name, key: *key, forget: None });
                }
                Message::Failed(id, reason) => {
                    // A refused login keeps the dialog, to correct it; any
                    // other failure leaves the form with the tab.
                    let refused = self.quick.as_ref().is_some_and(|form| form.refused.is_some());
                    if self.quick_tab == Some(id) && !refused {
                        self.close_quick();
                    }
                    self.fail(id, failure::Stage::Open, reason);
                }
                Message::Vault(result) => {
                    if let Err(error) = result {
                        self.notices.error(error, Instant::now());
                    }
                }
                Message::Session(id, event) => self.session_event(ctx, id, event),
                Message::Summary(id, summary) => {
                    if let Some(Tab { state: TabState::Open(session), .. }) = self.sessions.get_mut(id) {
                        session.summary = Some(summary);
                    }
                }
                Message::Fonts(fonts) => self.fonts = Some(fonts),
            }
        }
    }

    fn session_event(&mut self, ctx: &egui::Context, id: TabId, event: Event) {
        if let Event::Disconnected(error) = event {
            let reason = match error {
                Some(error) => t!("app-disconnected", error = failure::vnc_error(&error)),
                None => t!("app-disconnected-by-server"),
            };
            // The terminal and SFTP do not ride on the VNC connection: only
            // the screen goes, its cause and "Reconectar" in the help of
            // the missing column.
            if let Some(Tab { state: TabState::Open(session), name, .. }) = self.sessions.get_mut(id)
                && session.ssh.is_some()
                && (session.terminal.is_some() || session.sftp.is_some())
            {
                let text = t!("session-vnc-lost", name = name.as_str(), reason = reason.as_str());
                self.notices.error(text, Instant::now());
                session.vnc = None;
                session.vnc_route = None;
                session.services.vnc = false;
                session.vnc_failed = Some(reason);
                return;
            }
            return self.fail(id, failure::Stage::Lost, reason);
        }
        let Some(Tab { state: TabState::Open(session), .. }) = self.sessions.get_mut(id) else { return };
        let Some((rfb, view)) = &mut session.vnc else { return };
        match event {
            Event::CutText(text) => view.remote_clipboard(ctx, text),
            Event::CutTextTooLong { length } => {
                let text = t!("vnc-cut-text-too-long", size = length.div_ceil(1 << 20));
                self.notices.push(NoticeKind::Warn, text, None, Instant::now());
            }
            Event::CursorChanged => view.cursor_changed(),
            Event::Files(event) => {
                view.files.event(rfb, event);
                for (kind, text) in view.files.take_notices() {
                    self.notices.push(kind, text, None, Instant::now());
                }
            }
            Event::Reconnecting { attempt, error, delay } => {
                view.files.reconnecting();
                view.status = Some(lost_reason(&failure::vnc_error(&error)));
                view.retry = Some((attempt, Instant::now() + delay));
            }
            Event::GaveUp { error, .. } => {
                view.status = Some(lost_reason(&failure::vnc_error(&error)));
                view.retry = None;
                view.gave_up = true;
            }
            Event::Reconnected { security, encrypted } => {
                // The header's lock shows the connection of now.
                (rfb.security, rfb.encrypted) = (security, encrypted);
                view.status = None;
                view.retry = None;
                view.gave_up = false;
                session.host_back();
            }
            Event::Disconnected(_) | Event::FramebufferUpdated | Event::Bell => {}
        }
    }

    /// Closes the tab by the user's choice. Dropping the session closes the
    /// input channel, which ends the writer task and with it the TCP
    /// connection or the tunnel; the SSH connection closes with the last
    /// reference to its link.
    fn close_tab(&mut self, id: TabId) {
        let Some(tab) = self.sessions.close(id) else { return };
        self.keep_snapshot(&tab.name, tab.connection.as_deref(), &tab.state);
        remember_layout(&mut self.prefs.column_layouts, tab.connection.as_deref(), &tab.state);
        match tab.state {
            TabState::Connecting(task) => task.abort(),
            TabState::Failed(_) => {}
            TabState::Open(_) => {
                let text = t!("app-session-closed", name = tab.name);
                self.notices.push(NoticeKind::Info, text, reopen(tab.connection), Instant::now());
            }
        }
    }

    /// Keeps the last picture of a closing VNC session for the catalog grid.
    fn keep_snapshot(&mut self, name: &str, connection: Option<&str>, state: &TabState) {
        let (Some(id), TabState::Open(session)) = (connection, state) else { return };
        let Some((vnc, _)) = &session.vnc else { return };
        let snapshot = {
            let fb = vnc.framebuffer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let (width, height) = (usize::from(fb.width()), usize::from(fb.height()));
            snapshot::Snapshot::from_framebuffer(fb.rgba(), width, height, snapshot::now())
        };
        self.save_snapshot(name, id, &snapshot);
    }

    /// The wall's screens leave their last picture on the catalog cards,
    /// like a closing session does.
    fn keep_wall_pictures(&mut self, pictures: Vec<(String, snapshot::Snapshot)>) {
        for (id, snapshot) in pictures {
            let name = self.catalog.get(&id).map_or_else(|| id.clone(), |connection| connection.name.clone());
            self.save_snapshot(&name, &id, &snapshot);
        }
    }

    fn save_snapshot(&mut self, name: &str, id: &str, snapshot: &snapshot::Snapshot) {
        if let Err(error) = self.gallery.save(id, snapshot) {
            let text = t!("app-snapshot-error", name = name, error = error.to_string());
            self.notices.push(NoticeKind::Error, text, None, Instant::now());
        }
    }

    /// A tunnel to a database stays in use while another tab is shown: the
    /// forwards of every session start again when their connection is
    /// replaced, not only those of the shown one.
    fn poll_ports(&mut self, ctx: &egui::Context) {
        for (_, tab) in self.sessions.iter_mut() {
            if let TabState::Open(session) = &mut tab.state
                && let Some(ports) = &mut session.ports
            {
                ports.poll(ctx);
            }
        }
    }

    /// Releases the keyboard and names the window after the shown tab when
    /// it changed since the last frame.
    fn follow_shown_tab(&mut self, ctx: &egui::Context) {
        let shown = self.sessions.active();
        if self.shown == Some(shown) {
            return;
        }
        self.shown = Some(shown);
        if let Some(grab) = &mut self.grab {
            // The screen that held the keyboard is no longer drawn and
            // cannot release it itself.
            grab.set_active(false);
        }
        let title = match self.sessions.active_mut() {
            Some((_, tab)) => format!("{} - Trinect", tab.name),
            None => "Trinect".into(),
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
    }

    /// `Ctrl+1` to `Ctrl+9` and the numbers shown while Ctrl is held. While
    /// the remote screen holds the keyboard, Ctrl belongs to it.
    fn tab_shortcuts(&mut self, ctx: &egui::Context) -> bool {
        const NUMBERS: [egui::Key; 9] = [
            egui::Key::Num1,
            egui::Key::Num2,
            egui::Key::Num3,
            egui::Key::Num4,
            egui::Key::Num5,
            egui::Key::Num6,
            egui::Key::Num7,
            egui::Key::Num8,
            egui::Key::Num9,
        ];
        let captured = self.grab.as_ref().is_some_and(KeyboardGrab::is_active);
        let held = !captured && ctx.input(|input| input.modifiers.command_only());
        let (numbers, wait) = self.ctrl.update(held, Instant::now());
        if let Some(wait) = wait {
            ctx.request_repaint_after(wait);
        }
        if captured {
            return false;
        }
        let keys = shortcuts::current(ctx);
        if !self.dialog_open() && ctx.input_mut(|input| keys.pressed(input, shortcuts::Action::Open)) {
            self.opener = Some(opener::Opener::default());
        }
        if !self.dialog_open()
            && ctx.input_mut(|input| keys.pressed(input, shortcuts::Action::Detach))
            && let Some(id) = self.sessions.active()
        {
            self.detach(ctx, id, None);
        }
        for (index, key) in NUMBERS.into_iter().enumerate() {
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, key)) {
                self.sessions.activate_number(index + 1);
            }
        }
        numbers
    }

    /// Keeps read-only team connections and groups as they are, as
    /// `readOnly` of the mockup; `None` when nothing is left to do.
    fn read_only_guard(&mut self, action: CatalogAction) -> Option<CatalogAction> {
        let catalog = &self.catalog;
        let read_only = |id: &String| catalog.get(id).is_some_and(|c| catalog.read_only(&c.folder));
        let warn = |notices: &mut Notices<NoticeAction>, text: String| {
            notices.push(NoticeKind::Warn, text, None, Instant::now())
        };
        let keep = |ids: Vec<String>, notices: &mut Notices<NoticeAction>| -> Vec<String> {
            let (fixed, free): (Vec<String>, Vec<String>) = ids.into_iter().partition(|id| read_only(id));
            if !fixed.is_empty() {
                warn(notices, t!("team-ro-left-out", count = fixed.len()));
            }
            free
        };
        match action {
            CatalogAction::Delete(ids) => {
                let ids = keep(ids, &mut self.notices);
                (!ids.is_empty()).then_some(CatalogAction::Delete(ids))
            }
            CatalogAction::Move(ids, folder) => {
                let ids = keep(ids, &mut self.notices);
                (!ids.is_empty()).then_some(CatalogAction::Move(ids, folder))
            }
            CatalogAction::RenameGroup(ref folder, _)
            | CatalogAction::DeleteFolder(ref folder, _)
            | CatalogAction::MoveGroup(ref folder, _)
            | CatalogAction::GroupColor(ref folder, _)
            | CatalogAction::NewFolder(ref folder)
                if catalog.read_only(folder) =>
            {
                warn(&mut self.notices, t!("team-ro-group"));
                None
            }
            CatalogAction::Denied(reason) => {
                warn(&mut self.notices, reason);
                None
            }
            action => Some(action),
        }
    }

    fn catalog_action(&mut self, ctx: &egui::Context, action: CatalogAction) {
        let Some(action) = self.read_only_guard(action) else { return };
        match action {
            CatalogAction::Open(id) => {
                // With a session of it open, its tab, not a second session.
                let open =
                    self.sessions.iter().find(|(_, tab)| tab.connection.as_deref() == Some(id.as_str()));
                match open.map(|(tab, _)| tab) {
                    Some(tab) => self.sessions.activate(tab),
                    None => self.open_connection(ctx, &id),
                }
            }
            CatalogAction::OpenOnly(id, services) => self.open_connection_only(ctx, &id, Some(services)),
            CatalogAction::OpenMany(ids) => {
                self.open_queue.push(ids);
                self.pump_open_queue(ctx);
            }
            CatalogAction::QuickConnect(target) => self.quick = Some(ConnectForm::quick(&target)),
            CatalogAction::New => {
                let mut folder = self.catalog_view.current_folder();
                if self.catalog.read_only(&folder) {
                    folder.clear();
                }
                let connection = Connection { folder, services: Services::ALL, ..Connection::new() };
                self.editor = Some(ConnectionForm::new(connection, true, &self.catalog.connections));
            }
            CatalogAction::Edit(id) => {
                if let Some(connection) = self.catalog.get(&id) {
                    let mut form = ConnectionForm::new(connection.clone(), false, &self.catalog.connections);
                    if let Some(team) = self.catalog.team_of(&connection.folder) {
                        let local = team::part(&self.catalog, &team.id);
                        let adjusted =
                            self.team_base(&team.id).is_ok_and(|base| team::adjusted(&base, &local, &id));
                        form = form.with_team(team.name.clone(), adjusted);
                    }
                    self.editor = Some(form);
                }
            }
            CatalogAction::Duplicate(id) => {
                let Some(original) = self.catalog.get(&id) else { return };
                let mut copy = Connection {
                    id: catalog::new_id(),
                    name: t!("app-copy-of", name = original.name.as_str()),
                    favorite: false,
                    last_used: None,
                    ..original.clone()
                };
                // A copy of a read-only team connection is the user's own.
                if let Some(source) = self.catalog.team_of(&original.folder) {
                    copy.name = original.name.clone();
                    copy.notes = team_copy_notes(&original.notes, &source.name);
                    copy.folder.clear();
                }
                let new_id = copy.id.clone();
                // As `duplicate` of the mockup: the copy opens in the editor.
                self.editor =
                    Some(ConnectionForm::new(copy.clone(), false, &self.catalog.connections).duplicated());
                self.catalog.upsert(copy);
                self.catalog_view.select(new_id.clone());
                self.save_catalog();
                self.vault_task(ctx, move || vault::copy_all(&id, &new_id));
            }
            CatalogAction::CopyToMine(id) => {
                let Some(original) = self.catalog.get(&id) else { return };
                let Some(source) = self.catalog.team_of(&original.folder) else { return };
                let copy = Connection {
                    id: catalog::new_id(),
                    folder: String::new(),
                    notes: team_copy_notes(&original.notes, &source.name),
                    ..original.clone()
                };
                let (new_id, name) = (copy.id.clone(), copy.name.clone());
                self.remember(ctx, Vec::new());
                self.catalog.upsert(copy);
                self.catalog_view.select(new_id.clone());
                self.save_catalog();
                self.vault_task(ctx, move || vault::copy_all(&id, &new_id));
                self.notify_undo(t!("team-copied-to-mine", name = name));
            }
            CatalogAction::CopyHost(host) => {
                ctx.copy_text(host.clone());
                self.notices.push(NoticeKind::Ok, t!("team-copied-host", host = host), None, Instant::now());
            }
            CatalogAction::Delete(ids) => self.confirm_delete = Some(ids),
            CatalogAction::Move(ids, folder) => {
                self.remember(ctx, Vec::new());
                let one = match ids.as_slice() {
                    [id] => self.catalog.get(id).map(|connection| connection.name.clone()),
                    _ => None,
                };
                for connection in &mut self.catalog.connections {
                    if ids.contains(&connection.id) {
                        connection.folder = folder.clone();
                    }
                }
                self.catalog.normalize();
                self.save_catalog();
                let target = self.catalog.folder_label(&folder);
                self.notify_undo(match one {
                    Some(name) if folder.is_empty() => t!("catalog-moved-out", name = name),
                    Some(name) => t!("catalog-moved-one", name = name, folder = target),
                    None if folder.is_empty() => {
                        t!("app-moved", count = ids.len(), folder = t!("catalog-ungrouped"))
                    }
                    None => t!("app-moved", count = ids.len(), folder = target),
                });
            }
            CatalogAction::MoveGroup(path, target) => {
                self.remember(ctx, Vec::new());
                let moved = catalog_list::moved_path(&path, &target);
                self.catalog.rename_folder(&path, &moved);
                self.follow_group(&path, &moved);
                self.save_catalog();
                self.notify_undo(t!("app-group-moved", name = moved));
            }
            CatalogAction::RenameGroup(path, renamed) => {
                self.remember(ctx, Vec::new());
                self.catalog.rename_folder(&path, &renamed);
                self.follow_group(&path, &renamed);
                self.save_catalog();
                self.notify_undo(t!("app-group-renamed", name = renamed));
            }
            CatalogAction::InheritCredentials(ids) => {
                self.remember(ctx, Vec::new());
                let ids: Vec<String> = ids
                    .into_iter()
                    .filter(|id| self.catalog.get(id).is_some_and(|c| !self.catalog.read_only(&c.folder)))
                    .collect();
                let count = self.catalog.inherit_group_credentials(&ids);
                self.save_catalog();
                self.notices.push(
                    NoticeKind::Info,
                    t!("catalog-inherit-credentials-done", count = count),
                    None,
                    Instant::now(),
                );
            }
            CatalogAction::Favorite(ids, on) => {
                for connection in &mut self.catalog.connections {
                    if ids.contains(&connection.id) {
                        connection.favorite = on;
                    }
                }
                self.save_catalog();
            }
            CatalogAction::GroupColor(folder, color) => {
                self.remember(ctx, Vec::new());
                let label = self.catalog.folder_label(&folder);
                match color {
                    Some(color) => self.catalog.folder_colors.insert(folder, catalog_list::to_hex(color)),
                    None => self.catalog.folder_colors.remove(&folder),
                };
                self.save_catalog();
                self.notify_undo(t!("catalog-color-changed", group = label));
            }
            CatalogAction::GroupViewOnly(folder, on) => {
                // An empty path would hold every connection, not a group.
                if folder.is_empty() {
                    return;
                }
                if on {
                    self.catalog.view_only_folders.insert(folder);
                } else {
                    self.catalog.view_only_folders.remove(&folder);
                }
                self.save_catalog();
            }
            CatalogAction::Tags(ids, add, remove) => {
                self.remember(ctx, Vec::new());
                for connection in &mut self.catalog.connections {
                    if ids.contains(&connection.id) {
                        connection.tags.retain(|tag| !remove.contains(tag));
                        for tag in &add {
                            if !connection.tags.contains(tag) {
                                connection.tags.push(tag.clone());
                            }
                        }
                    }
                }
                self.save_catalog();
                self.notify_undo(t!("catalog-tags-changed", count = ids.len()));
            }
            CatalogAction::CatalogLocation => match &self.config_dir {
                Some(dir) => {
                    if let Err(error) = settings_view::open_folder(dir) {
                        let path = dir.join(CATALOG_FILE).display().to_string();
                        let text = t!("catalog-where-failed", path = path, error = error);
                        self.notices.push(NoticeKind::Warn, text, None, Instant::now());
                    }
                }
                None => {
                    self.notices.push(NoticeKind::Info, t!("catalog-where-nowhere"), None, Instant::now())
                }
            },
            CatalogAction::Undo => self.undo_catalog(ctx),
            CatalogAction::SyncTeam(id) => self.sync_team(ctx, &id),
            CatalogAction::Denied(_) => {}
            CatalogAction::NewFolder(folder) => {
                self.catalog.folders.push(folder.clone());
                self.catalog.normalize();
                self.catalog_view.filter = catalog_list::Filter::Group(catalog::clean_folder(&folder));
                self.save_catalog();
            }
            CatalogAction::DeleteFolder(folder, destination) => {
                // The group passwords leave the vault once the undo expires,
                // as those of a deleted connection.
                let vaults = self
                    .catalog
                    .folder_credentials
                    .iter()
                    .filter(|(group, credential)| {
                        catalog::is_within(group, &folder) && !credential.id.is_empty()
                    })
                    .map(|(_, credential)| credential.vault_id())
                    .collect();
                self.remember(ctx, vaults);
                let name = folder.rsplit(catalog::FOLDER_SEPARATOR).next().unwrap_or(&folder).to_string();
                let target = if destination.is_empty() {
                    t!("catalog-ungrouped")
                } else {
                    self.catalog.folder_label(&destination)
                };
                let moved = self.catalog.delete_folder(&folder, &destination);
                // As `deleteGroup` of the mockup: the list follows the connections.
                if let catalog_list::Filter::Group(shown) = &self.catalog_view.filter
                    && catalog::is_within(shown, &folder)
                {
                    self.catalog_view.filter = if !destination.is_empty() {
                        catalog_list::Filter::Group(destination)
                    } else if moved > 0 {
                        catalog_list::Filter::Ungrouped
                    } else {
                        catalog_list::Filter::All
                    };
                }
                self.save_catalog();
                self.notify_undo(if moved > 0 {
                    t!("catalog-group-deleted-moved", name = name, count = moved, folder = target)
                } else {
                    t!("app-group-deleted", name = name)
                });
            }
            CatalogAction::Import => self.file_dialog = Some(FileDialog::Import(default_import_path())),
            CatalogAction::ImportFrom(source) => self.import = Some(import_view::ImportWizard::new(source)),
            CatalogAction::ImportSsh => {
                self.ssh_import = Some(ssh_import_view::SshImport::open(&self.catalog));
            }
            CatalogAction::Bulk => {
                let folder = match &self.catalog_view.filter {
                    catalog_list::Filter::Group(folder) => folder.clone(),
                    _ => String::new(),
                };
                self.bulk = Some(import_view::BulkForm::new(folder));
            }
            CatalogAction::Export => self.file_dialog = Some(FileDialog::Export(default_export_path(), None)),
            CatalogAction::Settings => self.settings = Some(SettingsView::new(&self.prefs)),
            CatalogAction::Publish(group) => {
                self.publish =
                    Some(publish_view::PublishForm::new(&self.catalog, &group, self.runtime.handle()));
            }
            CatalogAction::GroupCredential(group) => {
                self.group_credential =
                    Some(connection_form::GroupCredentialForm::new(&self.catalog, &group));
            }
            CatalogAction::CheckAll => self.check(port_check::Scope::All, false),
            CatalogAction::CheckGroup(folder) => self.check(port_check::Scope::Group(folder), false),
            CatalogAction::CheckScreens(folder) => {
                self.check(folder.map_or(port_check::Scope::All, port_check::Scope::Group), true)
            }
            CatalogAction::CheckScreen(id) => {
                let name = self.catalog.get(&id).map(|c| c.name.clone()).unwrap_or_default();
                self.check(port_check::Scope::One { id, name }, true)
            }
            CatalogAction::Wall(ids) => self.ask_wall(&ids, None),
            CatalogAction::Multi(folder) => {
                let groups =
                    folder.map_or_else(|| multi_view::ssh_groups(&self.catalog), |folder| vec![folder]);
                let source = multi_view::Source::Groups(groups);
                let sessions = self.open_sessions();
                self.multi = Some(multi_view::MultiWizard::new(source, None, &self.catalog, &sessions));
            }
            CatalogAction::CancelCheck => {
                if let Some((done, total)) = self.checker.cancel() {
                    let text = t!("app-check-cancelled", done = done, total = total);
                    self.notices.push(NoticeKind::Info, text, None, Instant::now());
                }
            }
        }
    }

    /// Puts team `id` in line for a sync the user asked for.
    fn sync_team(&mut self, ctx: &egui::Context, id: &str) {
        if self.team_syncing.as_deref() != Some(id) && !self.team_queue.iter().any(|(queued, _)| queued == id)
        {
            self.team_queue.push_back((id.to_string(), true));
        }
        self.next_team_sync(ctx);
    }

    /// Starts the next sync in line once the one running ended. The teams
    /// sync when the app opens and when the user asks, never on a timer.
    fn next_team_sync(&mut self, ctx: &egui::Context) {
        while self.team_syncing.is_none()
            && let Some((id, asked)) = self.team_queue.pop_front()
        {
            self.start_team_sync(ctx, &id, asked);
        }
    }

    fn start_team_sync(&mut self, ctx: &egui::Context, id: &str, asked: bool) {
        let Some(dir) = &self.config_dir else { return };
        let Some(source) = self.catalog.teams.iter().find(|source| source.id == id).cloned() else { return };
        let team_dir = team::dir(dir, id);
        if source.unloaded {
            let path = team::local_path(&team_dir).display().to_string();
            let copy = notices::Action { label: t!("app-copy-path"), run: NoticeAction::Copy(path.clone()) };
            let text = t!("team-local-not-synced", team = source.name, path = path);
            self.notices.push(NoticeKind::Error, text, Some(copy), Instant::now());
            return;
        }
        // What another window changed since joins the copy here first, or
        // the sync would drop it.
        match self.save_team(id) {
            Ok(kept) => self.notify_kept(kept),
            Err(error) => {
                return self
                    .notices
                    .error(t!("team-sync-failed", team = source.name, error = error), Instant::now());
            }
        }
        let local = team::part(&self.catalog, id);
        self.team_syncing = Some(id.to_string());
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        self.runtime.spawn_blocking(move || {
            let result = team::sync(&source, &team_dir, &local).map(|mut synced| {
                synced.unlock = team_seal::unlock(&source.id, synced.locked.as_ref(), None);
                synced
            });
            let _ = tx.send(Message::TeamSynced(source.id, asked, Box::new(local), result.map(Box::new)));
            ctx.request_repaint();
        });
    }

    fn team_synced(
        &mut self,
        ctx: &egui::Context,
        id: String,
        asked: bool,
        before: Catalog,
        result: Result<team::Synced, String>,
    ) {
        self.team_syncing = None;
        let Some(source) = self.catalog.teams.iter().find(|source| source.id == id) else { return };
        let name = source.name.clone();
        // A file with a seal comes in only once the team password opened
        // it: that is what tells it was not changed on the way.
        let result = result.and_then(|synced| match (synced.unlock.clone(), synced.locked.clone()) {
            (None | Some(team_seal::Unlock::Stored), _) => Ok(Some(synced)),
            (Some(team_seal::Unlock::Failed(error)), _) => Err(error),
            (Some(unlock), Some(locked)) => {
                self.ask_team_password(id.clone(), locked, unlock == team_seal::Unlock::WrongPassword);
                Ok(None)
            }
            (Some(_), None) => Ok(None),
        });
        match result {
            Ok(Some(synced)) => self.apply_team_sync(ctx, id, asked, before, synced),
            Ok(None) => {}
            Err(error) => {
                let text = t!("team-sync-failed", team = name.as_str(), error = error.as_str());
                if let Some(settings) = &mut self.settings {
                    settings.team_failed(&id, &error);
                }
                self.notices.error(text, Instant::now());
            }
        }
        self.next_team_sync(ctx);
    }

    /// Asks the team password of `team`, after the dialog already open for
    /// another team; a second ask for the same team takes its place.
    fn ask_team_password(&mut self, team: String, locked: team_seal::Locked, changed: bool) {
        if let Some(ask) = self.team_password.iter_mut().find(|ask| ask.team == team) {
            if !ask.opening {
                (ask.locked, ask.changed) = (locked, changed);
            }
            return;
        }
        self.team_password.push_back(TeamPasswordAsk {
            team,
            import: None,
            locked,
            changed,
            typed: String::new(),
            error: None,
            opening: false,
            focus: true,
        });
    }

    fn apply_team_sync(
        &mut self,
        ctx: &egui::Context,
        id: String,
        asked: bool,
        before: Catalog,
        synced: team::Synced,
    ) {
        let now = Instant::now();
        let Some(index) = self.catalog.teams.iter().position(|source| source.id == id) else { return };
        let name = self.catalog.teams[index].name.clone();
        // A change made here while the sync ran joins its result; the sync
        // itself wrote neither `local.toml` nor `base.toml`.
        let current = team::part(&self.catalog, &id);
        let mut merged = if current == before {
            synced.merged.clone()
        } else {
            Catalog::rebase(&before, &current, &synced.merged)
        };
        // A connection whose id is one of this person's, as in a catalog
        // exported and published as it was, stays the personal one: kept
        // in the team copy it would count as new at every sync.
        let elsewhere: std::collections::HashSet<&str> = self
            .catalog
            .connections
            .iter()
            .filter(|connection| team::team_id(&connection.folder) != Some(id.as_str()))
            .map(|connection| connection.id.as_str())
            .collect();
        merged.connections.retain(|connection| !elsewhere.contains(connection.id.as_str()));
        let changes = team::changes(&current, &merged);
        if merged != current {
            team::attach(&mut self.catalog, &id, &merged);
            // The steps before the sync would bring back what it replaced.
            let pending = self.undo.pending_deletes();
            self.purge(ctx, pending);
            self.undo = UndoStack::default();
        }
        let joined = self.catalog.teams[index].synced.is_none();
        self.catalog.teams[index].synced = Some(port_check::unix_now());
        let unsaved = self.save_catalog();
        // Only after `local.toml` holds the result: see `team::save_base`.
        // A failed write was already reported; the base stays where it was.
        if unsaved.contains(&id) {
            return;
        }
        if let Some(dir) = &self.config_dir
            && let Err(error) = team::save_base(&team::dir(dir, &id), &synced)
        {
            self.notices.error(t!("team-sync-failed", team = name, error = error), now);
            return;
        }
        if joined {
            let pairs = team::duplicates(&self.catalog, &id);
            if !pairs.is_empty() {
                self.team_migrate.retain(|offer| offer.team != id);
                self.team_migrate.push_back(TeamMigrate { team: id.clone(), pairs });
            }
        }
        let at = chrono::Local::now().format("%H:%M").to_string();
        let text = if changes.is_empty() {
            if !asked {
                return;
            }
            t!("team-synced-none", team = name, at = at)
        } else {
            t!(
                "team-synced",
                team = name,
                at = at,
                added = changes.added.len(),
                changed = changes.changed.len(),
                removed = changes.removed.len()
            )
        };
        self.notices.push(NoticeKind::Ok, text, None, now);
    }

    fn add_team(&mut self, ctx: &egui::Context, source: team::Source) {
        let id = source.id.clone();
        self.catalog.teams.push(source);
        self.save_catalog();
        self.sync_team(ctx, &id);
    }

    /// "Senha da equipe": asked once, when a team file brings sealed group
    /// passwords; kept in the vault and asked again only when it changes.
    fn team_password_ui(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.team_password.front_mut() else { return };
        let title = match &ask.import {
            Some(path) => t!("import-password-title", path = path.as_str()),
            None => match self.catalog.teams.iter().find(|source| source.id == ask.team) {
                Some(source) => t!("team-password-title", team = source.name.as_str()),
                None => {
                    self.team_password.pop_front();
                    return;
                }
            },
        };
        let (mut submit, mut later) = (false, false);
        let modal = components::dialog(ctx, egui::Id::unique("team-password"), style::DIALOG_S, |ui| {
            later = components::dialog_header(ui, Icon::Key, &title, None, true);
            components::dialog_body(ui, |ui| {
                let text = if ask.import.is_some() {
                    t!("import-password-text")
                } else if ask.changed {
                    t!("team-password-changed")
                } else {
                    t!("team-password-text")
                };
                ui.add(egui::Label::new(text).wrap());
                ui.add_space(style::SPACE_2);
                let edit = egui::TextEdit::singleline(&mut ask.typed)
                    .password(true)
                    .hint_text(t!("team-password-hint"))
                    .desired_width(f32::INFINITY);
                let field =
                    ui.add_enabled_ui(!ask.opening, |ui| components::field(ui, edit, ask.error.as_deref()));
                if std::mem::take(&mut ask.focus) {
                    field.inner.request_focus();
                }
                submit = field.inner.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            });
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    later |= ui.add(components::button(t!("team-password-later"))).clicked();
                    let open = components::primary(if ask.opening {
                        t!("team-password-opening")
                    } else {
                        t!("team-password-open")
                    });
                    submit |= ui.add_enabled(!ask.opening, open).clicked();
                },
            );
        });
        // While the password opens, the answer still has to find its ask.
        if (later || (modal.should_close() && !submit)) && !ask.opening {
            self.team_password.pop_front();
            return;
        }
        if !submit || ask.opening || ask.typed.is_empty() {
            return;
        }
        ask.opening = true;
        ask.error = None;
        let (team, locked, typed) = (ask.team.clone(), ask.locked.clone(), ask.typed.clone());
        let import = ask.import.is_some();
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        self.runtime.spawn_blocking(move || {
            let unlock = if import {
                team_seal::store_copy(&locked, &typed)
            } else {
                team_seal::unlock(&team, Some(&locked), Some(&typed)).unwrap_or(team_seal::Unlock::Stored)
            };
            let _ = tx.send(Message::TeamUnlocked(team, unlock));
            ctx.request_repaint();
        });
    }

    fn team_unlocked(&mut self, id: String, unlock: team_seal::Unlock) {
        let Some(index) = self.team_password.iter().position(|ask| ask.team == id) else { return };
        let ask = &mut self.team_password[index];
        ask.opening = false;
        ask.focus = true;
        match unlock {
            team_seal::Unlock::Stored if ask.import.is_some() => {
                self.team_password.remove(index);
                self.notices.push(NoticeKind::Ok, t!("import-password-stored"), None, Instant::now());
            }
            team_seal::Unlock::Stored => {
                self.team_password.remove(index);
                // The file comes in now that the password checked it.
                self.team_queue.push_back((id.clone(), false));
                let name = self
                    .catalog
                    .teams
                    .iter()
                    .find(|source| source.id == id)
                    .map(|source| source.name.clone());
                let text = t!("team-password-stored", team = name.unwrap_or_default());
                self.notices.push(NoticeKind::Ok, text, None, Instant::now());
            }
            team_seal::Unlock::NoPassword | team_seal::Unlock::WrongPassword => {
                ask.typed.clear();
                ask.error = Some(t!("team-password-wrong"));
            }
            team_seal::Unlock::Failed(error) => ask.error = Some(error),
        }
    }

    fn publish_ui(&mut self, ctx: &egui::Context) {
        let Some(form) = &mut self.publish else { return };
        match form.show(ctx, self.runtime.handle(), &self.catalog) {
            publish_view::PublishResult::Open => return,
            publish_view::PublishResult::Cancel => {
                self.publish = None;
                return;
            }
            publish_view::PublishResult::Publish => {}
        }
        let (group, publish, typed) = (form.group().to_string(), form.publish(), form.typed().to_string());
        let machine = self.catalog.get(&publish.connection).cloned().map(|connection| {
            let jump = Jump::resolve(&connection.ssh.jump, &self.catalog.connections);
            (connection, jump)
        });
        if !publish.connection.is_empty() && machine.is_none() {
            form.failed(t!("publish-needs-target"));
            return;
        }
        let part = team_publish::team_catalog(&self.catalog, &group, &publish.commands);
        self.catalog.publish.insert(group.clone(), publish.clone());
        self.save_catalog();
        let job = team_publish::Job { publish, part, machine, prefs: self.prefs.clone(), typed };
        let prompt = self.host_key_prompt(ctx);
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        self.runtime.spawn(async move {
            let result = team_publish::run(job, prompt).await;
            let _ = tx.send(Message::TeamPublished(group, result));
            ctx.request_repaint();
        });
    }

    fn team_published(&mut self, group: String, result: Result<usize, String>) {
        let Some(form) = self.publish.as_mut().filter(|form| form.group() == group) else { return };
        match result {
            Ok(count) => {
                let path = form.publish().path;
                self.publish = None;
                let text =
                    t!("publish-done", count = count, group = self.catalog.folder_label(&group), path = path);
                self.notices.push(NoticeKind::Ok, text, None, Instant::now());
            }
            Err(error) => form.failed(error),
        }
    }

    /// The first sync of a team found personal connections with the host
    /// of one of it: removing them is offered once, as one step to undo.
    fn team_migrate_ui(&mut self, ctx: &egui::Context) {
        const SHOWN: usize = 8;
        let Some(migrate) = self.team_migrate.front() else { return };
        let Some(source) = self.catalog.teams.iter().find(|source| source.id == migrate.team) else {
            self.team_migrate.pop_front();
            return;
        };
        let pairs: Vec<(String, String)> = migrate
            .pairs
            .iter()
            .filter(|(mine, theirs)| self.catalog.get(mine).is_some() && self.catalog.get(theirs).is_some())
            .cloned()
            .collect();
        if pairs.is_empty() {
            self.team_migrate.pop_front();
            return;
        }
        let rows: Vec<String> = pairs
            .iter()
            .take(SHOWN)
            .filter_map(|(mine, theirs)| {
                let (mine, theirs) = (self.catalog.get(mine)?, self.catalog.get(theirs)?);
                let group = if mine.folder.is_empty() {
                    t!("editor-no-group")
                } else {
                    self.catalog.folder_label(&mine.folder)
                };
                Some(t!(
                    "team-migrate-row",
                    mine = mine.name.as_str(),
                    group = group,
                    theirs = theirs.name.as_str()
                ))
            })
            .collect();
        let title = t!("team-migrate-title", team = source.name.as_str());
        let team_name = source.name.clone();
        let mut answer = None;
        let modal = components::dialog(ctx, egui::Id::unique("team-migrate"), style::DIALOG_M, |ui| {
            if components::dialog_header(ui, Icon::Users, &title, None, true) {
                answer = Some(false);
            }
            components::dialog_body(ui, |ui| {
                ui.add(egui::Label::new(t!("team-migrate-text", count = pairs.len())).wrap());
                let mut list = rows.join("\n");
                if pairs.len() > SHOWN {
                    list = format!("{list}\n{}", t!("team-migrate-more", count = pairs.len() - SHOWN));
                }
                components::fingerprint_box(ui, &list);
            });
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    if ui.add(components::button(t!("team-migrate-keep"))).clicked() {
                        answer = Some(false);
                    }
                    if ui.add(components::primary(t!("team-migrate-remove"))).clicked() {
                        answer = Some(true);
                    }
                },
            );
        });
        if modal.should_close() && answer.is_none() {
            answer = Some(false);
        }
        let Some(remove) = answer else { return };
        self.team_migrate.pop_front();
        if remove {
            self.migrate_to_team(ctx, &pairs, &team_name);
        }
    }

    /// Takes out the personal connections of `pairs`; the favorite, the
    /// picture and the layouts go to the team connection. Those of the
    /// personal one stay until the step leaves the undo stack, as for a
    /// deleted connection, so Ctrl+Z brings it back whole.
    fn migrate_to_team(&mut self, ctx: &egui::Context, pairs: &[(String, String)], team: &str) {
        self.remember(ctx, pairs.iter().map(|(mine, _)| mine.clone()).collect());
        for (mine, theirs) in pairs {
            let prefs = &mut self.prefs;
            if let Some(layout) = prefs.pinned_layouts.get(mine).cloned() {
                prefs.pinned_layouts.entry(theirs.clone()).or_insert(layout);
            }
            if let Some(layout) = prefs.column_layouts.get(mine).cloned() {
                prefs.column_layouts.entry(theirs.clone()).or_insert(layout);
            }
            if let Some(place) = prefs.window_places.get(mine).cloned() {
                prefs.window_places.entry(theirs.clone()).or_insert(place);
            }
            if let Err(error) = self.gallery.copy(mine, theirs) {
                let text = t!("app-snapshot-error", name = mine.clone(), error = error.to_string());
                self.notices.push(NoticeKind::Error, text, None, Instant::now());
            }
        }
        // The passwords kept for the personal connection itself; the team
        // file seals only those of group credentials.
        let copies = pairs.to_vec();
        self.vault_task(ctx, move || {
            copies.iter().try_for_each(|(mine, theirs)| vault::copy_missing(mine, theirs))
        });
        let removed = team::migrate(&mut self.catalog, pairs);
        self.save_catalog();
        self.notify_undo(t!("team-migrated", count = removed.len(), team = team));
    }

    /// The team file of team `id` as of the last sync.
    fn team_base(&self, id: &str) -> Result<Catalog, String> {
        let dir = self.config_dir.as_ref().ok_or_else(|| t!("app-no-config-dir"))?;
        team::load_base(&team::dir(dir, id))
    }

    /// "Voltar ao da equipe": connection `id` takes the team file's version
    /// again, as one step to undo.
    fn revert_to_team(&mut self, ctx: &egui::Context, id: &str) {
        let Some(current) = self.catalog.get(id).cloned() else { return };
        let Some(team) = team::team_id(&current.folder).map(str::to_string) else { return };
        // The base is rewritten at the end of a sync: a revert now would
        // take the values of the one before.
        if self.team_syncing.as_deref() == Some(team.as_str()) {
            return self.notices.error(t!("team-revert-syncing"), Instant::now());
        }
        let base = match self.team_base(&team) {
            Ok(base) => base,
            Err(error) => return self.notices.error(error, Instant::now()),
        };
        let Some(reverted) = team::reverted(&base, &current) else { return };
        self.remember(ctx, Vec::new());
        let text = t!("team-reverted", name = reverted.name.as_str());
        self.catalog.upsert(reverted);
        self.save_catalog();
        self.notify_undo(text);
    }

    /// The team connections leave the app; nothing changes at the source.
    fn remove_team(&mut self, ctx: &egui::Context, id: &str) {
        let team = id.to_string();
        let vault_ids = team::vault_ids(&self.catalog, id);
        self.team_password.retain(|ask| ask.team != id);
        self.vault_task(ctx, move || team_seal::forget(&team, &vault_ids));
        self.team_files.remove(id);
        self.team_queue.retain(|(queued, _)| queued != id);
        team::detach(&mut self.catalog, id);
        self.catalog.teams.retain(|source| source.id != id);
        if let catalog_list::Filter::Group(folder) = &self.catalog_view.filter
            && team::team_id(folder) == Some(id)
        {
            self.catalog_view.filter = catalog_list::Filter::All;
        }
        self.undo = UndoStack::default();
        self.save_catalog();
        if let Some(dir) = &self.config_dir
            && let Err(error) = std::fs::remove_dir_all(team::dir(dir, id))
            && error.kind() != std::io::ErrorKind::NotFound
        {
            self.notices.error(error.to_string(), Instant::now());
        }
    }

    /// Keeps the catalog before a change for `Ctrl+Z`; `deleted` connections
    /// keep their vault entries until the step leaves the stack.
    fn remember(&mut self, ctx: &egui::Context, deleted: Vec<String>) {
        let dropped = self.undo.remember(self.catalog.clone(), deleted);
        self.purge(ctx, dropped);
    }

    fn purge(&mut self, ctx: &egui::Context, ids: Vec<String>) {
        for id in ids {
            if let Err(error) = self.gallery.remove(&id) {
                self.notices.push(
                    NoticeKind::Error,
                    t!("app-snapshot-error", name = id.clone(), error = error.to_string()),
                    None,
                    Instant::now(),
                );
            }
            self.vault_task(ctx, move || vault::delete_all(&id));
        }
    }

    fn undo_catalog(&mut self, ctx: &egui::Context) {
        match self.undo.undo(&self.catalog) {
            Some(restored) => {
                // A connection the step created leaves with its passwords.
                let created = self
                    .catalog
                    .connections
                    .iter()
                    .filter(|connection| restored.get(&connection.id).is_none())
                    .map(|connection| connection.id.clone())
                    .collect();
                self.catalog = restored;
                self.purge(ctx, created);
                self.save_catalog();
                self.notices.push(NoticeKind::Info, t!("app-undone"), None, Instant::now());
            }
            None => self.notices.push(NoticeKind::Info, t!("app-nothing-to-undo"), None, Instant::now()),
        }
    }

    fn notify_undo(&mut self, text: String) {
        let action = notices::Action { label: t!("app-undo"), run: NoticeAction::Undo };
        self.notices.push(NoticeKind::Ok, text, Some(action), Instant::now());
    }

    /// The sidebar keeps showing a group renamed or moved.
    fn follow_group(&mut self, path: &str, renamed: &str) {
        if let catalog_list::Filter::Group(folder) = &self.catalog_view.filter
            && catalog::is_within(folder, path)
        {
            let rest = &folder[path.len()..];
            self.catalog_view.filter = catalog_list::Filter::Group(format!("{renamed}{rest}"));
        }
    }

    fn dialogs_ui(&mut self, ctx: &egui::Context) {
        self.wall_ask_ui(ctx);
        self.multi_ui(ctx);
        self.confirm_command_ui(ctx);
        self.next_team_sync(ctx);
        self.team_password_ui(ctx);
        self.team_migrate_ui(ctx);
        self.publish_ui(ctx);
        if let Some(settings) = &mut self.settings {
            settings.team_syncing = self.team_syncing.clone();
            let commands = self.catalog.commands.clone();
            let runtime = self.runtime.handle();
            let mut open =
                settings.show(ctx, runtime, &mut self.prefs, self.fonts.as_deref(), &mut self.catalog);
            let team_request = settings.take_team_request();
            let catalog_request = settings.take_catalog_request();
            let (changed, deleted) = settings.take_command_changes();
            // The window closes, as in the mockup, so its Undo is in reach.
            if let Some(old) = settings.take_restored() {
                open = false;
                let action =
                    notices::Action { label: t!("app-undo"), run: NoticeAction::RestorePrefs(Box::new(old)) };
                self.notices.push(
                    NoticeKind::Info,
                    t!("app-settings-restored"),
                    Some(action),
                    Instant::now(),
                );
            }
            // The window stays open on the layout, as in the mockup.
            if let Some(old) = settings.take_layout_restored() {
                let action = notices::Action { label: t!("app-undo"), run: NoticeAction::RestoreLayout(old) };
                self.notices.push(NoticeKind::Info, t!("app-layout-restored"), Some(action), Instant::now());
            }
            if !open {
                self.settings = None;
            }
            if let Some(name) = deleted {
                let before = Catalog { commands, ..self.catalog.clone() };
                let dropped = self.undo.remember(before, Vec::new());
                self.purge(ctx, dropped);
                self.notify_undo(t!("settings-command-deleted", name = name));
            }
            if changed {
                self.save_catalog();
            }
            if let Some(action) = catalog_request {
                self.catalog_action(ctx, action);
            }
            match team_request {
                Some(settings_view::TeamRequest::Add(source)) => self.add_team(ctx, source),
                Some(settings_view::TeamRequest::Sync(id)) => self.sync_team(ctx, &id),
                Some(settings_view::TeamRequest::Remove(id)) => self.remove_team(ctx, &id),
                None => {}
            }
        }
        self.save_prefs_if_changed();
        if let Some(editor) = &mut self.editor {
            // As `folderOpts` of the mockup: read-only team groups only when it is already there.
            let folders: Vec<(String, String)> = self
                .catalog
                .folders
                .iter()
                .filter(|folder| !self.catalog.read_only(folder) || *folder == editor.folder())
                .map(|folder| (folder.clone(), self.catalog.folder_label(folder)))
                .collect();
            match editor.show(ctx, self.runtime.handle(), &folders, &self.catalog.folder_credentials) {
                FormResult::Open => {}
                FormResult::Cancel => self.editor = None,
                FormResult::Revert => {
                    let id = editor.id().to_string();
                    self.editor = None;
                    self.revert_to_team(ctx, &id);
                }
                FormResult::Save { connection, changes, connect } => {
                    let initial = editor.initial().clone();
                    self.editor = None;
                    let id = connection.id.clone();
                    let mut connection = *connection;
                    // A sync that ran while the editor was open changed the
                    // team connection: only what was typed here goes over
                    // it, or the old values would stay as changes made here.
                    if let Some(current) = self.catalog.get(&id).filter(|c| self.catalog.read_only(&c.folder))
                    {
                        connection = catalog::merge_connection(&initial, &connection, current);
                    }
                    self.save_connection(ctx, connection, changes);
                    // A session of it opens again in its tab, with what changed.
                    let open = self.sessions.iter().find(|(_, tab)| tab.connection.as_deref() == Some(&id));
                    match open.map(|(tab, _)| tab) {
                        Some(tab) if connect => {
                            self.sessions.activate(tab);
                            self.retry_tab(ctx, tab);
                        }
                        _ if connect => self.open_connection(ctx, &id),
                        _ => {}
                    }
                }
            }
        }
        if let Some(form) = &mut self.group_credential {
            match form.show(ctx, self.runtime.handle()) {
                connection_form::GroupCredentialResult::Open => {}
                connection_form::GroupCredentialResult::Cancel => self.group_credential = None,
                connection_form::GroupCredentialResult::Save { credential, ssh_password, vnc_password } => {
                    let group = form.group().to_string();
                    self.group_credential = None;
                    let removed = credential.is_none();
                    let saved = self.catalog.folder_credentials.get(&group);
                    let mut before = saved.map(GroupCredential::vault_id);
                    let mut credential = credential;
                    let team = team::team_id(&group).map(str::to_string);
                    // The team's passwords a credential of one's own starts
                    // with, those not typed in the form.
                    let mut copy_from = None;
                    if team.is_some() {
                        // The credential of the team file and its passwords
                        // are the team's: one set here is this person's own,
                        // under a vault id of its own.
                        let own = saved.is_some_and(team::is_own_credential);
                        if !own {
                            copy_from = before.take().filter(|_| credential.is_some());
                        }
                        if let Some(credential) = &mut credential {
                            credential.id = match saved {
                                Some(saved) if own => saved.id.clone(),
                                _ => team::own_credential_id(),
                            };
                            self.catalog.folder_credentials.remove(&group);
                        }
                    }
                    let ids = self.catalog.set_group_credential(&group, credential);
                    self.save_catalog();
                    // Without one of its own, the group takes the team's
                    // again at the sync.
                    if let Some(team) = team.filter(|_| removed) {
                        self.team_queue.push_back((team, false));
                    }
                    let text = if removed {
                        t!("group-credential-removed")
                    } else {
                        t!("group-credential-saved", count = ids.len())
                    };
                    let changes: Vec<(Secret, Option<Change>)> = if removed {
                        vec![
                            (Secret::SshPassword, Some(Change::Delete)),
                            (Secret::VncPassword, Some(Change::Delete)),
                        ]
                    } else {
                        [(Secret::SshPassword, ssh_password), (Secret::VncPassword, vnc_password)]
                            .into_iter()
                            .map(|(secret, typed)| (secret, typed.map(Change::Set)))
                            .filter(|(_, change)| change.is_some() || copy_from.is_some())
                            .collect()
                    };
                    let vault_id =
                        self.catalog.folder_credentials.get(&group).map(GroupCredential::vault_id).or(before);
                    if let Some(vault_id) = vault_id.filter(|_| !changes.is_empty()) {
                        self.vault_task(ctx, move || {
                            changes.into_iter().try_for_each(|(secret, change)| {
                                let change = match (change, &copy_from) {
                                    (Some(change), _) => change,
                                    (None, Some(from)) => match vault::get(from, secret)? {
                                        Some(password) => Change::Set(password),
                                        None => return Ok(()),
                                    },
                                    (None, None) => return Ok(()),
                                };
                                vault::apply(&vault_id, secret, &change)
                            })
                        });
                    }
                    self.notices.push(NoticeKind::Info, text, None, Instant::now());
                }
            }
        }
        if let Some(ids) = self.confirm_delete.clone() {
            let names: Vec<String> = ids
                .iter()
                .filter_map(|id| self.catalog.get(id))
                .map(|connection| connection.name.clone())
                .collect();
            let name = names.join(", ");
            let mut answer = None;
            let count = ids.len();
            let modal = components::dialog(ctx, egui::Id::unique("confirm-delete"), style::DIALOG_S, |ui| {
                components::dialog_header(
                    ui,
                    Icon::Trash,
                    &t!("app-delete-title", count = count),
                    None,
                    false,
                );
                components::dialog_body(ui, |ui| {
                    ui.label(t!("app-delete-question", count = count, name = name.as_str()));
                    if count > 1 {
                        components::fingerprint_box(ui, &names.join("\n"));
                    }
                });
                components::dialog_footer(
                    ui,
                    |_| {},
                    |ui| {
                        let cancel = ui.add(components::button(t!("app-cancel")));
                        // Cancel takes the focus first, as `autofocus` in the mockup.
                        if ui.is_visible() && ui.memory(|memory| memory.focused().is_none()) {
                            cancel.request_focus();
                        }
                        if cancel.clicked() {
                            answer = Some(false);
                        }
                        if ui.add(components::danger(t!("app-delete", count = count))).clicked() {
                            answer = Some(true);
                        }
                    },
                );
            });
            if modal.should_close() && answer.is_none() {
                answer = Some(false);
            }
            if let Some(delete) = answer {
                self.confirm_delete = None;
                if delete {
                    self.remember(ctx, ids.clone());
                    for id in &ids {
                        self.catalog.remove(id);
                    }
                    self.save_catalog();
                    self.notify_undo(t!("app-deleted", count = ids.len(), name = name));
                }
            }
        }
        self.file_dialog_ui(ctx);
        self.import_ui(ctx);
        self.bulk_ui(ctx);
        self.opener_ui(ctx);
        self.service_help_ui(ctx);
        self.quick_ui(ctx);
        self.shortcut_sheet_ui(ctx);
        self.ssh_import_ui(ctx);
    }

    /// As `importSsh` of the mockup: the hosts picked come in at once, the
    /// catalog shows their group and the notice undoes it all.
    fn ssh_import_ui(&mut self, ctx: &egui::Context) {
        let Some(window) = &mut self.ssh_import else { return };
        match window.show(ctx, &self.catalog) {
            None => {}
            Some(ssh_import_view::SshImportAction::Close) => self.ssh_import = None,
            Some(ssh_import_view::SshImportAction::Import(connections, group)) => {
                self.ssh_import = None;
                self.remember(ctx, Vec::new());
                let count = connections.len();
                for connection in connections {
                    self.catalog.upsert(connection);
                }
                self.save_catalog();
                self.catalog_view.imported();
                self.sessions.show_catalog();
                self.wall_shown = None;
                let label = self.catalog.folder_label(&group);
                self.catalog_view.filter = if group.is_empty() {
                    catalog_list::Filter::Ungrouped
                } else {
                    catalog_list::Filter::Group(group)
                };
                self.notify_undo(if label.is_empty() {
                    t!("ssh-import-done", count = count, group = t!("catalog-ungrouped"))
                } else {
                    t!("ssh-import-done", count = count, group = label)
                });
            }
        }
    }

    /// F1 opens the shortcut sheet and Ctrl+, the settings, from the
    /// catalog or a session; a captured keyboard keeps both for the screen.
    fn help_keys(&mut self, ctx: &egui::Context) {
        if self.grab.as_ref().is_some_and(KeyboardGrab::is_active) {
            return;
        }
        let keys = shortcuts::current(ctx);
        let (help, settings) = ctx.input_mut(|input| {
            (
                input.consume_key(egui::Modifiers::NONE, shortcuts_view::KEY),
                keys.pressed(input, shortcuts::Action::Settings),
            )
        });
        if help && (self.shortcut_sheet || !self.dialog_open()) {
            self.shortcut_sheet = !self.shortcut_sheet;
        }
        if settings && !self.dialog_open() {
            self.settings = Some(SettingsView::new(&self.prefs));
        }
    }

    fn shortcut_sheet_ui(&mut self, ctx: &egui::Context) {
        if !self.shortcut_sheet {
            return;
        }
        let keys = shortcuts::current(ctx);
        let release_key = crate::prefs::release_key_label(self.prefs.release_key());
        let pane = match shortcuts_view::show(ctx, &keys, &release_key) {
            Some(shortcuts_view::Request::Close) => None,
            Some(shortcuts_view::Request::About) => Some(settings_view::Pane::About),
            Some(shortcuts_view::Request::Keyboard) => Some(settings_view::Pane::Keyboard),
            None => return,
        };
        self.shortcut_sheet = false;
        if let Some(pane) = pane {
            self.settings = Some(SettingsView::at(&self.prefs, pane));
        }
    }

    fn save_connection(
        &mut self,
        ctx: &egui::Context,
        connection: Connection,
        changes: Vec<(Secret, Change)>,
    ) {
        let id = connection.id.clone();
        // A team connection takes changes here, in its own group: the
        // fields stay on this computer (`team::merge`); its group, as
        // which connections a team has, is the team's.
        let fixed = |folder: &str| self.catalog.read_only(folder);
        let old_folder = self.catalog.get(&id).map(|old| old.folder.as_str());
        let moved = old_folder != Some(connection.folder.as_str());
        if moved && (fixed(&connection.folder) || old_folder.is_some_and(fixed)) {
            self.notices.error(t!("team-ro-connection"), Instant::now());
            return;
        }
        self.catalog.upsert(connection);
        self.catalog_view.select(id.clone());
        self.save_catalog();
        if changes.iter().any(|(_, change)| *change != Change::Keep) {
            self.vault_task(ctx, move || {
                changes.iter().try_for_each(|(secret, change)| vault::apply(&id, *secret, change))
            });
        }
    }

    fn file_dialog_ui(&mut self, ctx: &egui::Context) {
        let runtime = self.runtime.handle().clone();
        let Some(dialog) = &mut self.file_dialog else { return };
        let pick = match dialog {
            FileDialog::Import(_) => components::PathPick::File(&["toml"]),
            FileDialog::Export(..) => components::PathPick::Save(&["toml"]),
        };
        let (title, action, icon, path, existing) = match dialog {
            FileDialog::Import(path) => (t!("app-import-title"), t!("app-import"), Icon::Import, path, None),
            FileDialog::Export(path, existing) => {
                // Editing the path drops a replacement asked for another file.
                if existing.as_ref().is_some_and(|file| *file != catalog::expand_home(path)) {
                    *existing = None;
                }
                let action = if existing.is_some() { t!("app-export-replace") } else { t!("app-export") };
                (t!("app-export-title"), action, Icon::Export, path, existing.clone())
            }
        };
        let mut done = None;
        let modal = components::dialog(ctx, egui::Id::unique("catalog-file"), style::DIALOG_M, |ui| {
            if components::dialog_header(ui, icon, &title, None, true) {
                done = Some(false);
            }
            let mut enter = false;
            components::dialog_body(ui, |ui| {
                ui.label(t!("app-catalog-file"));
                let field = components::path_field(ui, &runtime, "catalog-file", path, pick, None, false);
                if ui.memory(|memory| memory.focused().is_none()) {
                    field.request_focus();
                }
                enter = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                components::note(ui, &t!("app-catalog-file-hint"));
                if let Some(file) = &existing {
                    let warn = theme::current(ui.ctx()).warn.color32();
                    let text = t!("app-export-exists", path = file.display().to_string());
                    ui.label(egui::RichText::new(text).color(warn));
                }
            });
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    if ui.add(components::button(t!("app-cancel"))).clicked() {
                        done = Some(false);
                    }
                    if ui.add(components::primary(action.clone())).clicked() || enter {
                        done = Some(true);
                    }
                },
            );
        });
        if modal.should_close() && done.is_none() {
            done = Some(false);
        }
        let Some(confirmed) = done else { return };
        if confirmed
            && let Some(FileDialog::Export(path, existing)) = &mut self.file_dialog
            && existing.is_none()
        {
            let file = catalog::expand_home(path);
            if file.exists() {
                *existing = Some(file);
                return;
            }
        }
        let dialog = self.file_dialog.take().expect("dialog is open");
        if !confirmed {
            return;
        }
        let (kind, text) = match dialog {
            FileDialog::Export(path, _) => match self.catalog.exported().save(&catalog::expand_home(&path)) {
                Ok(()) => (
                    NoticeKind::Ok,
                    t!("app-exported", count = self.catalog.personal().connections.len(), path = path.trim()),
                ),
                Err(error) => (NoticeKind::Error, t!("app-export-failed", error = error)),
            },
            FileDialog::Import(path) => match self.import_catalog_file(ctx, &path) {
                Ok(text) => {
                    self.notify_undo(text);
                    return;
                }
                Err(error) => (NoticeKind::Error, t!("app-import-failed", path = path.trim(), error = error)),
            },
        };
        self.notices.push(kind, text, None, Instant::now());
    }

    /// Adds the connections of a catalog file as one step to undo; the
    /// text of the notice.
    fn import_catalog_file(&mut self, ctx: &egui::Context, path: &str) -> Result<String, String> {
        let path = path.trim();
        let text = std::fs::read_to_string(catalog::expand_home(path)).map_err(|error| error.to_string())?;
        let text = text.trim_start_matches('\u{feff}');
        let imported = Catalog::from_toml(text)?;
        // Only sealed passwords ask: a signature alone has nothing to keep.
        let locked = team_seal::Locked::read(None, text)?;
        let known: std::collections::HashSet<String> =
            self.catalog.folder_credentials.values().map(GroupCredential::vault_id).collect();
        self.remember(ctx, Vec::new());
        let imported = self.catalog.import(imported);
        // Only the passwords of credentials this import brought in: one
        // whose id was already here keeps its own passwords, and the root
        // of a team file stays out of the catalog.
        let adopted: std::collections::HashSet<String> = self
            .catalog
            .folder_credentials
            .values()
            .map(GroupCredential::vault_id)
            .filter(|vault_id| !known.contains(vault_id))
            .collect();
        let locked = locked
            .map(|mut locked| {
                locked.sealed.retain(|item| adopted.contains(&item.vault_id));
                locked
            })
            .filter(|locked| !locked.sealed.is_empty());
        // Sealed group passwords, as a team file carries them.
        if let Some(locked) = locked {
            self.team_password.push_back(TeamPasswordAsk {
                team: String::new(),
                import: Some(path.to_string()),
                locked,
                changed: false,
                typed: String::new(),
                error: None,
                opening: false,
                focus: true,
            });
        }
        self.save_catalog();
        self.catalog_view.imported();
        let mut text = t!("app-imported", count = imported.count, path = path);
        if imported.replaced > 0 {
            text = format!("{text}. {}", t!("app-imported-replaced", count = imported.replaced));
        }
        Ok(text)
    }

    /// Adds the rows the wizard picked as one step to undo.
    fn apply_import(&mut self, ctx: &egui::Context, wizard: &mut import_view::ImportWizard) {
        self.remember(ctx, Vec::new());
        let from = wizard.source_from();
        let copy_name = |name: &str| t!("import-copy-name", name = name);
        let notes = t!("import-notes", from = from.clone());
        let labels = import::Labels { copy_name: &copy_name, notes: &notes };
        let outcome =
            import::apply(&mut self.catalog, &wizard.rows, &wizard.choices, &wizard.destination, &labels);
        self.save_catalog();
        // The summary's main button only closes the wizard.
        self.catalog_view.imported();
        self.notify_undo(t!("import-applied", added = outcome.added, updated = outcome.updated, from = from));
        wizard.applied(outcome);
    }

    fn import_ui(&mut self, ctx: &egui::Context) {
        let Some(wizard) = &mut self.import else { return };
        match wizard.ui(ctx, self.runtime.handle(), &self.catalog) {
            None => {}
            Some(import_view::WizardAction::Close) => self.import = None,
            Some(import_view::WizardAction::Apply) => {
                let mut wizard = self.import.take().expect("wizard is open");
                self.apply_import(ctx, &mut wizard);
                self.import = Some(wizard);
            }
            Some(import_view::WizardAction::Undo) => {
                self.import = None;
                self.undo_catalog(ctx);
                self.notices.push(NoticeKind::Info, t!("import-undone"), None, Instant::now());
            }
            Some(import_view::WizardAction::Show(folder)) => {
                self.import = None;
                self.catalog_view.show_imported(folder);
            }
        }
    }

    fn bulk_ui(&mut self, ctx: &egui::Context) {
        let Some(form) = &mut self.bulk else { return };
        match form.ui(ctx, &self.catalog) {
            None => {}
            Some(import_view::BulkAction::Close) => self.bulk = None,
            Some(import_view::BulkAction::Create(created, folder)) => {
                self.bulk = None;
                self.remember(ctx, Vec::new());
                let count = created.len();
                self.catalog.connections.extend(created);
                self.catalog.normalize();
                self.save_catalog();
                if !folder.is_empty() {
                    self.catalog_view.filter = catalog_list::Filter::Group(folder.clone());
                }
                let group = if folder.is_empty() { t!("import-top") } else { folder };
                self.notify_undo(t!("bulk-created", count = count, group = group));
            }
        }
    }

    /// "Open a connection": a catalog connection goes to its tab or opens
    /// one, an address goes to the quick connection.
    fn opener_ui(&mut self, ctx: &egui::Context) {
        let Some(opener) = &mut self.opener else { return };
        let open: Vec<&str> = self.sessions.iter().filter_map(|(_, tab)| tab.connection.as_deref()).collect();
        let Some(picked) = opener.show(ctx, &self.catalog, &open) else { return };
        self.opener = None;
        match picked {
            opener::Picked::Close => {}
            opener::Picked::Open(id) => self.catalog_action(ctx, CatalogAction::Open(id)),
            opener::Picked::Quick(target) => self.quick = Some(ConnectForm::quick(&target)),
            opener::Picked::New => self.catalog_action(ctx, CatalogAction::New),
        }
    }

    /// The answer to a click on a service the session lacks.
    fn service_help_ui(&mut self, ctx: &egui::Context) {
        let Some(help) = &self.service_help else { return };
        let asked = help.show(ctx);
        if asked == service_help::Asked::Nothing {
            return;
        }
        let Some(help) = self.service_help.take() else { return };
        let connection = self.sessions.get(help.tab).and_then(|tab| tab.connection.clone());
        match (asked, connection) {
            (service_help::Asked::Reconnect, _) => {
                self.sessions.activate(help.tab);
                self.retry_tab(ctx, help.tab);
            }
            (service_help::Asked::Edit, Some(id)) => self.catalog_action(ctx, CatalogAction::Edit(id)),
            // The login prompt of the connection, or its editor when the
            // login is a key; a quick connection gets its dialog back.
            (service_help::Asked::Login, Some(id)) => {
                let tried = match self.sessions.get(help.tab) {
                    Some(Tab { state: TabState::Open(session), .. }) => {
                        session.ssh_failed.as_ref().is_some_and(|failed| failed.password_tried)
                    }
                    _ => false,
                };
                self.login_refused(help.tab, tried);
                if self.login_prompt.is_none() {
                    self.catalog_action(ctx, CatalogAction::Edit(id));
                }
            }
            (service_help::Asked::Login, None) => {
                let mut form = self.sessions.get_mut(help.tab).and_then(|tab| tab.form.take());
                if let Some(form) = &mut form {
                    form.refuse();
                }
                self.quick = form;
                self.quick_tab = Some(help.tab);
            }
            (service_help::Asked::Add, Some(id)) => {
                self.catalog_action(ctx, CatalogAction::Edit(id));
                self.editor = self.editor.take().map(|editor| editor.adding_service(help.column));
            }
            (service_help::Asked::Add, None) => {
                let kind = if help.column == 1 { form::Kind::Screen } else { form::Kind::Shell };
                let form = self.sessions.get_mut(help.tab).and_then(|tab| tab.form.take());
                self.quick = form.map(|form| form.adding(kind));
                self.quick_tab = Some(help.tab);
            }
            _ => {}
        }
    }

    fn quick_ui(&mut self, ctx: &egui::Context) {
        let connecting = self.quick_tab.is_some_and(|id| {
            matches!(self.sessions.get(id), Some(Tab { state: TabState::Connecting(_), .. }))
        });
        let Some(form) = &mut self.quick else { return };
        match form.show(ctx, self.runtime.handle(), connecting) {
            form::Asked::Nothing => {}
            form::Asked::Close => self.close_quick(),
            form::Asked::Connect => self.start_quick_connect(ctx),
        }
    }

    /// "Desconectar X?" with what the disconnect stops; "Continuar
    /// conectado" has the focus.
    fn close_prompt_ui(&mut self, ctx: &egui::Context) {
        let Some((id, busy)) = self.close_prompt.clone() else { return };
        let Some(name) = self.sessions.get(id).map(|tab| tab.name.clone()) else {
            self.close_prompt = None;
            return;
        };
        let theme = theme::current(ctx);
        let mut answer = None;
        let mut no_ask = self.close_no_ask.contains(&id);
        let title = t!("close-title", name = name.as_str());
        let modal = components::dialog(ctx, egui::Id::unique("close-prompt"), style::DIALOG_S, |ui| {
            if components::dialog_header_colored(
                ui,
                Icon::Alert,
                Some(theme.warn.color32()),
                &title,
                None,
                true,
            ) {
                answer = Some(false);
            }
            components::dialog_body(ui, |ui| {
                ui.label(t!("close-stops"));
                for item in &busy {
                    ui.label(egui::RichText::new(format!("• {item}")).color(theme.text_strong.color32()));
                }
                ui.checkbox(&mut no_ask, t!("close-no-ask"));
            });
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    let stay = ui.add(components::button(t!("close-stay")));
                    if ui.memory(|memory| memory.focused().is_none()) {
                        stay.request_focus();
                    }
                    if stay.clicked() {
                        answer = Some(false);
                    }
                    if ui.add(components::danger(t!("app-disconnect"))).clicked() {
                        answer = Some(true);
                    }
                },
            );
        });
        if no_ask {
            self.close_no_ask.insert(id);
        } else {
            self.close_no_ask.remove(&id);
        }
        if modal.should_close() && answer.is_none() {
            answer = Some(false);
        }
        let Some(disconnect) = answer else { return };
        self.close_prompt = None;
        if disconnect {
            self.close_tab(id);
        }
    }

    fn host_key_ui(&mut self, ctx: &egui::Context) {
        drop_abandoned(&mut self.host_key_questions);
        let Some((question, _)) = self.host_key_questions.front() else {
            return;
        };
        let mut trust = None;
        let mut trust_queue = false;
        let waiting = self.host_key_questions.len();
        // The catalog connection behind the address, named before it.
        let name = self
            .catalog
            .connections
            .iter()
            .find(|c| {
                let port = if question.protocol == "VNC" { c.vnc.port } else { c.ssh.port };
                c.host == question.host && port == question.port
            })
            .map(|c| format!("{} ", c.name));
        let modal = components::dialog(ctx, egui::Id::unique("host-key"), style::DIALOG_M, |ui| {
            components::dialog_header(ui, Icon::Key, &t!("app-host-key-title"), None, false);
            components::dialog_body(ui, |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.label(t!("app-host-key-first", protocol = question.protocol));
                        if let Some(name) = &name {
                            ui.label(name);
                        }
                        mono_strong(ui, &format!("{}:{}", question.host, question.port));
                        ui.label(t!("app-host-key-algorithm", algorithm = question.algorithm.as_str()));
                    });
                    components::fingerprint_box(ui, &question.fingerprint);
                });
                components::note(ui, &t!("app-host-key-check"));
            });
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    let cancel = ui.add(components::button(t!("app-cancel")));
                    // Cancel takes the focus first: Enter never trusts a key
                    // nobody read, as `autofocus` in the mockup.
                    if ui.is_visible() && ui.memory(|memory| memory.focused().is_none()) {
                        cancel.request_focus();
                    }
                    // Several machines of a group, a wall or a batch ask at
                    // once: one answer for all the keys never seen waiting.
                    let all = waiting > 1
                        && ui
                            .add(components::button(t!("app-host-key-trust-all", count = waiting)))
                            .clicked();
                    let trust_button = ui.add(components::button(t!("app-host-key-trust")));
                    (cancel.clicked(), trust_button.clicked(), all)
                },
            )
        });
        match modal.inner {
            (true, _, _) => trust = Some(false),
            (_, true, _) => trust = Some(true),
            (_, _, true) => trust_queue = true,
            _ => {}
        }
        if trust_queue {
            trust_waiting(&mut self.host_key_questions);
            return;
        }
        if modal.should_close() && trust.is_none() {
            trust = Some(false);
        }
        if let Some(trust) = trust
            && let Some((_, reply)) = self.host_key_questions.pop_front()
        {
            let _ = reply.send(trust);
        }
    }

    /// A refused login of a catalog connection without a key file asks the
    /// password; a tried password was wrong, so it is dropped.
    fn dialog_open(&self) -> bool {
        self.settings.is_some()
            || self.shortcut_sheet
            || self.ssh_import.is_some()
            || self.catalog_view.dialog_open()
            || self.multi.is_some()
            || self.editor.is_some()
            || self.group_credential.is_some()
            || !self.team_password.is_empty()
            || !self.team_migrate.is_empty()
            || self.publish.is_some()
            || self.quick.is_some()
            || self.opener.is_some()
            || self.service_help.is_some()
            || self.confirm_delete.is_some()
            || self.file_dialog.is_some()
            || !self.host_key_questions.is_empty()
            || self.key_changed.is_some()
            || self.login_prompt.is_some()
            || self.wall_ask.is_some()
    }

    /// Gives the focus back to the widget that had it when the first dialog
    /// opened, once the last one closes. `before` is the focus at the start
    /// of the frame, before a dialog could take it. The request repeats on
    /// the next frame: egui keeps the closed dialog as the top modal layer
    /// for one frame and takes the focus from widgets below it.
    fn return_focus(&mut self, ctx: &egui::Context, before: Option<egui::Id>) {
        if let Some(widget) = self.focus_returning.take() {
            ctx.memory_mut(|memory| memory.request_focus(widget));
        }
        match (self.focus_before_dialog, self.dialog_open()) {
            (None, true) => self.focus_before_dialog = Some(before),
            (Some(widget), false) => {
                self.focus_before_dialog = None;
                if let Some(widget) = widget {
                    ctx.memory_mut(|memory| memory.request_focus(widget));
                    self.focus_returning = Some(widget);
                }
            }
            _ => {}
        }
    }

    fn login_refused(&mut self, tab: TabId, password_tried: bool) {
        if self.quick_tab == Some(tab)
            && let Some(form) = &mut self.quick
        {
            return form.refuse();
        }
        let Some(id) = self.sessions.get_mut(tab).and_then(|tab| tab.connection.clone()) else { return };
        let Some(connection) = self.catalog.get(&id) else { return };
        if !credentials::asks_password(connection) {
            return;
        }
        let attempt = self.logins.entry(tab).or_default();
        if password_tried {
            attempt.refuse();
            self.session_passwords.remove(&id);
        }
        self.login_prompt =
            Some(credentials::LoginPrompt::password(connection, tab, *attempt, password_tried));
    }

    fn login_ui(&mut self, ctx: &egui::Context) {
        let Some(prompt) = &mut self.login_prompt else { return };
        match prompt.show(ctx) {
            credentials::PromptResult::Open => {}
            credentials::PromptResult::Cancel => self.login_prompt = None,
            credentials::PromptResult::Submit { user, password, keep } => {
                let Some(prompt) = self.login_prompt.take() else { return };
                if let Some(user) = user
                    && let Some(connection) = self.catalog.get(&prompt.connection).cloned()
                {
                    let mut ssh = connection.ssh.clone();
                    ssh.user = user;
                    self.catalog.upsert(Connection { ssh, ..connection });
                    self.save_catalog();
                }
                if let Some(password) = password {
                    self.session_passwords.insert(prompt.connection.clone(), password);
                }
                match prompt.tab {
                    Some(tab) => {
                        self.logins.entry(tab).or_default().keep = keep;
                        self.retry_tab(ctx, tab);
                    }
                    None => self.open_connection(ctx, &prompt.connection),
                }
            }
        }
    }

    fn key_changed_ui(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.key_changed else { return };
        if dialog.forget.is_some() {
            return self.forget_key_ui(ctx);
        }
        let theme = theme::current(ctx);
        let mut copy = false;
        let title = t!("app-key-changed-title", name = dialog.name.as_str());
        let key = &dialog.key;
        let modal = components::dialog(ctx, egui::Id::unique("key-changed"), style::DIALOG_M, |ui| {
            components::dialog_header_colored(
                ui,
                Icon::Alert,
                Some(theme.danger.color32()),
                &title,
                None,
                false,
            );
            components::dialog_body(ui, |ui| {
                components::danger_box(
                    ui,
                    &t!("app-key-changed-blocked"),
                    &format!("{}:{}", key.host, key.port),
                    &t!("app-key-changed-why"),
                );
                for fingerprint in &key.recorded {
                    fingerprint_block(ui, &t!("app-key-changed-recorded"), fingerprint);
                }
                fingerprint_block(
                    ui,
                    &t!("app-key-changed-offered", algorithm = key.algorithm.as_str()),
                    &key.offered,
                );
                components::note(ui, &t!("app-key-changed-confirm", name = dialog.name.as_str()));
            });
            components::dialog_footer(
                ui,
                |ui| copy = ui.add(components::ghost(t!("app-key-changed-copy")).icon(Icon::Copy)).clicked(),
                |ui| {
                    let remove = ui.add(components::button(t!("app-key-changed-forget"))).clicked();
                    let close_button = ui.add(components::button(t!("app-close")));
                    if ui.is_visible() && ui.memory(|memory| memory.focused().is_none()) {
                        close_button.request_focus();
                    }
                    (remove, close_button.clicked())
                },
            )
        });
        let (forget, close) = modal.inner;
        if copy {
            ctx.copy_text(key.details());
            self.notices.push(notices::Kind::Ok, t!("app-key-changed-copied"), None, Instant::now());
        }
        if forget {
            dialog.forget = Some(String::new());
        } else if close || modal.should_close() {
            self.key_changed = None;
        }
    }

    /// "Remove the old key": the host typed in full arms the danger button.
    fn forget_key_ui(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.key_changed else { return };
        let Some(typed) = &mut dialog.forget else { return };
        let host = dialog.key.host.clone();
        let mut submit = false;
        let mut cancel = false;
        let modal = components::dialog(ctx, egui::Id::unique("forget-key"), style::DIALOG_S, |ui| {
            components::dialog_header(ui, Icon::Key, &t!("app-forget-key-title"), None, false);
            components::dialog_body(ui, |ui| {
                ui.label(t!("app-forget-key-only", name = dialog.name.as_str()));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = style::SPACE_3;
                    ui.label(t!("app-forget-key-type"));
                    let field = components::field(
                        ui,
                        egui::TextEdit::singleline(typed)
                            .hint_text(egui::RichText::new(host.as_str()).monospace())
                            .font(egui::FontId::monospace(style::TEXT_BODY))
                            .desired_width(ui.available_width()),
                        None,
                    );
                    submit = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                });
            });
            let armed = host_key::typed_host_matches(typed, &host);
            submit &= armed;
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    let cancel_button = ui.add(components::button(t!("app-cancel")));
                    if ui.is_visible() && ui.memory(|memory| memory.focused().is_none()) {
                        cancel_button.request_focus();
                    }
                    cancel = cancel_button.clicked();
                    submit |= ui.add_enabled(armed, components::danger(t!("app-forget-key-title"))).clicked();
                },
            );
        });
        if submit {
            let Some(dialog) = self.key_changed.take() else { return };
            match dialog.key.forget() {
                Ok(_) => {
                    self.notices.push(
                        notices::Kind::Info,
                        t!("app-forget-key-done", name = dialog.name.as_str()),
                        None,
                        Instant::now(),
                    );
                    self.retry_tab(ctx, dialog.tab);
                }
                Err(error) => self.notices.error(error, Instant::now()),
            }
        } else if cancel || modal.should_close() {
            self.key_changed = None;
        }
    }

    /// Starts a round by hand; one round at a time. With `screens` it also
    /// takes a picture of each VNC screen that answers.
    fn check(&mut self, scope: port_check::Scope, screens: bool) {
        if let Some(round) = &self.checker.round {
            let what = scope_text(&round.scope);
            self.notices.push(NoticeKind::Warn, t!("app-check-busy", what = what), None, Instant::now());
            return;
        }
        let connections: Vec<&Connection> =
            self.catalog.connections.iter().filter(|connection| scope.covers(connection)).collect();
        if !self.checker.start(
            self.runtime.handle(),
            &connections,
            &self.catalog.connections,
            &self.prefs,
            scope,
            screens,
        ) {
            self.notices.push(NoticeKind::Warn, t!("app-check-empty"), None, Instant::now());
        }
    }

    /// Takes the results that arrived. Rounds start only on request: an
    /// automatic one would open connections to every machine of a large
    /// catalog without the user asking.
    fn check_tick(&mut self, ctx: &egui::Context) {
        let ended = self.checker.poll();
        for (id, snapshot) in self.checker.take_screens() {
            if let Err(error) = self.gallery.save(&id, &snapshot) {
                let name = self.catalog.get(&id).map(|c| c.name.clone()).unwrap_or(id);
                let text = t!("app-snapshot-error", name = name, error = error.to_string());
                self.notices.push(NoticeKind::Error, text, None, Instant::now());
            }
        }
        if let Some(round) = ended.filter(|round| round.screens) {
            let kind = if round.missed.is_empty() { NoticeKind::Info } else { NoticeKind::Warn };
            let text = port_check::pictures_notice(round.taken, &round.missed);
            self.notices.push(kind, text, None, Instant::now());
        }
        self.catalog_view.checks = self.checker.view();
        if self.checker.is_running() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// The Catalog tab: the catalog or the grid.
    fn home_ui(&mut self, ui: &mut egui::Ui, click: &mut Option<TabClick>, numbers: bool) {
        let ctx = ui.ctx().clone();
        let dialog_open = self.dialog_open();
        let away = self.away();
        let sessions = &self.sessions;
        let bar = BarView::main(sessions, &away, self.wall_tabs(), numbers, Some(!self.catalog_view.rail));
        let tabs =
            |ui: &mut egui::Ui| *click = window_chrome::title_bar(ui, |ui| tab_bar(ui, sessions, &bar));
        let state = |id: &str| {
            sessions
                .iter()
                .filter(|(_, tab)| tab.connection.as_deref() == Some(id))
                .map(|(_, tab)| match tab_state(tab) {
                    "connected" => RowState::Connected,
                    "lost" => RowState::Failed,
                    _ => RowState::Connecting,
                })
                .min_by_key(|state| state.rank())
                .unwrap_or_default()
        };
        self.catalog_view.team_syncing = self.team_syncing.clone();
        if let Some(action) =
            self.catalog_view.show(ui, &self.catalog, &mut self.gallery, &state, !dialog_open, tabs)
        {
            self.catalog_action(&ctx, action);
        }
    }

    /// The shown session tab under the tab bar.
    /// The group, the (i) box and the layout state of the header of a
    /// session from `connection`; a quick connection has none.
    fn head_meta(
        &self,
        ctx: &egui::Context,
        connection: Option<&str>,
        columns: Option<&Columns>,
    ) -> HeadMeta {
        let Some(connection) = connection.and_then(|id| self.catalog.get(id)) else {
            return HeadMeta::default();
        };
        let theme = theme::current(ctx);
        let palette = theme.groups.map(|hex| {
            let color = hex.color32();
            [color.r(), color.g(), color.b()]
        });
        let [r, g, b] = catalog_list::group_color(&self.catalog, &connection.folder, &palette);
        let group = HeadGroup {
            label: if connection.folder.is_empty() {
                String::new()
            } else {
                self.catalog.folder_label(&connection.folder)
            },
            color: egui::Color32::from_rgb(r, g, b),
            read_only: self.catalog.read_only(&connection.folder),
        };
        let ssh = connection.services.uses_ssh_login();
        let mut info = vec![(t!("session-info-host"), connection.host.clone())];
        let ports: Vec<String> = [
            ssh.then(|| format!("SSH {}", connection.ssh.port)),
            connection.services.vnc.then(|| format!("VNC {}", connection.vnc.port)),
        ]
        .into_iter()
        .flatten()
        .collect();
        info.push((t!("session-info-ports"), ports.join(" · ")));
        if ssh {
            info.push((t!("session-info-user"), connection.ssh.user.clone()));
            let auth = match &connection.ssh.key_file {
                Some(key) => t!("session-info-auth-key", path = key.display().to_string()),
                None => t!("session-info-auth-password"),
            };
            info.push((t!("session-info-auth"), auth));
            let forwards: Vec<String> = connection.forwards().iter().map(ports::forward_text).collect();
            info.push((t!("session-info-forwards"), forwards.join("\n")));
            info.push((t!("session-info-jump"), connection.ssh.jump.clone()));
        }
        info.push((t!("session-info-group"), group.label.clone()));
        let tags: Vec<String> = connection.tags.iter().map(|tag| format!("#{tag}")).collect();
        info.push((t!("session-info-tags"), tags.join(" ")));
        info.retain(|(_, value)| !value.is_empty());
        let pinned = self.prefs.pinned_layouts.contains_key(&connection.id);
        let custom = self.prefs.column_layouts.contains_key(&connection.id)
            || columns.is_some_and(|columns| {
                columns.widths != [0.0; 3] || columns.heights != [0.0; 3] || columns.maximized.is_some()
            });
        HeadMeta { group: Some(group), info, notes: connection.notes.clone(), pinned, custom }
    }

    /// Answers the layout menu of a session header.
    fn layout_ask(&mut self, id: TabId, ask: LayoutAsk) {
        let Some(tab) = self.sessions.get_mut(id) else { return };
        let TabState::Open(session) = &mut tab.state else { return };
        let columns = &mut session.columns;
        let now = Instant::now();
        match ask {
            LayoutAsk::UseAsDefault => {
                let layout = column_layout(columns);
                self.prefs.layout = layout;
                let (sftp, ssh) = (layout.sftp_width.round(), layout.ssh_width.round());
                let text = t!("session-layout-default-done", sftp = sftp, ssh = ssh);
                self.notices.push(NoticeKind::Ok, text, None, now);
            }
            LayoutAsk::Pin => {
                let Some(connection) = tab.connection.clone() else { return };
                if self.prefs.pinned_layouts.remove(&connection).is_some() {
                    self.notices.push(
                        NoticeKind::Info,
                        t!("session-layout-unpinned", name = tab.name.as_str()),
                        None,
                        now,
                    );
                } else {
                    self.prefs.pinned_layouts.insert(connection, pinned_layout(columns));
                    self.notices.push(
                        NoticeKind::Ok,
                        t!("session-layout-pinned", name = tab.name.as_str()),
                        None,
                        now,
                    );
                }
            }
            LayoutAsk::Reset => {
                if let Some(connection) = &tab.connection {
                    self.prefs.pinned_layouts.remove(connection);
                    self.prefs.column_layouts.remove(connection);
                }
                let services = session.services;
                let columns = &mut session.columns;
                [columns.sftp, columns.vnc, columns.ssh] = [!services.sftp, !services.vnc, !services.ssh];
                columns.widths = [0.0; 3];
                columns.heights = [0.0; 3];
                columns.maximized = None;
                columns.defaults = self.prefs.layout;
            }
        }
    }

    /// One session under the tab bar, or alone in its own `window`, with
    /// the way back to the main window in place of the bar.
    fn session_tab_ui(
        &mut self,
        ui: &mut egui::Ui,
        id: TabId,
        click: &mut Option<TabClick>,
        numbers: bool,
        window: bool,
    ) {
        let ctx = ui.ctx().clone();
        // Ctrl+B stays with a terminal or remote screen that holds the keys,
        // where it means something to the remote side (tmux, for one).
        let keys_free = !ctx.egui_wants_keyboard_input()
            && self.settings.is_none()
            && !self.grab.as_ref().is_some_and(KeyboardGrab::is_active);
        let keys = shortcuts::current(&ctx);
        if !window && keys_free && ctx.input_mut(|input| keys.pressed(input, shortcuts::Action::Sidebar)) {
            self.session_side = !self.session_side;
        }
        if !window && self.session_side {
            let (action, picked) = self.catalog_view.session_sidebar(ui, &self.catalog);
            if picked {
                *click = Some(TabClick::Catalog);
            }
            if let Some(action) = action {
                self.catalog_action(&ctx, action);
            }
        }
        if !window {
            let away = self.away();
            let view =
                BarView::main(&self.sessions, &away, self.wall_tabs(), numbers, Some(self.session_side));
            tab_bar_panel(ui, &self.sessions, &view, click);
        }
        let meta = self.sessions.get(id).map(|tab| {
            let columns = match &tab.state {
                TabState::Open(session) => Some(&session.columns),
                _ => None,
            };
            self.head_meta(&ctx, tab.connection.as_deref(), columns)
        });
        let meta = meta.unwrap_or_default();
        let Some(tab) = self.sessions.get_mut(id) else { return };
        let session = match &mut tab.state {
            TabState::Connecting(_) => {
                let theme = theme::current(&ctx);
                let connection = tab.connection.as_deref().and_then(|id| self.catalog.get(id));
                let destination = connection.map(|c| Destination::of(c, &self.catalog));
                let jump =
                    connection.and_then(|c| target::Jump::resolve(&c.ssh.jump, &self.catalog.connections));
                let head = Head {
                    tab: id,
                    state: Some((theme.warn, t!("session-state-connecting"))),
                    failed: false,
                    columns: connection.map(|c| (c.services, None)),
                    ended: false,
                    jump: jump.as_ref(),
                    vnc: connection.and_then(vnc_route),
                    ports: None,
                    summary: None,
                    meta: &meta,
                };
                let head = session_head(ui, head);
                if connecting_ui(ui, &tab.name, destination.as_ref()) || head.close {
                    *click = Some(TabClick::Close(id));
                }
                return;
            }
            TabState::Failed(failure) => {
                let theme = theme::current(&ctx);
                let connection = tab.connection.as_deref().and_then(|id| self.catalog.get(id));
                let destination = connection.map(|c| Destination::of(c, &self.catalog));
                let services = connection.map(|c| (c.services, None));
                let jump =
                    connection.and_then(|c| target::Jump::resolve(&c.ssh.jump, &self.catalog.connections));
                let head = Head {
                    tab: id,
                    state: Some((theme.danger, t!("session-state-failed"))),
                    failed: true,
                    columns: services,
                    ended: true,
                    jump: jump.as_ref(),
                    vnc: connection.and_then(vnc_route),
                    ports: None,
                    summary: None,
                    meta: &meta,
                };
                let head = session_head(ui, head);
                if head.close {
                    *click = Some(TabClick::Close(id));
                }
                if head.edit
                    && let Some(connection) = tab.connection.clone()
                {
                    self.catalog_action(&ctx, CatalogAction::Edit(connection));
                    return;
                }
                if let Some(ask) = head.layout {
                    self.layout_ask(id, ask);
                    return;
                }
                let editable = tab.form.is_some()
                    || tab.connection.as_ref().is_some_and(|id| self.catalog.get(id).is_some());
                match failure_ui(ui, &tab.name, failure, destination.as_ref(), editable) {
                    Some(FailureClick::Retry) => self.retry_tab(&ctx, id),
                    Some(FailureClick::Edit) => match tab.connection.clone() {
                        Some(connection) => self.catalog_action(&ctx, CatalogAction::Edit(connection)),
                        None => self.edit_quick(id),
                    },
                    Some(FailureClick::Copy) => {
                        ctx.copy_text(failure.details(&tab.name));
                        self.notices.push(NoticeKind::Ok, t!("failure-copied"), None, Instant::now());
                    }
                    None => {}
                }
                return;
            }
            TabState::Open(session) => session,
        };
        // An SSH-only session has no reconnect loop: a closed connection
        // ends it.
        let ssh_closed =
            session.vnc.is_none() && session.ssh.as_ref().is_some_and(|ssh| ssh.link.is_closed());
        if ssh_closed {
            return self.fail(id, failure::Stage::Lost, t!("failure-ssh-closed"));
        }
        let Some(grab) = &mut self.grab else { return };
        let terminal = self.prefs.terminal();
        let folder = tab.connection.as_ref().and_then(|id| self.catalog.get(id)).map(|c| c.folder.as_str());
        if let Some(column) = &mut session.terminal {
            let applies = |x: &&SavedCommand| {
                !x.is_blank() && folder.map_or(x.scope.is_empty(), |folder| x.applies_to(folder))
            };
            column.saved = self.catalog.commands.iter().filter(applies).cloned().collect();
            column.vars = match tab.connection.as_ref().and_then(|id| self.catalog.get(id)) {
                Some(connection) => terminal::vars::Vars::of(connection),
                None => terminal::vars::Vars::new(&session.name, &session.host, "", &[]),
            };
        }
        let SessionClick { head, action, stop, saved } =
            session_ui(ui, id, session, &meta, grab, self.prefs.release_key(), &terminal);
        if let Some((_, view)) = &mut session.vnc {
            for (kind, text) in view.files.take_notices() {
                self.notices.push(kind, text, None, Instant::now());
            }
        }
        if let (Some(connection), Some(pin)) =
            (&tab.connection, session.sftp.as_mut().and_then(SftpColumn::take_start_pin))
        {
            self.sftp_pin = Some((connection.clone(), pin));
        }
        if let (Some(connection), Some(pinned)) =
            (&tab.connection, &meta.group.as_ref().and(Some(meta.pinned)))
            && *pinned
        {
            let layout = pinned_layout(&session.columns);
            if self.prefs.pinned_layouts.get(connection) != Some(&layout) {
                self.prefs.pinned_layouts.insert(connection.clone(), layout);
            }
        }
        match saved {
            Some(Ok(path)) => {
                let path = path.display().to_string();
                let copy =
                    notices::Action { label: t!("app-copy-path"), run: NoticeAction::Copy(path.clone()) };
                self.notices.push(
                    NoticeKind::Ok,
                    t!("session-snapshot-saved", path = path),
                    Some(copy),
                    Instant::now(),
                );
            }
            Some(Err(error)) => {
                self.notices.error(t!("session-snapshot-failed", error = error), Instant::now())
            }
            None => {}
        }
        let connection = tab.connection.clone();
        let editable = connection.as_ref().is_some_and(|id| self.catalog.get(id).is_some());
        let jump = session.jump.as_ref().map(|jump| jump.label.as_str());
        let edit = match &mut session.ports {
            Some(ports) => ports.dialog(&ctx, &session.name, &session.host, jump, editable).is_some(),
            None => false,
        };
        if stop {
            self.fail(id, failure::Stage::Lost, t!("failure-stopped"));
            return;
        }
        if let Some(column) = head.missing {
            grab.set_active(false);
            let saved = connection.as_ref().and_then(|id| self.catalog.get(id)).map(|c| c.services);
            let ssh_failed =
                session.ssh_failed.as_ref().map(|failed| (failed.reason.as_str(), failed.refused));
            let vnc_failed = session.vnc_failed.as_deref();
            let why = service_help::Why::of(column, session.services, saved, vnc_failed, ssh_failed);
            self.service_help = Some(service_help::ServiceHelp::new(id, column, why, saved.is_some()));
        }
        if head.save_quick {
            grab.set_active(false);
            let connection = quick_connection(session);
            self.editor = Some(ConnectionForm::new(connection, true, &self.catalog.connections));
        }
        match action {
            Some(terminal::Action::QuickConnect(target)) => {
                if let Some(args) = quick_connect_args(&target) {
                    self.open_args(&ctx, args);
                }
            }
            Some(terminal::Action::ConfirmSaved(command)) => {
                let (name, address) = (session.name.clone(), session.address.clone());
                self.confirm_command = Some(ConfirmCommand { tab: id, command, name, address });
            }
            Some(terminal::Action::Multi) => {
                let sessions = self.open_sessions();
                let ids = connection.clone().map(|id| vec![id]);
                let source = multi_view::Source::Sessions;
                self.multi = Some(multi_view::MultiWizard::new(source, ids, &self.catalog, &sessions));
            }
            Some(terminal::Action::EditCommands) if self.settings.is_none() => {
                if let Some(grab) = &mut self.grab {
                    grab.set_active(false);
                }
                self.settings = Some(SettingsView::at(&self.prefs, settings_view::Pane::Commands));
            }
            Some(terminal::Action::LogSaved(path)) => {
                let path = path.display().to_string();
                let copy =
                    notices::Action { label: t!("app-copy-path"), run: NoticeAction::Copy(path.clone()) };
                self.notices.push(
                    NoticeKind::Ok,
                    t!("terminal-log-saved", path = path),
                    Some(copy),
                    Instant::now(),
                );
            }
            Some(terminal::Action::LogFailed(error)) => self.notices.error(error, Instant::now()),
            Some(terminal::Action::EditCommands) | None => {}
        }
        if head.close {
            *click = Some(TabClick::Close(id));
        }
        if (edit || head.edit)
            && let Some(connection) = connection
        {
            self.catalog_action(&ctx, CatalogAction::Edit(connection));
        }
        if let Some(ask) = head.layout {
            self.layout_ask(id, ask);
        }
    }

    /// The status bar under every tab: the notice, or the state of the
    /// shown tab when there is none.
    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let now = Instant::now();
        let theme = theme::current(ui.ctx());
        let on_catalog = self.sessions.active_mut().is_none() && true;
        let wall = self
            .shown_wall()
            .map(|wall| t!("wall-status", name = wall.name(), summary = wall.view.summary()));
        let summary = match self.sessions.active_mut() {
            Some((_, tab)) => t!("status-session", name = tab.name.as_str(), state = tab_state(tab)),
            None if let Some(wall) = wall => wall,
            None => {
                on_catalog.then(|| self.catalog_view.status(&self.catalog)).flatten().unwrap_or_else(|| {
                    t!(
                        "status-catalog",
                        connections = self.catalog.connections.len(),
                        sessions = self.sessions.len()
                    )
                })
            }
        };
        let release_key = crate::prefs::release_key_label(self.prefs.release_key());
        let keys = shortcuts::current(ui.ctx());
        let (sidebar, cycle) = (keys.text(shortcuts::Action::Sidebar), keys.text(shortcuts::Action::Cycle));
        let hint = match self.sessions.active_mut() {
            Some((_, Tab { state: TabState::Open(session), .. }))
                if takes_keyboard(session.vnc.as_ref().map(|(_, view)| &**view), session.columns.vnc) =>
            {
                Some(t!("status-session-hint-vnc", key = release_key, sidebar = sidebar, cycle = cycle))
            }
            Some(_) => Some(t!("status-session-hint", sidebar = sidebar, cycle = cycle)),
            None => on_catalog.then(|| self.catalog_view.hint(&keys)),
        };
        let mut clicked = None;
        let frame = egui::Frame::NONE
            .fill(theme.panel.color32())
            .inner_margin(egui::Margin::symmetric(style::SPACE_3 as i8, 0));
        egui::Panel::bottom("status-bar")
            .exact_size(style::STATUS_BAR_HEIGHT)
            .resizable(false)
            .frame(frame)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| match self.notices.current(now) {
                    Some(notice) => {
                        let action = notice.action.as_ref().map(|action| action.label.as_str());
                        clicked =
                            components::notice(ui, notice.kind, &notice.text, action, &t!("notice-close"));
                    }
                    // The hint shares the line; under it, it pushed the bar's text out of sight.
                    None => {
                        let caption = |text: String| {
                            egui::RichText::new(text)
                                .size(style::TEXT_CAPTION)
                                .color(theme.text_weak.color32())
                        };
                        ui.label(caption(summary));
                        if let Some(hint) = hint {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(caption(hint)).truncate());
                            });
                        }
                    }
                });
            });
        if let Some(wait) = self.notices.next_change(now) {
            ui.ctx().request_repaint_after(wait);
        }
        let Some(clicked) = clicked else { return };
        let run = self.notices.dismiss();
        if clicked != components::NoticeClick::Action {
            return;
        }
        match run {
            Some(NoticeAction::Reopen(id)) => self.open_connection(ui.ctx(), &id),
            Some(NoticeAction::Undo) => self.undo_catalog(ui.ctx()),
            Some(NoticeAction::RestorePrefs(old)) => {
                self.prefs = *old;
                if let Some(settings) = &mut self.settings {
                    *settings = SettingsView::new(&self.prefs);
                }
            }
            Some(NoticeAction::RestoreLayout(old)) => self.prefs.layout = old,
            Some(NoticeAction::OpenUpdates) => {
                let mut settings = SettingsView::new(&self.prefs);
                settings.pane = settings_view::Pane::Updates;
                self.settings = Some(settings);
            }
            Some(NoticeAction::Copy(text)) => ui.ctx().copy_text(text),
            Some(NoticeAction::StopOpening) => self.open_queue.stop(),
            None => {}
        }
    }

    fn tab_click(&mut self, ctx: &egui::Context, click: TabClick) {
        match click {
            TabClick::Catalog => {
                self.sessions.show_catalog();
                self.wall_shown = None;
            }
            TabClick::Wall(number) => {
                self.sessions.show_catalog();
                self.wall_shown = Some(number);
            }
            TabClick::CloseWall(number) => self.close_wall(number),
            TabClick::Activate(id) => self.activate_tab(ctx, id),
            TabClick::Close(id) => {
                let busy = match self.sessions.get(id) {
                    Some(Tab { state: TabState::Open(session), .. }) => {
                        session.sftp.as_ref().map(sftp::SftpColumn::busy).unwrap_or_default()
                    }
                    _ => Vec::new(),
                };
                if busy.is_empty() || self.close_no_ask.contains(&id) {
                    self.close_tab(id);
                } else {
                    self.close_prompt = Some((id, busy));
                }
            }
            TabClick::Sidebar if self.sessions.active().is_some() => self.session_side = !self.session_side,
            TabClick::Sidebar => self.catalog_view.rail = !self.catalog_view.rail,
            TabClick::Open => self.opener = Some(opener::Opener::default()),
            TabClick::Reconnect(id) => {
                self.sessions.activate(id);
                self.retry_tab(ctx, id);
            }
            TabClick::Duplicate(id) => {
                if let Some(connection) = self.sessions.get(id).and_then(|tab| tab.connection.clone()) {
                    self.open_connection(ctx, &connection);
                }
            }
            TabClick::CloseOthers(id) => {
                let others: Vec<TabId> =
                    self.sessions.iter().map(|(other, _)| other).filter(|&other| other != id).collect();
                for other in others {
                    self.close_tab(other);
                }
                self.sessions.activate(id);
            }
            TabClick::SaveQuick(id) => {
                if let Some(Tab { state: TabState::Open(session), .. }) = self.sessions.get(id) {
                    let connection = quick_connection(session);
                    self.editor = Some(ConnectionForm::new(connection, true, &self.catalog.connections));
                }
            }
            TabClick::Detach(id) => self.detach(ctx, id, None),
            TabClick::Attach(id) => self.attach(ctx, id),
            TabClick::Drop(drag) => self.drop_tab(ctx, drag),
            TabClick::CloseWindow(key) => self.end_window(ctx, key, true),
            TabClick::DetachWall(number, at) => {
                if let Some(wall) = self.walls.iter_mut().find(|wall| wall.number == number) {
                    wall.window = Some(window_place(None, at, ctx.pixels_per_point(), screens::shows));
                }
                if self.wall_shown == Some(number) {
                    self.wall_shown = None;
                }
            }
            TabClick::AttachWall(number) => {
                if let Some(wall) = self.walls.iter_mut().find(|wall| wall.number == number) {
                    wall.window = None;
                }
                self.sessions.show_catalog();
                self.wall_shown = Some(number);
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
            }
            TabClick::AttachWindow(key) => self.end_window(ctx, key, false),
        }
    }

    /// The tabs in windows of their own.
    fn away(&self) -> Vec<TabId> {
        self.windows.iter().flat_map(|window| window.tabs.iter().copied()).collect()
    }

    fn window_of(&self, id: TabId) -> Option<usize> {
        self.windows.iter().position(|window| window.tabs.contains(&id))
    }

    /// A tab clicked: shown in its bar, and its window brought forward
    /// when it lives in a window of its own.
    fn activate_tab(&mut self, ctx: &egui::Context, id: TabId) {
        match self.window_of(id) {
            Some(index) => {
                let window = &mut self.windows[index];
                window.active = id;
                ctx.send_viewport_cmd_to(window.viewport(), egui::ViewportCommand::Focus);
            }
            None => self.sessions.activate(id),
        }
    }

    /// Into a new window: by the menu or the shortcut where the
    /// connection's last window was, or where a dragged tab was let go.
    /// The only tab of a session window stays where it is.
    fn detach(&mut self, ctx: &egui::Context, id: TabId, at: Option<egui::Pos2>) {
        let Some(connection) = self.sessions.get(id).map(|tab| tab.connection.clone()) else { return };
        if let Some(index) = self.window_of(id) {
            if self.windows[index].tabs.len() == 1 {
                ctx.send_viewport_cmd_to(self.windows[index].viewport(), egui::ViewportCommand::Focus);
                return;
            }
            self.leave_window(index, id);
        } else {
            self.leave_main(id);
        }
        let kept = connection.as_deref().and_then(|id| self.prefs.window_places.get(id)).copied();
        let place = window_place(kept, at, ctx.pixels_per_point(), screens::shows);
        self.next_window += 1;
        self.windows.push(SessionWindow {
            key: self.next_window,
            tabs: vec![id],
            active: id,
            grab: Some(KeyboardGrab::unavailable()),
            place,
            now: None,
            asking: false,
        });
    }

    /// Back into the tab bar of the main window, shown: where it was
    /// before it left, as the bar keeps the order of every session.
    fn attach(&mut self, ctx: &egui::Context, id: TabId) {
        if let Some(index) = self.window_of(id) {
            self.leave_window(index, id);
        }
        if self.sessions.get(id).is_some() {
            self.sessions.activate(id);
            self.wall_shown = None;
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        }
    }

    /// A tab let go in a bar or out of every bar.
    fn drop_tab(&mut self, ctx: &egui::Context, drag: tab_drag::Drag) {
        match drag.target {
            tab_drag::Target::Out(at) => self.detach(ctx, drag.tab, at),
            tab_drag::Target::Bar { bar: tab_drag::Bar::Main, before } => {
                self.attach(ctx, drag.tab);
                self.sessions.move_before(drag.tab, before);
            }
            tab_drag::Target::Bar { bar: tab_drag::Bar::Window(key), before } => {
                if !self.windows.iter().any(|window| window.key == key) {
                    return;
                }
                match self.window_of(drag.tab) {
                    Some(index) if self.windows[index].key != key => self.leave_window(index, drag.tab),
                    Some(index) => self.windows[index].tabs.retain(|id| *id != drag.tab),
                    None => self.leave_main(drag.tab),
                }
                let Some(window) = self.windows.iter_mut().find(|window| window.key == key) else { return };
                let at = before
                    .and_then(|before| window.tabs.iter().position(|id| *id == before))
                    .unwrap_or(window.tabs.len());
                window.tabs.insert(at, drag.tab);
                window.active = drag.tab;
                ctx.send_viewport_cmd_to(window.viewport(), egui::ViewportCommand::Focus);
            }
        }
        // The bars that drew the insertion line take it away.
        for window in &self.windows {
            ctx.request_repaint_of(window.viewport());
        }
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }

    /// A tab leaves the main window's bar: the keyboard goes back, as when
    /// switching tabs.
    fn leave_main(&mut self, id: TabId) {
        if let Some(grab) = &mut self.grab {
            grab.set_active(false);
        }
        if self.sessions.active() == Some(id) {
            self.sessions.show_catalog();
        }
    }

    /// A tab leaves its session window, which keeps its place for the
    /// connection; the window closes with its last tab.
    fn leave_window(&mut self, index: usize, id: TabId) {
        let window = &mut self.windows[index];
        let Some(at) = window.tabs.iter().position(|tab| *tab == id) else { return };
        window.tabs.remove(at);
        if window.active == id
            && let Some(next) = window.tabs.get(at.min(window.tabs.len().saturating_sub(1)))
        {
            window.active = *next;
        }
        if let Some(grab) = &mut window.grab {
            grab.set_active(false);
        }
        let now = window.now;
        if window.tabs.is_empty() {
            self.windows.remove(index);
        }
        let connection = self.sessions.get(id).and_then(|tab| tab.connection.clone());
        if let (Some(now), Some(connection)) = (now, connection) {
            self.prefs.window_places.insert(connection, now);
        }
    }

    /// A tab shown in the main window (Ctrl+number, a notice) that lives in
    /// a window of its own brings that window to the front instead. Runs
    /// before the main window draws, so no session is drawn in two windows.
    fn raise_away_tab(&mut self, ctx: &egui::Context) {
        let Some(active) = self.sessions.active() else { return };
        if let Some(index) = self.window_of(active) {
            let window = &mut self.windows[index];
            window.active = active;
            ctx.send_viewport_cmd_to(window.viewport(), egui::ViewportCommand::Focus);
            self.sessions.show_catalog();
        }
    }

    /// Each session window, with its own tab bar and the session of its
    /// shown tab drawn as in the main window. Closing it asks whether its
    /// sessions close or come back, so no session is left without a window.
    fn session_windows_ui(&mut self, ctx: &egui::Context, click: &mut Option<TabClick>) {
        let sessions = &self.sessions;
        for window in &mut self.windows {
            window.tabs.retain(|id| sessions.get(*id).is_some());
            if !window.tabs.contains(&window.active)
                && let Some(first) = window.tabs.first()
            {
                window.active = *first;
            }
        }
        self.windows.retain(|window| !window.tabs.is_empty());
        let keys: Vec<u64> = self.windows.iter().map(|window| window.key).collect();
        tab_drag::keep_bars(ctx, |bar| match bar {
            tab_drag::Bar::Main => true,
            tab_drag::Bar::Window(key) => keys.contains(&key),
        });
        for index in 0..self.windows.len() {
            let window = &self.windows[index];
            let (id, viewport, place) = (window.active, window.viewport(), window.place);
            let name = self.sessions.get(id).map(|tab| tab.name.clone()).unwrap_or_default();
            let mut builder = egui::ViewportBuilder::default()
                .with_title(t!("session-window-title", name = name.as_str()))
                .with_app_id("io.github.lucaswotta.Trinect")
                .with_icon(app_icon())
                .with_inner_size([place.width, place.height])
                .with_min_inner_size([480.0, 320.0])
                .with_decorations(false);
            if let (Some(x), Some(y)) = (place.x, place.y) {
                builder = builder.with_position([x, y]);
            }
            ctx.show_viewport_immediate(viewport, builder, |ui, _| {
                let ctx = ui.ctx().clone();
                if ctx.input(|input| input.viewport().close_requested()) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    self.windows[index].asking = true;
                }
                let (outer, size) =
                    ctx.input(|input| (input.viewport().outer_rect, input.content_rect().size()));
                self.windows[index].now = Some(prefs::WindowPlace {
                    x: outer.map(|rect| rect.min.x),
                    y: outer.map(|rect| rect.min.y),
                    width: size.x,
                    height: size.y,
                });
                self.window_keys(&ctx, index, click);
                let view = BarView::window(&self.windows[index]);
                tab_bar_panel(ui, &self.sessions, &view, click);
                std::mem::swap(&mut self.grab, &mut self.windows[index].grab);
                self.session_tab_ui(ui, id, click, false, true);
                std::mem::swap(&mut self.grab, &mut self.windows[index].grab);
                if self.windows[index].asking {
                    self.window_close_ui(&ctx, index, click);
                }
                window_chrome::resize_edges(&ctx);
            });
        }
    }

    /// The shortcuts a session window answers itself: moving its tab out,
    /// and the search and settings, which live in the main window.
    fn window_keys(&mut self, ctx: &egui::Context, index: usize, click: &mut Option<TabClick>) {
        let captured = self.windows[index].grab.as_ref().is_some_and(KeyboardGrab::is_active);
        if captured || self.dialog_open() {
            return;
        }
        let keys = shortcuts::current(ctx);
        let (detach, search, settings) = ctx.input_mut(|input| {
            (
                keys.pressed(input, shortcuts::Action::Detach),
                keys.pressed(input, shortcuts::Action::Search),
                keys.pressed(input, shortcuts::Action::Settings),
            )
        });
        if detach && self.windows[index].tabs.len() > 1 {
            *click = Some(TabClick::Detach(self.windows[index].active));
        }
        if search || settings {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
        if search {
            self.sessions.show_catalog();
            self.wall_shown = None;
            self.catalog_view.find_next = true;
        }
        if settings {
            self.settings = Some(SettingsView::new(&self.prefs));
        }
    }

    /// Closing a session window: its sessions close, or come back to the
    /// main window, or the window stays.
    fn window_close_ui(&mut self, ctx: &egui::Context, index: usize, click: &mut Option<TabClick>) {
        let window = &self.windows[index];
        let key = window.key;
        let busy: Vec<String> = window
            .tabs
            .iter()
            .filter_map(|id| match self.sessions.get(*id) {
                Some(Tab { state: TabState::Open(session), .. }) => {
                    session.sftp.as_ref().map(sftp::SftpColumn::busy)
                }
                _ => None,
            })
            .flatten()
            .collect();
        let count = window.tabs.len();
        let theme = theme::current(ctx);
        let mut answer = None;
        let title = t!("window-close-title", count = count);
        let modal = components::dialog(ctx, egui::Id::unique(("window-close", key)), style::DIALOG_M, |ui| {
            if components::dialog_header_colored(
                ui,
                Icon::Alert,
                Some(theme.warn.color32()),
                &title,
                None,
                true,
            ) {
                answer = Some(None);
            }
            components::dialog_body(ui, |ui| {
                ui.label(t!("window-close-body", count = count));
                if !busy.is_empty() {
                    ui.label(t!("close-stops"));
                    for item in &busy {
                        ui.label(egui::RichText::new(format!("• {item}")).color(theme.text_strong.color32()));
                    }
                }
            });
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    if ui.add(components::button(t!("app-cancel"))).clicked() {
                        answer = Some(None);
                    }
                    let back = ui.add(components::button(t!("tab-menu-back")));
                    if ui.memory(|memory| memory.focused().is_none()) {
                        back.request_focus();
                    }
                    if back.clicked() {
                        answer = Some(Some(TabClick::AttachWindow(key)));
                    }
                    if ui.add(components::danger(t!("window-close-all", count = count))).clicked() {
                        answer = Some(Some(TabClick::CloseWindow(key)));
                    }
                },
            );
        });
        if modal.should_close() && answer.is_none() {
            answer = Some(None);
        }
        let Some(chosen) = answer else { return };
        self.windows[index].asking = false;
        if chosen.is_some() {
            *click = chosen;
        }
    }

    /// The keys of a closing session window, each brought back or closed.
    fn end_window(&mut self, ctx: &egui::Context, key: u64, close: bool) {
        let Some(window) = self.windows.iter().find(|window| window.key == key) else { return };
        for id in window.tabs.clone() {
            if close {
                if let Some(index) = self.window_of(id) {
                    self.leave_window(index, id);
                }
                self.close_tab(id);
            } else {
                self.attach(ctx, id);
            }
        }
    }

    /// The check at opening, once a day when it is on, and the notice of a
    /// newer release, once per release.
    fn update_tick(&mut self, ctx: &egui::Context) {
        let now = port_check::unix_now();
        let due = self.prefs.update_checked.is_none_or(|last| now.saturating_sub(last) >= 24 * 60 * 60);
        if self.prefs.update_check && due {
            self.prefs.update_checked = Some(now);
            update::Updater::global().check(ctx, self.prefs.update_channel);
        }
        if let update::State::Available(release) = update::Updater::global().state()
            && self.update_told.as_deref() != Some(release.version.as_str())
        {
            let action = notices::Action { label: t!("update-see"), run: NoticeAction::OpenUpdates };
            self.notices.push(
                NoticeKind::Info,
                t!("update-available", version = release.version.as_str()),
                Some(action),
                Instant::now(),
            );
            self.update_told = Some(release.version);
        }
    }

    /// Closing the main window with session windows open asks before it
    /// takes them along.
    fn quit_ui(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.viewport().close_requested())
            && !self.windows.is_empty()
            && !self.quit_confirmed
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.quit_asking = true;
        }
        if !self.quit_asking {
            return;
        }
        let count: usize = self.windows.iter().map(|window| window.tabs.len()).sum();
        let theme = theme::current(ctx);
        let mut answer = None;
        let title = t!("quit-windows-title");
        let modal = components::dialog(ctx, egui::Id::unique("quit-windows"), style::DIALOG_S, |ui| {
            if components::dialog_header_colored(
                ui,
                Icon::Alert,
                Some(theme.warn.color32()),
                &title,
                None,
                true,
            ) {
                answer = Some(false);
            }
            components::dialog_body(ui, |ui| {
                ui.label(t!("quit-windows-body", windows = self.windows.len(), count = count));
            });
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    let stay = ui.add(components::button(t!("close-stay")));
                    if ui.memory(|memory| memory.focused().is_none()) {
                        stay.request_focus();
                    }
                    if stay.clicked() {
                        answer = Some(false);
                    }
                    if ui.add(components::danger(t!("quit-windows-close"))).clicked() {
                        answer = Some(true);
                    }
                },
            );
        });
        if modal.should_close() && answer.is_none() {
            answer = Some(false);
        }
        let Some(quit) = answer else { return };
        self.quit_asking = false;
        if quit {
            self.quit_confirmed = true;
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for Trinect {
    /// Keys typed in the frame of a click reach the field the click
    /// focuses, a frame later.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        let mut events = std::mem::take(&mut self.deferred_input);
        events.append(&mut raw_input.events);
        self.deferred_input = keyboard::defer_after_focus_move(&mut events);
        raw_input.events = events;
        if !self.deferred_input.is_empty() {
            ctx.request_repaint();
        }
    }

    /// Connections deleted and still undoable leave the vault now.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.prefs != self.saved_prefs
            && let Err(error) = self.save_prefs()
        {
            eprintln!("{error}");
        }
        for id in self.undo.pending_deletes() {
            if let Err(error) = vault::delete_all(&id) {
                eprintln!("{error}");
            }
        }
        for window in &self.windows {
            for id in &window.tabs {
                let connection = self.sessions.get(*id).and_then(|tab| tab.connection.clone());
                if let (Some(now), Some(connection)) = (window.now, connection) {
                    self.prefs.window_places.insert(connection, now);
                }
            }
        }
        // Quitting closes the sessions too.
        for (_, tab) in self.sessions.iter() {
            remember_layout(&mut self.prefs.column_layouts, tab.connection.as_deref(), &tab.state);
        }
        self.save_prefs_if_changed();
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.check_tick(&ctx);
        let focused = ctx.memory(|memory| memory.focused());
        self.handle_messages(&ctx);
        self.open_handed(&ctx);
        self.mcp_tick(&ctx);
        self.pump_open_queue(&ctx);
        self.poll_ports(&ctx);
        // The catalog and the sidebar beside a session both open groups.
        self.catalog_view.open_many_ask_above = self.prefs.open_many_ask_above;
        self.sync_language();
        self.sync_theme(&ctx);
        shortcuts::set_current(&ctx, shortcuts::Shortcuts::from_prefs(&self.prefs.shortcuts));
        if ctx.zoom_factor() != self.prefs.zoom() {
            ctx.set_zoom_factor(self.prefs.zoom());
        }
        self.sync_terminal_font(&ctx);
        self.grab.get_or_insert_with(|| KeyboardGrab::new(frame, &ctx));
        let numbers = self.tab_shortcuts(&ctx);
        self.help_keys(&ctx);
        self.raise_away_tab(&ctx);
        self.follow_shown_tab(&ctx);
        self.host_key_ui(&ctx);
        self.key_changed_ui(&ctx);
        self.login_ui(&ctx);
        self.close_prompt_ui(&ctx);
        self.quit_ui(&ctx);
        self.update_tick(&ctx);

        self.status_bar(ui);
        self.mcp_banner(ui);
        let mut click = None;
        let wall = self.shown_wall().map(|wall| wall.number);
        match self.sessions.active() {
            None if let Some(number) = wall => self.wall_ui(ui, &mut click, numbers, number),
            None => self.home_ui(ui, &mut click, numbers),
            Some(id) => self.session_tab_ui(ui, id, &mut click, numbers, false),
        }
        self.session_windows_ui(&ctx, &mut click);
        self.pause_hidden_screens(&ctx);
        self.wall_windows_ui(&ctx, &mut click);
        // After the windows too: a tab moved out keeps its SFTP column.
        self.save_sftp_pin();
        self.dialogs_ui(&ctx);
        self.mcp_ask_ui(&ctx);
        window_chrome::resize_edges(&ctx);
        if let Some(click) = click {
            self.tab_click(&ctx, click);
        }
        self.return_focus(&ctx, focused);
    }
}

/// Reads the summary of the machine on a channel of its own, apart from
/// the terminal; a server that cannot answer leaves the header as is.
fn read_summary(
    runtime: &Runtime,
    tx: &mpsc::Sender<Message>,
    ctx: &egui::Context,
    tab: TabId,
    link: Arc<Link>,
) {
    let (tx, ctx) = (tx.clone(), ctx.clone());
    runtime.spawn(async move {
        let ran = async { link.connection().await?.exec(machine_summary::COMMAND, None).await }.await;
        let summary = ran.ok().and_then(|ran| {
            MachineSummary::parse(&String::from_utf8_lossy(&ran.output)).filter(|_| ran.code == Some(0))
        });
        if let Some(summary) = summary {
            let _ = tx.send(Message::Summary(tab, summary));
            ctx.request_repaint();
        }
    });
}

/// The action that opens the catalog connection again, when there is one.
fn reopen(connection: Option<String>) -> Option<notices::Action<NoticeAction>> {
    connection.map(|id| notices::Action { label: t!("app-reopen"), run: NoticeAction::Reopen(id) })
}

/// The state word of the tab, as the Fluent selector of `status-session`.
fn tab_state(tab: &Tab) -> &'static str {
    match &tab.state {
        TabState::Connecting(_) => "connecting",
        TabState::Failed(_) => "failed",
        TabState::Open(session) => failure::session_state(
            false,
            session.vnc.as_ref().map(|(_, view)| (view.gave_up, view.status.is_some())),
            session.ssh.as_ref().is_some_and(|ssh| ssh.link.is_closed()),
        ),
    }
}

/// What a tab bar holds: the main window's, with Catalog, the wall and
/// "+", or a session window's, with its own tabs only.
struct BarView {
    bar: tab_drag::Bar,
    shown: Vec<TabId>,
    active: Option<TabId>,
    walls: Vec<WallTab>,
    numbers: bool,
    side: Option<bool>,
    /// The tabs in session windows, listed by the main bar.
    away: Vec<TabId>,
}

impl BarView {
    fn main(
        sessions: &Tabs<Tab>,
        away: &[TabId],
        walls: Vec<WallTab>,
        numbers: bool,
        side: Option<bool>,
    ) -> Self {
        Self {
            bar: tab_drag::Bar::Main,
            shown: sessions.iter().map(|(id, _)| id).filter(|id| !away.contains(id)).collect(),
            active: sessions.active(),
            walls,
            numbers,
            side,
            away: away.to_vec(),
        }
    }

    fn window(window: &SessionWindow) -> Self {
        Self {
            bar: tab_drag::Bar::Window(window.key),
            shown: window.tabs.clone(),
            active: Some(window.active),
            walls: Vec::new(),
            numbers: false,
            side: None,
            away: Vec::new(),
        }
    }

    fn in_window(&self) -> bool {
        self.bar != tab_drag::Bar::Main
    }
}

fn tab_bar_panel(ui: &mut egui::Ui, sessions: &Tabs<Tab>, view: &BarView, click: &mut Option<TabClick>) {
    let id = match view.bar {
        tab_drag::Bar::Main => egui::Id::unique("tab-bar"),
        tab_drag::Bar::Window(key) => egui::Id::unique(("window-bar", key)),
    };
    egui::Panel::top(id)
        .exact_size(style::TAB_BAR_HEIGHT)
        .resizable(false)
        .frame(egui::Frame::NONE.fill(theme::current(ui.ctx()).panel.color32()))
        .show(ui, |ui| {
            if let Some(clicked) = window_chrome::title_bar(ui, |ui| tab_bar(ui, sessions, view)) {
                *click = Some(clicked);
            }
        });
}

/// A wall open in its tab or in a window of its own.
struct OpenWall {
    /// Names its tab and its window: the lowest number free when it opened.
    number: usize,
    view: wall::WallView,
    /// Where its window opened, while it is in one.
    window: Option<prefs::WindowPlace>,
}

impl OpenWall {
    fn name(&self) -> String {
        t!("wall-name", number = self.number)
    }

    fn title(&self) -> String {
        t!("wall-tab", name = self.name(), count = self.view.len())
    }
}

/// The number of a new wall: the lowest one no open wall has.
fn free_wall_number(used: &[usize]) -> usize {
    (1..).find(|number| !used.contains(number)).unwrap_or(1)
}

struct WallTab {
    number: usize,
    title: String,
    hint: String,
    close: String,
    active: bool,
}

/// The button of the groups sidebar while `side` tells whether it is open,
/// always in the first cell so it does not move when the sidebar does. Then
/// the tabs: Catalog, fixed, the wall while it is open, and one per session
/// in the order they opened. A session tab can be held and dragged to
/// another place, to another window's bar, or out into a window of its
/// own; Esc during the drag puts it back.
fn tab_bar(ui: &mut egui::Ui, sessions: &Tabs<Tab>, view: &BarView) -> Option<TabClick> {
    let theme = theme::current(ui.ctx());
    let ctx = ui.ctx().clone();
    let bar_rect = ui.max_rect();
    let mut click = None;
    let mut placed = Vec::new();
    let mut stopped = None;
    egui::ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.horizontal(|ui| {
            if let Some(open) = view.side {
                let height = ui.available_height().max(style::TAB_BAR_HEIGHT);
                let size = egui::vec2(style::TAB_BAR_HEIGHT, height);
                let (cell, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                let border = egui::Stroke::new(style::STROKE_THIN, theme.border.color32());
                ui.painter().vline(cell.right() - 0.5, cell.y_range(), border);
                let hint = if open { t!("catalog-rail-hint") } else { t!("catalog-rail-open-hint") };
                let button = controls::icon_btn(Icon::Sidebar, hint).ghost().small().large_icon();
                let place = egui::Rect::from_center_size(
                    cell.center(),
                    egui::Vec2::splat(style::CONTROL_HEIGHT_SMALL),
                );
                if controls::place(ui, place, button).clicked() {
                    click = Some(TabClick::Sidebar);
                }
            }
            if !view.in_window() {
                let catalog = t!("tabs-catalog");
                let home = components::bar_tab(
                    ui,
                    components::BarTab {
                        title: &catalog,
                        active: view.active.is_none() && !view.walls.iter().any(|wall| wall.active),
                        mark: components::TabMark::Icon(Icon::Catalog),
                        number: None,
                        close: None,
                        drag: false,
                    },
                );
                if home.response.clicked() {
                    click = Some(TabClick::Catalog);
                }
            }
            for wall in &view.walls {
                let shown = components::bar_tab(
                    ui,
                    components::BarTab {
                        title: &wall.title,
                        active: wall.active,
                        mark: components::TabMark::Icon(Icon::Wall),
                        number: None,
                        close: Some(&wall.close),
                        drag: true,
                    },
                );
                let response = shown.response.on_hover_text(&wall.hint);
                response.context_menu(|ui| {
                    menu::head(ui, None, &wall.title);
                    if menu::item(ui, &t!("tab-menu-window"), menu::Item::new(Icon::External)).clicked() {
                        click = Some(TabClick::DetachWall(wall.number, None));
                    }
                });
                // Dragged out of the bar, as a session tab. The pointer is
                // kept while it moves: past the window's edge egui loses it.
                let reach = egui::vec2(0.0, tab_drag::REORDER_REACH);
                let held = egui::Id::unique(("wall-drag-pointer", wall.number));
                if response.dragged()
                    && let Some(pointer) = ui.ctx().pointer_latest_pos()
                {
                    ui.ctx().data_mut(|data| data.insert_temp(held, pointer));
                }
                let pointer = ui.ctx().data(|data| data.get_temp::<egui::Pos2>(held));
                let out = pointer.is_some_and(|pointer| !bar_rect.expand2(reach).contains(pointer));
                if response.dragged()
                    && out
                    && let Some(pointer) = pointer
                {
                    egui::Area::new(egui::Id::unique(("wall-drag-preview", wall.number)))
                        .order(egui::Order::Tooltip)
                        .interactable(false)
                        .fixed_pos(pointer + egui::vec2(12.0, 12.0))
                        .show(ui.ctx(), |ui| {
                            egui::Frame::popup(ui.style()).show(ui, |ui| {
                                ui.label(egui::RichText::new(&wall.title).strong());
                                ui.label(
                                    egui::RichText::new(t!("tab-drag-new-window"))
                                        .size(style::TEXT_CAPTION)
                                        .color(theme.text_weak.color32()),
                                );
                            });
                        });
                }
                if response.drag_stopped() {
                    ui.ctx().data_mut(|data| data.remove::<egui::Pos2>(held));
                }
                if shown.close {
                    click = Some(TabClick::CloseWall(wall.number));
                } else if response.drag_stopped() && out {
                    let origin = ui.ctx().input(|input| input.viewport().inner_rect.map(|rect| rect.min));
                    let at = origin.zip(pointer).map(|(origin, pointer)| origin + pointer.to_vec2());
                    click = Some(TabClick::DetachWall(wall.number, at));
                } else if response.clicked() {
                    click = Some(TabClick::Wall(wall.number));
                }
            }
            let close = t!("tabs-close");
            for &id in &view.shown {
                let Some(tab) = sessions.get(id) else { continue };
                // Ctrl+number counts the tabs in other windows too.
                let index = sessions.iter().position(|(other, _)| other == id).unwrap_or(usize::MAX);
                let state = tab_state(tab);
                let mark = match state {
                    "connected" => components::TabMark::Dot(theme.ok.color32()),
                    "failed" => components::TabMark::Alert(theme.danger.color32()),
                    "lost" => components::TabMark::Dot(theme.danger.color32()),
                    _ => components::TabMark::Dot(theme.warn.color32()),
                };
                let shown = components::bar_tab(
                    ui,
                    components::BarTab {
                        title: &tab.name,
                        active: view.active == Some(id),
                        mark,
                        number: (view.numbers && index < 9).then_some(index + 1),
                        close: Some(&close),
                        drag: true,
                    },
                );
                let mut hint =
                    t!("tab-hint", name = tab.name.as_str(), host = tab.host.as_str(), state = state);
                if index < 9 && !view.in_window() {
                    hint = format!("{hint} \u{b7} Ctrl+{}", index + 1);
                }
                let response = shown.response.on_hover_text(hint);
                placed.push((id, response.rect));
                let alone = view.shown.len() == 1;
                response.context_menu(|ui| {
                    click = tab_menu(ui, id, tab, view.in_window(), alone).or(click.take());
                });
                if response.drag_started()
                    && let Some(pointer) = response.interact_pointer_pos()
                {
                    let target = tab_drag::Target::Bar { bar: view.bar, before: None };
                    tab_drag::set(&ctx, Some(tab_drag::Drag { tab: id, from: view.bar, target, pointer }));
                }
                if response.drag_stopped() {
                    stopped = Some(id);
                }
                if shown.close {
                    click = Some(TabClick::Close(id));
                } else if view.in_window() && response.double_clicked() {
                    click = Some(TabClick::Attach(id));
                } else if response.clicked() {
                    click = Some(TabClick::Activate(id));
                }
            }
            if !view.in_window() {
                ui.add_space(style::SPACE_1);
                let hint = t!("tabs-open", key = shortcuts::current(ui.ctx()).text(shortcuts::Action::Open));
                if components::icon_button(ui, Icon::Plus, hint).clicked() {
                    click = Some(TabClick::Open);
                }
                if let Some(raised) = away_menu(ui, sessions, &view.away) {
                    click = Some(TabClick::Activate(raised));
                }
            }
        });
    });
    let origin = ctx.input(|input| input.viewport().inner_rect.map(|rect| rect.min));
    let place = tab_drag::BarPlace { rect: bar_rect, origin, tabs: placed, viewport: ctx.viewport_id() };
    if let Some(dropped) = follow_drag(&ctx, sessions, view, &place, stopped) {
        click = Some(dropped);
    }
    // The insertion line, whichever bar the tab comes from.
    if let Some(drag) = tab_drag::current(&ctx)
        && let tab_drag::Target::Bar { bar, before } = drag.target
        && bar == view.bar
        && tab_drag::moves(drag.tab, drag.from, drag.target, &view.shown)
    {
        let x = tab_drag::marker_x(&place, before);
        let line = egui::Stroke::new(style::STROKE_FOCUS, theme.accent.color32());
        ui.painter().with_clip_rect(bar_rect).vline(x, bar_rect.y_range(), line);
    }
    tab_drag::record(&ctx, view.bar, place);
    click
}

/// The drag of a tab of this bar: where it would land, its preview under
/// the pointer, and the drop when the button is let go.
fn follow_drag(
    ctx: &egui::Context,
    sessions: &Tabs<Tab>,
    view: &BarView,
    place: &tab_drag::BarPlace,
    stopped: Option<TabId>,
) -> Option<TabClick> {
    let mut drag = tab_drag::current(ctx).filter(|drag| drag.from == view.bar)?;
    let (escape, down, pointer) = ctx.input(|input| {
        (input.key_pressed(egui::Key::Escape), input.pointer.any_down(), input.pointer.latest_pos())
    });
    // Let go where no tab heard it (the tab closed meanwhile) ends it too.
    if escape || (!down && stopped != Some(drag.tab)) {
        tab_drag::set(ctx, None);
        return None;
    }
    let mut bars = tab_drag::bars(ctx);
    bars.insert(view.bar, place.clone());
    if let Some(pointer) = pointer {
        drag.pointer = pointer;
        drag.target = tab_drag::target(drag.tab, drag.from, pointer, &bars);
    }
    // The other windows draw the insertion line or take it away.
    for other in bars.values().filter(|other| other.viewport != place.viewport) {
        ctx.request_repaint_of(other.viewport);
    }
    if stopped == Some(drag.tab) {
        tab_drag::set(ctx, None);
        return tab_drag::moves(drag.tab, drag.from, drag.target, &view.shown)
            .then_some(TabClick::Drop(drag));
    }
    tab_drag::set(ctx, Some(drag));
    if let Some(tab) = sessions.get(drag.tab) {
        drag_preview(ctx, tab, &drag);
    }
    None
}

/// The tab under the pointer while it is dragged: its name, the remote
/// screen when it has one, and what letting go does out of the bars.
fn drag_preview(ctx: &egui::Context, tab: &Tab, drag: &tab_drag::Drag) {
    let theme = theme::current(ctx);
    let screen = match &tab.state {
        TabState::Open(session) => session.vnc.as_ref().and_then(|(_, view)| view.texture()),
        _ => None,
    };
    egui::Area::new(egui::Id::unique("tab-drag-preview"))
        .order(egui::Order::Tooltip)
        .interactable(false)
        .fixed_pos(drag.pointer + egui::vec2(12.0, 12.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.label(egui::RichText::new(&tab.name).strong());
                if let Some(texture) = screen {
                    let size = texture.size_vec2();
                    let scale = (160.0 / size.x.max(1.0)).min(1.0);
                    ui.image((texture.id(), size * scale));
                }
                if matches!(drag.target, tab_drag::Target::Out(_)) {
                    ui.label(
                        egui::RichText::new(t!("tab-drag-new-window"))
                            .size(style::TEXT_CAPTION)
                            .color(theme.text_weak.color32()),
                    );
                }
            });
        });
}

/// "In other windows": the sessions in windows of their own, each
/// bringing its window forward.
fn away_menu(ui: &mut egui::Ui, sessions: &Tabs<Tab>, away: &[TabId]) -> Option<TabId> {
    if away.is_empty() {
        return None;
    }
    let mut raised = None;
    let button = components::icon_button(ui, Icon::External, t!("tabs-away", count = away.len()));
    egui::Popup::menu(&button).show(|ui| {
        menu::head(ui, None, &t!("tabs-away-title"));
        for &id in away {
            let Some(tab) = sessions.get(id) else { continue };
            if menu::item(ui, &tab.name, menu::Item::new(Icon::External)).clicked() {
                raised = Some(id);
            }
        }
    });
    raised
}

/// `tabMenu` of the mockup: the name, then what to do with the session.
/// In a session window, "Back to the main window" takes the place of "Move
/// to a new window", which stays while the window has other tabs.
fn tab_menu(ui: &mut egui::Ui, id: TabId, tab: &Tab, in_window: bool, alone: bool) -> Option<TabClick> {
    let mut click = None;
    menu::head(ui, None, &tab.name);
    let quick = tab.connection.is_none();
    let open = matches!(tab.state, TabState::Open(_));
    let reconnect = menu::Item::new(Icon::Refresh).enabled(!quick || tab.form.is_some());
    if menu::item(ui, &t!("tab-menu-reconnect"), reconnect).clicked() {
        click = Some(TabClick::Reconnect(id));
    }
    if menu::item(ui, &t!("tab-menu-duplicate"), menu::Item::new(Icon::Copy).enabled(!quick)).clicked() {
        click = Some(TabClick::Duplicate(id));
    }
    if quick && open && menu::item(ui, &t!("tab-menu-save"), menu::Item::new(Icon::Star)).clicked() {
        click = Some(TabClick::SaveQuick(id));
    }
    if !(in_window && alone)
        && menu::item(ui, &t!("tab-menu-window"), menu::Item::new(Icon::External)).clicked()
    {
        click = Some(TabClick::Detach(id));
    }
    if in_window && menu::item(ui, &t!("tab-menu-back"), menu::Item::new(Icon::Home)).clicked() {
        click = Some(TabClick::Attach(id));
    }
    menu::separator(ui);
    if menu::item(ui, &t!("tabs-close"), menu::Item::new(Icon::X)).clicked() {
        click = Some(TabClick::Close(id));
    }
    if !in_window
        && menu::item(ui, &t!("tab-menu-close-others"), menu::Item::default().enabled(true)).clicked()
    {
        click = Some(TabClick::CloseOthers(id));
    }
    click
}

fn home_folder() -> PathBuf {
    directories::UserDirs::new()
        .map(|dirs| dirs.home_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn default_import_path() -> String {
    home_folder().join(EXPORT_FILE).display().to_string()
}

/// A name not taken yet, so exporting twice keeps both files.
fn default_export_path() -> String {
    catalog::free_path(&home_folder(), EXPORT_FILE).display().to_string()
}

/// Whether the preferences differ from the file, apart from the ones whose
/// save just failed: those wait for another change or the exit rather than
/// an error every frame.
fn prefs_pending(prefs: &Preferences, saved: &Preferences, failed: Option<&Preferences>) -> bool {
    prefs != saved && failed != Some(prefs)
}

/// Opens a host clicked in the terminal as a quick connection in a new
/// Trinect window, leaving this session as it is.
/// The command line that opens a host clicked in the terminal.
fn quick_connect_args(target: &terminal::links::Target) -> Option<Vec<String>> {
    let terminal::links::Target::Host { user, host, port } = target else { return None };
    let mut args = Vec::new();
    if let Some(user) = user {
        args.extend(["--ssh".to_owned(), user.clone()]);
    }
    args.push(match port {
        Some(port) => format!("{host}::{port}"),
        None => host.clone(),
    });
    Some(args)
}

/// The VNC route of a catalog connection for the session header: through
/// the tunnel or not, the VNC port, the SSH port and the host.
fn vnc_route(connection: &Connection) -> Option<(bool, u16, u16, &str, Option<&str>)> {
    connection.services.vnc.then(|| {
        (connection.tunnels_vnc(), connection.vnc.port, connection.ssh.port, connection.host.as_str(), None)
    })
}

/// The catalog connection "Salvar no catálogo" offers for a quick
/// session, from what it connected to.
fn quick_connection(session: &OpenSession) -> Connection {
    let mut connection = Connection::new();
    connection.name = session.name.clone();
    connection.host = session.host.clone();
    connection.services = session.services;
    if let Some((login, port)) = session.address.rsplit_once(':')
        && let Ok(port) = port.parse()
    {
        if let Some((user, _)) = login.split_once('@') {
            connection.ssh.user = user.to_owned();
            connection.ssh.port = port;
        } else {
            connection.vnc.port = port;
        }
    }
    if let Some((tunnel, vnc_port, _)) = session.vnc_route {
        connection.vnc.port = vnc_port;
        connection.vnc.tunnel = tunnel;
    }
    connection
}

/// The columns of a session as a connection keeps them when pinned.
fn pinned_layout(columns: &Columns) -> prefs::PinnedLayout {
    prefs::PinnedLayout {
        minimized: [columns.sftp, columns.vnc, columns.ssh],
        layout: column_layout(columns),
    }
}

/// The widths and heights the columns have, a divider not moved at its
/// default.
fn column_layout(columns: &Columns) -> prefs::Layout {
    let widths = stored_or(columns.widths, columns.defaults.widths());
    let heights = stored_or(columns.heights, columns.defaults.heights());
    prefs::Layout {
        sftp_width: widths[0],
        ssh_width: widths[2],
        sftp_height: heights[0],
        ssh_height: heights[2],
    }
}

/// Keeps the columns of a closing session for the next one of its
/// connection, once a divider was moved: a terminal-only server and a
/// screen that matters each keep their own widths.
fn remember_layout(
    layouts: &mut BTreeMap<String, prefs::Layout>,
    connection: Option<&str>,
    state: &TabState,
) {
    let (Some(id), TabState::Open(session)) = (connection, state) else { return };
    let columns = &session.columns;
    if columns.widths != [0.0; 3] || columns.heights != [0.0; 3] {
        layouts.insert(id.to_owned(), column_layout(columns));
    }
}

/// Keeps the folder picked in the SFTP tree for the next sessions of the
/// connection or of its group; the group's replaces the connection's own,
/// which would otherwise keep winning over it.
fn pin_sftp_start(catalog: &mut Catalog, connection: Connection, pin: StartPin) {
    match pin {
        StartPin::Connection(start) => {
            catalog.upsert(Connection { sftp_start: Some(start), ..connection });
        }
        StartPin::Group(group, start) => {
            catalog.folder_sftp.insert(group, start);
            catalog.upsert(Connection { sftp_start: None, ..connection });
        }
    }
}

/// What the user asked in a session this frame.
struct SessionClick {
    head: HeadClick,
    /// What the terminal asks of the app.
    action: Option<terminal::Action>,
    /// The VNC tries were stopped.
    stop: bool,
    /// The picture of the remote screen was written, or why not.
    saved: Option<Result<PathBuf, String>>,
}

/// Draws the session and returns what the user asked.
#[allow(clippy::too_many_arguments)]
fn session_ui(
    ui: &mut egui::Ui,
    tab: TabId,
    session: &mut OpenSession,
    meta: &HeadMeta,
    grab: &mut KeyboardGrab,
    release_key: egui::Key,
    terminal: &TerminalSettings,
) -> SessionClick {
    let mut action = None;
    let theme = theme::current(ui.ctx());
    let lost = session.vnc.as_ref().map(|(_, view)| (view.status.is_some(), view.gave_up));
    let state = match lost {
        Some((_, true)) => Some((theme.danger, t!("session-state-disconnected"))),
        Some((true, false)) => Some((theme.warn, t!("session-state-reconnecting"))),
        _ => None,
    };
    // With the screen given up and no SSH, nothing is connected any more.
    let ended = lost.is_some_and(|(_, gave_up)| gave_up) && session.ssh.is_none();
    let head = Head {
        tab,
        state,
        failed: false,
        columns: Some((session.services, Some(&mut session.columns))),
        ended,
        jump: session.jump.as_ref(),
        vnc: session.vnc_route.as_ref().map(|(tunnel, vnc, ssh)| {
            let encrypted = session.vnc.as_ref().filter(|(rfb, _)| rfb.encrypted);
            (*tunnel, *vnc, *ssh, session.host.as_str(), encrypted.map(|(rfb, _)| rfb.security.as_str()))
        }),
        ports: session.ports.as_ref().map(|ports| (ports.active(), ports.forwards.len())),
        summary: session.summary.as_ref(),
        meta,
    };
    let head = session_head(ui, head);
    if head.ports
        && let Some(ports) = &mut session.ports
    {
        ports.open = true;
    }
    let mut stop = false;
    if let Some((vnc, view)) = &mut session.vnc
        && let Some(status) = view.status.clone()
    {
        match lost_banner(ui, tab, vnc, view, &status) {
            Some(LostClick::Stop) => stop = true,
            Some(LostClick::Reconnect) => session.host_back(),
            None => {}
        }
    }

    if let Some(sftp) = &mut session.sftp {
        sftp.poll();
        sftp.follow(session.terminal.as_ref().and_then(TerminalColumn::cwd));
        sftp.set_shell_tag(session.terminal.as_ref().and_then(TerminalColumn::shell_tag));
        if let Some(command) = sftp.take_terminal_command() {
            match &mut session.terminal {
                Some(terminal) => terminal.run_in_new_tab(command),
                None => sftp.no_terminal(),
            }
        }
    }
    // Files the VNC server cannot take go to the SFTP of the session.
    let sftp_dir = session.sftp.as_ref().and_then(SftpColumn::target_dir);
    if let Some((_, view)) = &mut session.vnc {
        view.files.sftp_dir = sftp_dir;
    }
    let services = session.services;
    let columns = &mut session.columns;
    let before = [columns.sftp, columns.vnc, columns.ssh];
    let maximized = columns.maximized.map(|(position, _)| position);
    let mut max_request = None;
    let mut saved = None;
    // The first open column of VNC, SSH and SFTP fills the middle; the
    // others sit beside it in their fixed order.
    let main = [
        (services.vnc && !columns.vnc, 1),
        (services.ssh && !columns.ssh, 2),
        (services.sftp && !columns.sftp, 0),
    ]
    .into_iter()
    .find_map(|(open, position)| open.then_some(position));
    let present = [services.sftp, services.vnc, services.ssh];
    let minimized = [&mut columns.sftp, &mut columns.vnc, &mut columns.ssh];
    // Panels added first sit outermost: left ones from the left edge in,
    // right ones from the right edge in.
    // With every column minimized, SSH keeps to the right.
    let split = main.unwrap_or(2);
    let beside = |position: usize| present[position] && Some(position) != main;
    let left: Vec<usize> = (0..split).filter(|&position| beside(position)).collect();
    let right: Vec<usize> = (split..3).rev().filter(|&position| beside(position)).collect();
    if main != Some(1) {
        // The screen is not drawn, so it cannot release the grab itself.
        grab.set_active(false);
    }
    // F6 walks SFTP, VNC and SSH; a captured screen sends it to the server.
    let open = |position: usize| present[position] && !*minimized[position];
    let mut focus_now = None;
    let keys = shortcuts::current(ui.ctx());
    if !grab.is_active() && ui.input_mut(|input| keys.pressed(input, shortcuts::Action::Cycle)) {
        focus_now = (1..=3).map(|step| (columns.focus + step) % 3).find(|&position| open(position));
        if let Some(position) = focus_now {
            columns.focus = position;
        }
    }
    let layout =
        session_layout::Columns { present, minimized: [*minimized[0], *minimized[1], *minimized[2]] };
    let width = ui.available_width();
    let stacked = layout.stacked(width, columns.stacked);
    columns.stacked = stacked;
    let widths = layout.widths(width, columns.defaults.widths());
    if stacked {
        let aspect = session.vnc.as_ref().and_then(|(_, view)| view.aspect()).unwrap_or(0.75);
        let view = ui.available_rect_before_wrap();
        let mut sizes = stored_or(columns.heights, columns.defaults.heights());
        let heights = layout.heights(view.width(), view.height(), aspect, sizes);
        egui::ScrollArea::vertical().id_salt(("stack", tab)).auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let width = ui.available_width();
            // Each divider sizes the column of its pair that is not the
            // screen and comes between the two in the focus order, as
            // `renderSession` of the mockup.
            let mut divider = |ui: &mut egui::Ui, position: usize, edge: f32, sign: f32| {
                let range = session_layout::ROW_MIN..=session_layout::ROW_MAX;
                let size = sizes[position].clamp(*range.start(), *range.end());
                let id = egui::Id::unique(("divider", tab, position));
                let span = egui::Rangef::new(ui.min_rect().left(), ui.min_rect().left() + width);
                let title = COLUMN_TITLES[position];
                sizes[position] =
                    Divider { id, edge, span, stacked: true, sign, title }.show(ui, size, range);
            };
            let mut shown: Option<(usize, egui::Rect)> = None;
            for position in (0..3).filter(|&position| present[position]) {
                let is_minimized = layout.minimized[position];
                if let Some((above, rect)) = shown
                    && above != 1
                    && !is_minimized
                {
                    divider(ui, above, rect.bottom(), 1.0);
                }
                if position > 0 && present[..position].contains(&true) {
                    let (line, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), egui::Sense::hover());
                    ui.painter().rect_filled(line, 0.0, theme.border.color32());
                }
                let height = if is_minimized { style::COLUMN_MINIMIZED } else { heights[position] };
                let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
                let builder =
                    egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min));
                let mut child = ui.new_child(builder);
                child.set_clip_rect(rect.intersect(ui.clip_rect()));
                if is_minimized {
                    minimized_strip(&mut child, COLUMN_TITLES[position], true, minimized[position]);
                    continue;
                }
                if let Some((1, _)) = shown {
                    divider(ui, position, rect.top(), -1.0);
                }
                shown = Some((position, rect));
                if position == 1 {
                    if let Some((vnc, view)) = &mut session.vnc {
                        let focus = focus_now == Some(1);
                        let max = maximized == Some(1);
                        let name = &session.name;
                        let bar = vnc_column(
                            &mut child,
                            name,
                            vnc,
                            view,
                            grab,
                            release_key,
                            minimized[1],
                            max,
                            focus,
                        );
                        if bar.maximize {
                            max_request = Some(1);
                        }
                        saved = bar.saved.or(saved.take());
                    }
                } else {
                    let column = SideColumn {
                        position,
                        focus: focus_now == Some(position),
                        maximized: maximized == Some(position),
                    };
                    let max = column.show(
                        &mut child,
                        minimized[position],
                        &mut session.terminal,
                        &mut session.sftp,
                        terminal,
                        release_key,
                        &mut action,
                    );
                    if max {
                        max_request = Some(position);
                    }
                }
            }
        });
        columns.heights = sizes;
        settle_maximized(columns, before, max_request);
        return SessionClick { head, action, stop, saved };
    }
    let mut sizes = columns.widths;
    for (side_left, positions) in [(true, left), (false, right)] {
        for position in positions {
            let title = COLUMN_TITLES[position];
            let is_minimized = *minimized[position];
            let id = egui::Id::unique(("column", tab, title, is_minimized));
            let panel = if side_left { egui::Panel::left(id) } else { egui::Panel::right(id) };
            // Each side column may take what the others leave above their
            // minimums.
            let spare = (width - layout.need()).max(0.0);
            let min = session_layout::COLUMN_MIN[position];
            let range = min..=min + spare;
            let default = widths[position];
            let size = if sizes[position] > 0.0 { sizes[position] } else { default };
            let size = size.clamp(*range.start(), *range.end());
            // The column draws its own margins, as `.col` in the mockup.
            let panel = panel.resizable(false).frame(egui::Frame::side_top_panel(ui.style()).inner_margin(0));
            let panel =
                if is_minimized { panel.exact_size(style::COLUMN_MINIMIZED) } else { panel.exact_size(size) };
            let shown = panel.show(ui, |ui| {
                if is_minimized {
                    minimized_strip(ui, title, false, minimized[position]);
                } else {
                    let column = SideColumn {
                        position,
                        focus: focus_now == Some(position),
                        maximized: maximized == Some(position),
                    };
                    let max = column.show(
                        ui,
                        minimized[position],
                        &mut session.terminal,
                        &mut session.sftp,
                        terminal,
                        release_key,
                        &mut action,
                    );
                    if max {
                        max_request = Some(position);
                    }
                }
            });
            if !is_minimized {
                let rect = shown.response.rect;
                let (edge, sign) = if side_left { (rect.right(), 1.0) } else { (rect.left(), -1.0) };
                let id = egui::Id::unique(("divider", tab, position));
                let divider = Divider { id, edge, span: rect.y_range(), stacked: false, sign, title };
                sizes[position] = divider.show(ui, size, range);
            }
        }
    }
    columns.widths = sizes;
    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| match main {
        Some(1) => {
            if let Some((vnc, view)) = &mut session.vnc {
                let (max, focus) = (maximized == Some(1), focus_now == Some(1));
                let name = &session.name;
                let bar = vnc_column(ui, name, vnc, view, grab, release_key, minimized[1], max, focus);
                if bar.maximize {
                    max_request = Some(1);
                }
                saved = bar.saved.or(saved.take());
            }
        }
        Some(position) => {
            let column = SideColumn {
                position,
                focus: focus_now == Some(position),
                maximized: maximized == Some(position),
            };
            let max = column.show(
                ui,
                minimized[position],
                &mut session.terminal,
                &mut session.sftp,
                terminal,
                release_key,
                &mut action,
            );
            if max {
                max_request = Some(position);
            }
        }
        None => {
            ui.centered_and_justified(|ui| ui.weak(t!("app-all-minimized")));
        }
    });
    settle_maximized(&mut session.columns, before, max_request);
    if let (Some((_, view)), Some(sftp)) = (&mut session.vnc, &mut session.sftp) {
        let paths = view.files.take_for_sftp();
        if !paths.is_empty() {
            sftp.upload_here(&paths);
        }
    }
    SessionClick { head, action, stop, saved }
}

/// What the VNC bar asked besides the column itself.
#[derive(Default)]
struct VncClick {
    maximize: bool,
    /// The picture of the screen was written, or why not.
    saved: Option<Result<PathBuf, String>>,
}

/// The VNC column: its bar and the remote screen. The bar follows
/// `vncCol` of the mockup; what does not fit goes to its "…" menu.
#[allow(clippy::too_many_arguments)]
fn vnc_column(
    ui: &mut egui::Ui,
    name: &str,
    vnc: &Session,
    view: &mut VncView,
    grab: &mut KeyboardGrab,
    release_key: egui::Key,
    minimized: &mut bool,
    maximized: bool,
    focus: bool,
) -> VncClick {
    let theme = theme::current(ui.ctx());
    let key = crate::prefs::release_key_label(release_key);
    let mut click = VncClick::default();
    let scale = [t!("session-fit"), "1:1".to_owned()];
    let scale: Vec<&str> = scale.iter().map(String::as_str).collect();
    let chip = if grab.is_active() {
        let text = if grab.available() {
            t!("session-grab-chip", key = key.clone())
        } else {
            t!("session-grab-partial-chip", key = key.clone())
        };
        Some((Icon::Keyboard, text))
    } else if view.view_only {
        Some((Icon::Eye, t!("session-view-only-chip")))
    } else {
        None
    };
    let mut fit = None;
    let (bar, maximize) = column_bar(ui, 1, minimized, maximized, |ui, right| {
        if right {
            let gap = ui.spacing().item_spacing.x;
            let chip_width = chip.as_ref().map_or(0.0, |(_, text)| capture_chip_width(ui, text) + gap);
            let monitors = !view.screens().is_empty();
            let slots = [
                bar::Slot::overflow(bar::segmented_width(ui, &scale), 1),
                bar::Slot::overflow(if monitors { MONITOR_WIDTH } else { 0.0 }, 5),
                bar::Slot::overflow(bar::width(ui, &t!("session-keys")), 3),
                bar::Slot::overflow(bar::SQUARE, 6),
                bar::Slot::overflow(bar::SQUARE, 7),
                bar::Slot::overflow(bar::SQUARE, 8),
                bar::Slot::overflow(bar::SQUARE, 4),
            ];
            let mut shown = bar::fit(&slots, chip_width, ui.available_width(), gap);
            if !monitors {
                shown.hidden[1] = false;
            }
            if shown.more() {
                let more = bar::button(ui, Icon::More, None, false, &t!("session-column-more"));
                egui::Popup::menu(&more).show(|ui| {
                    vnc_more_menu(ui, &shown.hidden, &scale, vnc, view, name, &mut click);
                });
            }
            if !shown.hidden[6]
                && bar::button(ui, Icon::Folder, None, view.files.open, &t!("vnc-files-hint")).clicked()
            {
                view.files.open = !view.files.open;
            }
            if !shown.hidden[5]
                && bar::button(ui, Icon::Camera, None, false, &t!("session-snapshot")).clicked()
            {
                click.saved = Some(save_vnc_screen(vnc, name));
            }
            if !shown.hidden[4] {
                let hint = if view.clipboard_sync {
                    t!("session-clipboard-on")
                } else {
                    t!("session-clipboard-off")
                };
                if bar::button(ui, Icon::Clipboard, None, view.clipboard_sync, &hint).clicked() {
                    view.clipboard_sync = !view.clipboard_sync;
                }
            }
            if !shown.hidden[3] {
                let hint =
                    if view.view_only { t!("session-view-only-on") } else { t!("session-view-only-off") };
                if bar::button(ui, Icon::Eye, None, view.view_only, &hint).clicked() {
                    view.view_only = !view.view_only;
                }
            }
            if !shown.hidden[2] {
                let label = t!("session-keys");
                let keys = ui.add_enabled_ui(!view.view_only, |ui| {
                    bar::button(ui, Icon::Keyboard, Some(&label), false, &t!("session-keys-hint"))
                });
                egui::Popup::menu(&keys.inner).show(|ui| keys_menu(ui, vnc));
            }
            fit = Some(shown);
            return;
        }
        let Some(shown) = &fit else { return };
        if let Some((icon, text)) = &chip {
            let response = capture_chip(ui, &theme, *icon, text);
            if view.view_only && !grab.is_active() {
                response.on_hover_text(t!("session-view-only-chip-hint"));
            }
        }
        if !shown.hidden[0] {
            let chosen = usize::from(view.actual_size);
            if let Some(choice) = bar::segmented(ui, &scale, chosen, &t!("session-scale")) {
                view.actual_size = choice == 1;
            }
        }
        if !shown.hidden[1] {
            monitor_picker(ui, view);
        }
    });
    click.maximize = maximize;
    if focus {
        bar.request_focus();
    }
    let zone = ui.available_rect_before_wrap();
    if view.files.open {
        let panel = egui::Panel::right(egui::Id::unique(("vnc-files", name)))
            .resizable(false)
            .exact_size(vnc_files::PANEL_WIDTH)
            .frame(egui::Frame::side_top_panel(ui.style()).inner_margin(style::SPACE_3));
        panel.show(ui, |ui| view.files.ui(ui, vnc));
    }
    view.show(ui, vnc, grab);
    view.files.take_drops(ui, zone, vnc);
    click
}

/// Room the monitor picker takes in the VNC bar.
const MONITOR_WIDTH: f32 = 160.0;

/// The tools of the VNC bar that did not fit, in the "…" menu.
fn vnc_more_menu(
    ui: &mut egui::Ui,
    hidden: &[bool],
    scale: &[&str],
    vnc: &Session,
    view: &mut VncView,
    name: &str,
    click: &mut VncClick,
) {
    if hidden[0] {
        menu::head(ui, None, &t!("session-scale"));
        for (index, label) in scale.iter().enumerate() {
            if menu::check(ui, label, usize::from(view.actual_size) == index).clicked() {
                view.actual_size = index == 1;
            }
        }
    }
    if hidden[1] {
        menu::head(ui, None, &t!("session-monitor"));
        let screens = view.screens().to_vec();
        if menu::check(ui, &t!("app-all-monitors", count = screens.len()), view.monitor.is_none()).clicked() {
            view.monitor = None;
        }
        for (index, screen) in screens.iter().enumerate() {
            let label =
                t!("app-monitor", number = index + 1, width = screen.rect.width, height = screen.rect.height);
            if menu::check(ui, &label, view.monitor == Some(screen.id)).clicked() {
                view.monitor = Some(screen.id);
            }
        }
    }
    if hidden[2] && !view.view_only {
        ui.menu_button(t!("session-keys-more"), |ui| keys_menu(ui, vnc));
    }
    if hidden[3] && menu::check(ui, &t!("session-view-only"), view.view_only).clicked() {
        view.view_only = !view.view_only;
    }
    if hidden[4] && menu::check(ui, &t!("session-clipboard"), view.clipboard_sync).clicked() {
        view.clipboard_sync = !view.clipboard_sync;
    }
    if hidden[5] && menu::item(ui, &t!("session-snapshot"), menu::Item::new(Icon::Camera)).clicked() {
        click.saved = Some(save_vnc_screen(vnc, name));
    }
    if hidden[6] && menu::check(ui, &t!("vnc-files-menu"), view.files.open).clicked() {
        view.files.open = !view.files.open;
    }
}

/// `keysMenu` of the mockup: the combinations this machine would keep.
fn keys_menu(ui: &mut egui::Ui, vnc: &Session) {
    use vnc_view::SpecialKeys;
    menu::head(ui, None, &t!("session-keys-head"));
    let send = |ui: &mut egui::Ui, label: &str, combo: SpecialKeys| {
        if menu::item(ui, label, menu::Item::default().enabled(true)).clicked() {
            vnc_view::send_combo(vnc, combo);
        }
    };
    send(ui, "Ctrl+Alt+Del", SpecialKeys::CtrlAltDel);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.add_space(style::SPACE_2);
        for number in 1..=7u8 {
            let label = format!("F{number}");
            let hint = format!("Ctrl+Alt+F{number}");
            if bar::button_text(ui, &label, &hint).clicked() {
                vnc_view::send_combo(vnc, SpecialKeys::Console(number));
                ui.close();
            }
        }
    });
    menu::note(ui, &t!("session-keys-console"));
    send(ui, "Alt+Tab", SpecialKeys::AltTab);
    send(ui, "Super", SpecialKeys::Super);
    send(ui, &t!("session-keys-print"), SpecialKeys::Print);
}

/// `~/Imagens/trinect`, or the home folder without a pictures folder.
fn save_vnc_screen(vnc: &Session, name: &str) -> Result<PathBuf, String> {
    let dirs = directories::UserDirs::new().ok_or_else(|| t!("session-snapshot-no-dir"))?;
    let dir = dirs.picture_dir().unwrap_or(dirs.home_dir()).join("trinect");
    vnc_view::save_screen(vnc, &dir, name).map_err(|error| error.to_string())
}

/// The divider of a session column (`.splitter` of the mockup): one point
/// drawn, nine to grab, focusable; the arrows move it 16 points.
struct Divider<'a> {
    id: egui::Id,
    /// Where it sits across its length: x side by side, y stacked.
    edge: f32,
    span: egui::Rangef,
    stacked: bool,
    /// 1 when the column it sizes comes before it, -1 after.
    sign: f32,
    title: &'a str,
}

impl Divider<'_> {
    const GRIP: f32 = 4.5;
    const STEP: f32 = 16.0;

    /// Returns the column size after the drag or the arrows.
    fn show(self, ui: &egui::Ui, size: f32, range: std::ops::RangeInclusive<f32>) -> f32 {
        let theme = theme::current(ui.ctx());
        let across = egui::Rangef::new(self.edge - Self::GRIP, self.edge + Self::GRIP);
        let rect = if self.stacked {
            egui::Rect::from_x_y_ranges(self.span, across)
        } else {
            egui::Rect::from_x_y_ranges(across, self.span)
        };
        let response = ui.interact(rect, self.id, egui::Sense::drag());
        let label = if self.stacked {
            t!("session-divider-height", column = self.title)
        } else {
            t!("session-divider-width", column = self.title)
        };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, true, &label));
        let mut size = size;
        if response.dragged() {
            let delta = response.drag_delta();
            size += self.sign * if self.stacked { delta.y } else { delta.x };
        }
        if response.has_focus() {
            let filter = egui::EventFilter {
                horizontal_arrows: !self.stacked,
                vertical_arrows: self.stacked,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(self.id, filter));
            let (less, more) = if self.stacked {
                (egui::Key::ArrowUp, egui::Key::ArrowDown)
            } else {
                (egui::Key::ArrowLeft, egui::Key::ArrowRight)
            };
            ui.input_mut(|input| {
                if input.consume_key(egui::Modifiers::NONE, less) {
                    size -= self.sign * Self::STEP;
                }
                if input.consume_key(egui::Modifiers::NONE, more) {
                    size += self.sign * Self::STEP;
                }
            });
        }
        if response.hovered() || response.dragged() {
            let cursor =
                if self.stacked { egui::CursorIcon::ResizeRow } else { egui::CursorIcon::ResizeColumn };
            ui.ctx().set_cursor_icon(cursor);
        }
        if response.hovered() || response.dragged() || response.has_focus() {
            let width = if response.has_focus() { style::STROKE_FOCUS } else { style::STROKE_THIN };
            let stroke = egui::Stroke::new(width, theme.accent.color32());
            if self.stacked {
                ui.painter().hline(self.span, self.edge, stroke);
            } else {
                ui.painter().vline(self.edge, self.span, stroke);
            }
        }
        size.clamp(*range.start(), *range.end())
    }
}

/// A lost screen tries again every 5 seconds, 5 times, as `RETRY_MAX` of
/// the mockup.
const RETRY_DELAY: Duration = Duration::from_secs(5);
const RETRY_MAX: u32 = 5;

/// "conexão recusada" for a library message, or the message itself.
fn lost_reason(error: &str) -> String {
    t!("lost-reason", cause = failure::cause(error), error = error)
}

/// What the user asked in the strip of a lost screen.
enum LostClick {
    /// Stop the tries.
    Stop,
    /// Try again now.
    Reconnect,
}

/// The 36 point strip under the session header while the VNC connection
/// is lost (`.banner` of the mockup): what happened, when the next try
/// comes and what was kept, and the ways out.
fn lost_banner(
    ui: &mut egui::Ui,
    tab: TabId,
    vnc: &Session,
    view: &mut VncView,
    reason: &str,
) -> Option<LostClick> {
    let theme = theme::current(ui.ctx());
    let (fill, accent) =
        if view.gave_up { (theme.danger_bg, theme.danger) } else { (theme.warn_bg, theme.warn) };
    let now = Instant::now();
    let text = match view.retry {
        _ if view.gave_up => t!("lost-gave-up", max = RETRY_MAX),
        Some((attempt, at)) => {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            let wait = at.saturating_duration_since(now).as_secs_f32().ceil() as u64;
            if wait > 0 {
                t!("lost-next", seconds = wait, attempt = attempt, max = RETRY_MAX)
            } else {
                t!("lost-trying", attempt = attempt, max = RETRY_MAX)
            }
        }
        None => t!("vnc-retrying"),
    };
    let mut click = None;
    egui::Panel::top(egui::Id::unique(("lost-banner", tab)))
        .exact_size(36.0)
        .frame(egui::Frame::NONE.fill(fill.color32()).inner_margin(egui::Margin::symmetric(12, 4)))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = style::SPACE_2;
                let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                icons::paint(ui.painter(), rect, Icon::Alert, accent.color32());
                let strong = theme.text_strong.color32();
                let mut job = egui::text::LayoutJob::default();
                let bold = egui::TextFormat::simple(style::strong(style::TEXT_BODY), strong);
                let plain = egui::TextFormat::simple(style::proportional(style::TEXT_BODY), strong);
                job.append(&t!("lost-head"), 0.0, bold);
                job.append(&format!(" ({reason}). {text} {}", t!("lost-kept")), 0.0, plain);
                job.wrap = egui::text::TextWrapping::truncate_at_width(
                    (ui.available_width() - LOST_BUTTONS).max(style::SPACE_6),
                );
                ui.label(job);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = style::SPACE_1;
                    if !view.gave_up && ui.add(components::ghost(t!("lost-stop")).small()).clicked() {
                        click = Some(LostClick::Stop);
                    }
                    let again = components::button(t!("lost-reconnect")).icon(Icon::Refresh).small();
                    if ui.add(again).clicked() {
                        vnc.retry();
                        view.gave_up = false;
                        view.retry = None;
                        click = Some(LostClick::Reconnect);
                    }
                });
            });
        });
    click
}

/// Room of "Reconectar agora" and "Parar" at the right of the strip.
const LOST_BUTTONS: f32 = 200.0;

/// Where a session connects, for the steps of the connecting and failure
/// screens.
struct Destination {
    /// `host:port` of the SSH login, or of VNC without one.
    address: String,
    port: u16,
    /// Label, `host:port` of the jump.
    jump: Option<(String, String)>,
}

impl Destination {
    fn of(connection: &Connection, catalog: &Catalog) -> Self {
        let port =
            if connection.services.uses_ssh_login() { connection.ssh.port } else { connection.vnc.port };
        let jump = target::Jump::resolve(&connection.ssh.jump, &catalog.connections)
            .map(|jump| (jump.label.clone(), format!("{}:{}", jump.host, jump.port)));
        Self { address: format!("{}:{port}", connection.host), port, jump }
    }
}

/// What a row of `.steplist` shows before its text.
enum StepMark {
    Spinner,
    Waiting,
    Failed,
}

/// A row of `.steplist`: 36 points, the mark in 20, the text with the
/// address in mono and the state at the right.
fn step_row(ui: &mut egui::Ui, mark: StepMark, text: &str, address: &str, state: &str, last: bool) {
    let theme = theme::current(ui.ctx());
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 36.0), egui::Sense::hover());
    let painter = ui.painter();
    let failed = matches!(mark, StepMark::Failed);
    if failed {
        painter.rect_filled(rect.shrink(style::STROKE_THIN), 0.0, theme.danger_bg.color32());
    }
    if !last {
        painter.hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            egui::Stroke::new(style::STROKE_THIN, theme.border.color32()),
        );
    }
    let waiting = matches!(mark, StepMark::Waiting);
    let color = if waiting {
        theme.text_weak
    } else if failed {
        theme.text_strong
    } else {
        theme.text
    };
    let y = rect.center().y;
    let left = rect.left() + style::SPACE_3;
    let mark_rect = egui::Rect::from_center_size(egui::pos2(left + 10.0, y), egui::Vec2::splat(14.0));
    match mark {
        StepMark::Spinner => {
            egui::Spinner::new().size(14.0).color(theme.accent.color32()).paint_at(ui, mark_rect);
        }
        StepMark::Waiting => {
            painter.circle_filled(mark_rect.center(), style::STATE_DOT / 2.0, theme.border_strong.color32());
        }
        StepMark::Failed => {
            let icon = egui::Rect::from_center_size(mark_rect.center(), egui::Vec2::splat(12.0));
            icons::paint(painter, icon, Icon::X, theme.danger.color32());
        }
    }
    let right = painter.text(
        egui::pos2(rect.right() - style::SPACE_3, y),
        egui::Align2::RIGHT_CENTER,
        state,
        style::proportional(style::TEXT_BODY),
        if failed { theme.text_strong.color32() } else { theme.text_weak.color32() },
    );
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, egui::TextFormat::simple(style::proportional(style::TEXT_BODY), color.color32()));
    let mono_color = if failed { theme.text_strong } else { theme.text_weak };
    let mono = egui::TextFormat::simple(style::monospace(style::TEXT_MONO), mono_color.color32());
    job.append(&format!(" {address}"), 0.0, mono);
    job.wrap = egui::text::TextWrapping::truncate_at_width(right.left() - style::SPACE_2 - (left + 28.0));
    let galley = painter.layout_job(job);
    painter.galley(egui::pos2(left + 28.0, y - galley.size().y / 2.0), galley, color.color32());
}

/// The bordered box of `.steplist` around `rows`.
fn step_list(ui: &mut egui::Ui, rows: impl FnOnce(&mut egui::Ui)) {
    let theme = theme::current(ui.ctx());
    egui::Frame::NONE
        .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
        .corner_radius(style::RADIUS_M)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            rows(ui);
        });
}

/// A 520 point column centered in the panel, as `.box` of the connecting
/// and failure screens.
fn centered_box<R>(ui: &mut egui::Ui, height: f32, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let width = 520.0_f32.min(ui.available_width() - 2.0 * style::SPACE_6).max(240.0);
    let area = ui.available_rect_before_wrap();
    let top = (area.center().y - height / 2.0).max(area.top() + style::SPACE_6);
    let rect =
        egui::Rect::from_min_size(egui::pos2(area.center().x - width / 2.0, top), egui::vec2(width, height));
    let layout = egui::Layout::top_down(egui::Align::Min);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
    child.spacing_mut().item_spacing.y = style::SPACE_3;
    content(&mut child)
}

/// `connectingHtml` of the mockup: the steps to the host with a spinner
/// on the one under way, and "Cancelar". Returns whether it was clicked.
fn connecting_ui(ui: &mut egui::Ui, name: &str, destination: Option<&Destination>) -> bool {
    let mut cancel = false;
    egui::CentralPanel::default().show(ui, |ui| {
        let rows = if destination.is_some_and(|d| d.jump.is_some()) { 2.0 } else { 1.0 };
        centered_box(ui, rows * 36.0 + 2.0 + style::SPACE_3 + style::CONTROL_HEIGHT, |ui| {
            let connecting = t!("connecting-now");
            step_list(ui, |ui| match destination {
                Some(Destination { address, jump: Some((label, jump)), .. }) => {
                    step_row(
                        ui,
                        StepMark::Spinner,
                        &t!("connecting-jump", jump = label.as_str()),
                        jump,
                        &connecting,
                        false,
                    );
                    let text = t!("connecting-target", name = name);
                    step_row(
                        ui,
                        StepMark::Waiting,
                        &text,
                        &t!("connecting-via-jump", address = address.as_str()),
                        &t!("connecting-waiting"),
                        true,
                    );
                }
                Some(Destination { address, .. }) => {
                    step_row(ui, StepMark::Spinner, name, address, &connecting, true)
                }
                None => step_row(ui, StepMark::Spinner, name, "", &connecting, true),
            });
            cancel = ui.add(components::button(t!("app-cancel"))).clicked();
        });
    });
    cancel
}

/// The failure screen in the tab (`failHtml` of the mockup): what failed,
/// the message as it came, what to check and the three ways out.
fn failure_ui(
    ui: &mut egui::Ui,
    name: &str,
    failure: &failure::Failure,
    destination: Option<&Destination>,
    editable: bool,
) -> Option<FailureClick> {
    let theme = theme::current(ui.ctx());
    let mut click = None;
    let timeout = trinect_ssh::CONNECT_TIMEOUT.as_secs();
    let cause = failure::cause(&failure.reason);
    let port = destination.map(|destination| destination.port);
    let guidance = t!(
        "failure-guidance",
        cause = cause,
        seconds = timeout,
        port = port.map(|port| port.to_string()).unwrap_or_default()
    );
    egui::CentralPanel::default().show(ui, |ui| {
        let width = 520.0_f32.min(ui.available_width() - 2.0 * style::SPACE_6).max(240.0);
        let font = style::monospace(style::TEXT_MONO);
        let reason_height = ui
            .painter()
            .layout(
                failure.reason.clone(),
                font.clone(),
                egui::Color32::PLACEHOLDER,
                width - 2.0 * style::SPACE_3,
            )
            .size()
            .y;
        let guidance_height = ui
            .painter()
            .layout(
                guidance.clone(),
                style::proportional(style::TEXT_BODY),
                egui::Color32::PLACEHOLDER,
                width,
            )
            .size()
            .y;
        let height = 22.0
            + 38.0
            + reason_height
            + 18.0
            + guidance_height
            + style::CONTROL_HEIGHT
            + 4.0 * style::SPACE_3;
        centered_box(ui, height, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = style::SPACE_2;
                let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                icons::paint(ui.painter(), rect, Icon::Alert, theme.danger.color32());
                ui.label(
                    egui::RichText::new(failure.title(name))
                        .font(style::strong(style::TEXT_SECTION))
                        .color(theme.text_strong.color32()),
                );
            });
            let state =
                t!("failure-step-state", cause = cause, seconds = timeout, time = failure.at.as_str());
            step_list(ui, |ui| {
                let (text, address) = match destination {
                    Some(destination) => (t!("failure-step-target"), destination.address.clone()),
                    None => (t!("failure-step", name = name), String::new()),
                };
                step_row(ui, StepMark::Failed, &text, &address, &state, true);
            });
            egui::Frame::NONE
                .fill(theme.panel.color32())
                .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
                .corner_radius(style::RADIUS_M)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let reason =
                        egui::RichText::new(&failure.reason).font(font).color(theme.text_strong.color32());
                    ui.add(egui::Label::new(reason).wrap().selectable(true));
                });
            ui.add(egui::Label::new(egui::RichText::new(guidance).color(theme.text.color32())).wrap());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = style::SPACE_2;
                if ui.add(components::primary(t!("failure-retry")).icon(Icon::Refresh)).clicked() {
                    click = Some(FailureClick::Retry);
                }
                if editable && ui.add(components::button(t!("failure-edit")).icon(Icon::Edit)).clicked() {
                    click = Some(FailureClick::Edit);
                }
                if ui.add(components::ghost(t!("failure-copy")).icon(Icon::Copy)).clicked() {
                    click = Some(FailureClick::Copy);
                }
            });
        });
    });
    click
}

/// Shows one remote monitor or all of them, when the server has several.
fn monitor_picker(ui: &mut egui::Ui, view: &mut VncView) {
    let screens = view.screens().to_vec();
    if screens.is_empty() {
        return;
    }
    let label = |index: usize, screen: &trinect_rfb::Screen| {
        t!("app-monitor", number = index + 1, width = screen.rect.width, height = screen.rect.height)
    };
    let selected = match screens.iter().position(|screen| Some(screen.id) == view.monitor) {
        Some(index) => label(index, &screens[index]),
        None => t!("app-all-monitors", count = screens.len()),
    };
    egui::ComboBox::from_id_salt("monitor").selected_text(selected).show_ui(ui, |ui| {
        ui.selectable_value(&mut view.monitor, None, t!("app-all"));
        for (index, screen) in screens.iter().enumerate() {
            ui.selectable_value(&mut view.monitor, Some(screen.id), label(index, screen));
        }
    });
}

const COLUMN_TITLES: [&str; 3] = ["SFTP", "VNC", "SSH"];

/// What the header of a session shows.
struct Head<'a> {
    tab: TabId,
    /// Color of the mark and the word for the state; `None` while
    /// connected, which the tab's dot already shows.
    state: Option<(theme::Hex, String)>,
    /// The connection did not open: an alert instead of the dot.
    failed: bool,
    /// The services, and the columns of an open session for the SFTP, VNC
    /// and SSH trio; without columns the trio is shown disabled.
    columns: Option<(Services, Option<&'a mut Columns>)>,
    /// Nothing is connected: "Close the tab" instead of "Disconnect".
    ended: bool,
    /// The jump: label, host and port, for "via X".
    jump: Option<&'a target::Jump>,
    /// The VNC route: `Some(true)` through the SSH tunnel, `Some(false)`
    /// direct, with the VNC port, the SSH port and the host.
    /// Tunnel, VNC and SSH ports, host, and the security type when it
    /// encrypts the session by itself.
    vnc: Option<(bool, u16, u16, &'a str, Option<&'a str>)>,
    /// Active forwards, when the session has SSH.
    ports: Option<(usize, usize)>,
    summary: Option<&'a MachineSummary>,
    meta: &'a HeadMeta,
}

/// The connection behind a session, for the group, the (i) box and the
/// layout menu of its header.
#[derive(Default)]
struct HeadMeta {
    /// `None` for a quick connection, not in the catalog.
    group: Option<HeadGroup>,
    /// Label and value of each line of the (i) box, `sessionInfo`.
    info: Vec<(String, String)>,
    notes: String,
    /// The connection keeps a layout of its own.
    pinned: bool,
    /// The layout differs from the default one.
    custom: bool,
}

struct HeadGroup {
    /// "Filiais / Filial 117", empty without a group.
    label: String,
    color: egui::Color32,
    read_only: bool,
}

/// What a click on the session header asks for.
#[derive(Default)]
struct HeadClick {
    close: bool,
    ports: bool,
    edit: bool,
    save_quick: bool,
    layout: Option<LayoutAsk>,
    /// A service the session lacks was clicked: 0 to 2, SFTP, VNC, SSH.
    missing: Option<usize>,
}

/// The layout menu of the session header, `sessionOptions` of the mockup.
#[derive(Clone, Copy)]
enum LayoutAsk {
    /// The widths and heights of this session become the default.
    UseAsDefault,
    /// The connection keeps, or stops keeping, this layout.
    Pin,
    /// Back to the default layout.
    Reset,
}

/// The pieces of the header that leave for its "…" menu when the window
/// is narrow, in the order of `data-ov`: ports, jump, VNC route, group,
/// and first the machine summary.
const HEAD_OVERFLOW: [u8; 5] = [2, 3, 4, 5, 6];

/// The 40 point header of a session (`.session-head` of the mockup):
/// state, name, address, the (i) box, group and routes, the columns
/// shown, layout and the way out. As `fitBar`, what does not fit goes to
/// a "…" menu, the group first.
fn session_head(ui: &mut egui::Ui, head: Head<'_>) -> HeadClick {
    let theme = theme::current(ui.ctx());
    let mut click = HeadClick::default();
    let Head { tab, state, failed, mut columns, ended, jump, vnc, ports, summary, meta } = head;
    let caption = egui::FontId::proportional(style::TEXT_CAPTION);
    let measure = |ui: &egui::Ui, text: &str, font: egui::FontId| {
        ui.painter().layout_no_wrap(text.to_owned(), font, egui::Color32::PLACEHOLDER).size().x
    };
    let via = jump.map(|jump| t!("session-via", jump = jump.label.as_str()));
    let route = vnc.map(|(tunnel, vnc_port, ssh_port, host, encrypted)| match (tunnel, jump, encrypted) {
        (true, Some(jump), _) => (
            Icon::Lock,
            t!("session-vnc-tunnel"),
            t!(
                "session-vnc-tunnel-jump-hint",
                vnc = vnc_port,
                host = host,
                ssh = ssh_port,
                jump = jump.label.as_str()
            ),
        ),
        (true, None, _) => (
            Icon::Lock,
            t!("session-vnc-tunnel"),
            t!("session-vnc-tunnel-hint", vnc = vnc_port, host = host, ssh = ssh_port),
        ),
        (false, _, Some(security)) => (
            Icon::Lock,
            t!("session-vnc-encrypted", security = security),
            t!("session-vnc-encrypted-hint", vnc = vnc_port, host = host, security = security),
        ),
        (false, _, None) => (
            Icon::Alert,
            t!("session-vnc-direct"),
            t!("session-vnc-direct-hint", vnc = vnc_port, host = host),
        ),
    });
    let ports_label =
        ports.map(
            |(active, total)| {
                if total == 0 { t!("session-ports") } else { t!("session-ports-active", count = active) }
            },
        );
    let group_label = meta.group.as_ref().map(|group| {
        let label = if group.label.is_empty() { t!("catalog-ungrouped") } else { group.label.clone() };
        if group.read_only { format!("{label} · {}", t!("session-read-only")) } else { label }
    });
    let summary = summary.map(|summary| {
        let text = t!(
            "session-summary",
            host = summary.host.as_str(),
            uptime = summary.uptime_text(),
            used = summary.disk_used.as_str(),
            size = summary.disk_size.as_str()
        );
        (text, format!("{}\n{}", t!("session-summary-hint"), summary.output))
    });
    egui::Panel::top(egui::Id::unique(("session-head", tab)))
        .exact_size(style::SESSION_HEAD_HEIGHT)
        .resizable(false)
        .frame(
            egui::Frame::NONE.fill(theme.background.color32()).inner_margin(egui::Margin::symmetric(12, 0)),
        )
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let gap = style::SPACE_3;
                ui.spacing_mut().item_spacing.x = gap;
                // What stays in the bar, measured as drawn below.
                let state_width = state
                    .as_ref()
                    .map_or(0.0, |state| 8.0 + 6.0 + measure(ui, &state.1, caption.clone()) + gap);
                let quick = if meta.group.is_none() && !ended { quick_chip_width(ui) + gap } else { 0.0 };
                let switch = if columns.is_some() { 150.0 + gap } else { 0.0 };
                let way_out = if ended {
                    bar::width(ui, &t!("session-close-tab")) + 8.0
                } else {
                    measure(ui, &t!("app-disconnect"), egui::FontId::new(style::TEXT_BODY, style::medium()))
                        + 2.0 * style::BUTTON_PADDING
                };
                let fixed =
                    state_width + bar::SQUARE + quick + switch + gap + style::CONTROL_HEIGHT + gap + way_out;
                let meta_width = |icon: bool, text: &str| {
                    measure(ui, text, caption.clone()) + if icon { 18.0 } else { 0.0 }
                };
                let slots = [
                    bar::Slot::overflow(
                        ports_label.as_ref().map_or(0.0, |label| meta_width(true, label) + 16.0),
                        HEAD_OVERFLOW[0],
                    ),
                    bar::Slot::overflow(
                        via.as_ref().map_or(0.0, |via| meta_width(true, via)),
                        HEAD_OVERFLOW[1],
                    ),
                    bar::Slot::overflow(
                        route.as_ref().map_or(0.0, |(_, text, _)| meta_width(true, text)),
                        HEAD_OVERFLOW[2],
                    ),
                    bar::Slot::overflow(
                        group_label.as_ref().map_or(0.0, |label| meta_width(true, label)),
                        HEAD_OVERFLOW[3],
                    ),
                    bar::Slot::overflow(
                        summary.as_ref().map_or(0.0, |(text, _)| meta_width(true, text)),
                        HEAD_OVERFLOW[4],
                    ),
                ];
                let room = ui.available_width();
                let mut fit = bar::fit_more(&slots, fixed, room, gap, style::CONTROL_HEIGHT);
                // Pieces this header does not have never go to the menu.
                let present = [
                    ports_label.is_some(),
                    via.is_some(),
                    route.is_some(),
                    group_label.is_some(),
                    summary.is_some(),
                ];
                for (hidden, present) in fit.hidden.iter_mut().zip(present) {
                    *hidden &= present;
                }
                if let Some(state) = &state {
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (mark, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                        if failed {
                            icons::paint(ui.painter(), mark, Icon::Alert, state.0.color32());
                        } else {
                            ui.painter().circle_filled(
                                mark.center(),
                                style::STATE_DOT / 2.0,
                                state.0.color32(),
                            );
                        }
                        ui.label(
                            egui::RichText::new(&state.1).font(caption.clone()).color(theme.text.color32()),
                        );
                    });
                }
                let info = bar::button(ui, Icon::Info, None, false, &t!("session-info-hint"));
                egui::Popup::menu(&info).show(|ui| {
                    click.edit |= session_info(ui, meta);
                });
                if meta.group.is_none() && !ended {
                    click.save_quick |= quick_chip(ui, &theme);
                }
                if let (Some(group), Some(label)) = (&meta.group, &group_label)
                    && !fit.hidden[3]
                {
                    group_item(ui, group, label);
                }
                if let (Some(via), Some(jump)) = (&via, jump)
                    && !fit.hidden[1]
                {
                    meta_item(ui, Icon::Route, via).on_hover_text(t!(
                        "session-jump-hint",
                        jump = jump.label.as_str(),
                        host = jump.host.as_str(),
                        port = jump.port
                    ));
                }
                if let Some((icon, text, hint)) = &route
                    && !fit.hidden[2]
                {
                    meta_item(ui, *icon, text).on_hover_text(hint);
                }
                if let Some(label) = &ports_label
                    && !fit.hidden[0]
                {
                    click.ports |=
                        meta_button(ui, Icon::Plug, label).on_hover_text(t!("session-ports-hint")).clicked();
                }
                if let Some((text, hint)) = &summary
                    && !fit.hidden[4]
                {
                    meta_item(ui, Icon::Activity, text).on_hover_text(hint);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let way_out = if ended {
                        components::button(t!("session-close-tab")).icon(Icon::X)
                    } else {
                        components::danger(t!("app-disconnect"))
                    };
                    click.close = ui.add(way_out).clicked();
                    if fit.more() {
                        let more = components::icon_button(ui, Icon::More, t!("session-head-more"));
                        egui::Popup::menu(&more).show(|ui| {
                            if fit.hidden[3]
                                && let (Some(group), Some(label)) = (&meta.group, &group_label)
                            {
                                group_item(ui, group, label);
                            }
                            if fit.hidden[1]
                                && let Some(via) = &via
                            {
                                menu::note(ui, via);
                            }
                            if fit.hidden[2]
                                && let Some((_, text, _)) = &route
                            {
                                menu::note(ui, text);
                            }
                            if fit.hidden[4]
                                && let Some((text, _)) = &summary
                            {
                                menu::note(ui, text);
                            }
                            if fit.hidden[0]
                                && let Some(label) = &ports_label
                            {
                                let label = format!("{label}…");
                                click.ports |= menu::item(ui, &label, menu::Item::new(Icon::Plug)).clicked();
                            }
                        });
                    }
                    let layout = bar::raised_icon(ui, Icon::Sliders, &t!("session-layout-hint"));
                    egui::Popup::menu(&layout).show(|ui| {
                        click.layout = layout_menu(ui, meta);
                    });
                    if let Some((services, columns)) = &mut columns {
                        let present = [services.sftp, services.vnc, services.ssh];
                        let open =
                            columns.as_ref().map(|columns| [!columns.sftp, !columns.vnc, !columns.ssh]);
                        let items: Vec<_> = COLUMN_TITLES
                            .iter()
                            .enumerate()
                            .map(|(position, &title)| {
                                let usable = present[position] && (open.is_some() || !failed);
                                let hint = if usable {
                                    t!("session-column-hint", column = title)
                                } else if present[position] {
                                    t!("session-column-failed", column = title)
                                } else {
                                    t!("session-column-missing", column = title)
                                };
                                let on = usable && open.is_none_or(|open| open[position]);
                                (title, usable, on, hint)
                            })
                            .collect();
                        if let (Some(position), Some(columns)) =
                            (components::column_switch(ui, &items), columns)
                        {
                            if present[position] {
                                let shown = [&mut columns.sftp, &mut columns.vnc, &mut columns.ssh];
                                *shown[position] = !*shown[position];
                            } else {
                                click.missing = Some(position);
                            }
                        }
                    }
                });
            });
        });
    click
}

/// Swatch of the group's color and its name, or a dashed one for "Sem
/// grupo", as the `.meta-i` of the group.
fn group_item(ui: &mut egui::Ui, group: &HeadGroup, label: &str) {
    let theme = theme::current(ui.ctx());
    let color = theme.text_weak.color32();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        if group.label.is_empty() {
            components::dashed_swatch(ui.painter(), rect, theme.border_strong.color32());
        } else {
            ui.painter().rect_filled(rect, style::RADIUS_S, group.color);
        }
        if group.read_only {
            let (lock, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
            icons::paint(ui.painter(), lock, Icon::Lock, color);
        }
        ui.label(egui::RichText::new(label).size(style::TEXT_CAPTION).color(color));
    });
}

/// `.chip.quick`: "Conexão rápida, não salva" with "Salvar no catálogo".
/// Returns whether the button was clicked.
fn quick_chip(ui: &mut egui::Ui, theme: &theme::AppTheme) -> bool {
    let mut clicked = false;
    let frame = egui::Frame::NONE.corner_radius(style::RADIUS_M).inner_margin(egui::Margin {
        left: 8,
        right: 2,
        top: 1,
        bottom: 1,
    });
    let shown = frame.show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(
            egui::RichText::new(t!("session-quick")).size(style::TEXT_CAPTION).color(theme.text.color32()),
        );
        clicked = bar::button_text(ui, &t!("session-quick-save"), "").clicked();
    });
    let rect = shown.response.rect;
    let mut points = icons::rounded_rect(rect.shrink(0.5), f32::from(style::RADIUS_M));
    points.push(points[0]);
    let stroke = egui::Stroke::new(style::STROKE_THIN, theme.border_strong.color32());
    ui.painter().extend(egui::Shape::dashed_line(&points, stroke, 3.0, 3.0));
    clicked
}

fn quick_chip_width(ui: &egui::Ui) -> f32 {
    let font = egui::FontId::proportional(style::TEXT_CAPTION);
    let text = ui.painter().layout_no_wrap(t!("session-quick"), font, egui::Color32::PLACEHOLDER).size().x;
    10.0 + text + 6.0 + bar::width(ui, &t!("session-quick-save")) - bar::ICON - 6.0
}

/// `sessionInfo` of the mockup: the data of the connection and its notes.
/// Returns whether "Editar a conexão…" was clicked.
fn session_info(ui: &mut egui::Ui, meta: &HeadMeta) -> bool {
    let theme = theme::current(ui.ctx());
    ui.set_max_width(360.0);
    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = style::SPACE_1;
        egui::Grid::new("session-info")
            .num_columns(2)
            .spacing([style::SPACE_2, style::SPACE_1])
            .min_col_width(104.0)
            .show(ui, |ui| {
                for (label, value) in &meta.info {
                    ui.label(
                        egui::RichText::new(label).size(style::TEXT_CAPTION).color(theme.text_weak.color32()),
                    );
                    ui.label(
                        egui::RichText::new(value)
                            .size(style::TEXT_CAPTION)
                            .color(theme.text_strong.color32()),
                    );
                    ui.end_row();
                }
            });
        ui.label(
            egui::RichText::new(t!("session-info-notes"))
                .size(style::TEXT_CAPTION)
                .color(theme.text_weak.color32()),
        );
        if meta.notes.is_empty() {
            ui.label(
                egui::RichText::new(t!("session-info-no-notes"))
                    .size(style::TEXT_CAPTION)
                    .color(theme.text_weak.color32()),
            );
        } else {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&meta.notes)
                        .size(style::TEXT_CAPTION)
                        .color(theme.text_strong.color32()),
                )
                .wrap(),
            );
        }
    });
    if meta.group.is_none() {
        return false;
    }
    menu::separator(ui);
    menu::item(ui, &t!("session-info-edit"), menu::Item::new(Icon::Edit).shortcut("F2")).clicked()
}

/// `sessionOptions` of the mockup: the layout of the session. The
/// connection's data are in the (i) box only.
fn layout_menu(ui: &mut egui::Ui, meta: &HeadMeta) -> Option<LayoutAsk> {
    let mut ask = None;
    menu::head(ui, None, &t!("session-layout"));
    if menu::item(ui, &t!("session-layout-default"), menu::Item::new(Icon::Grid)).clicked() {
        ask = Some(LayoutAsk::UseAsDefault);
    }
    if meta.group.is_some() && menu::check(ui, &t!("session-layout-pin"), meta.pinned).clicked() {
        ask = Some(LayoutAsk::Pin);
    }
    let reset = menu::Item::new(Icon::Refresh).enabled(meta.pinned || meta.custom);
    if menu::item(ui, &t!("session-layout-reset"), reset).clicked() {
        ask = Some(LayoutAsk::Reset);
    }
    ask
}

/// `.meta-i` of the session header: a 12 point icon and weak text.
fn meta_item(ui: &mut egui::Ui, icon: Icon, text: &str) -> egui::Response {
    let color = theme::current(ui.ctx()).text_weak.color32();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
        icons::paint(ui.painter(), rect, icon, color);
        ui.label(egui::RichText::new(text).size(style::TEXT_CAPTION).color(color));
    })
    .response
    .interact(egui::Sense::hover())
}

/// `.btn.ghost.sm.meta-i`: as `meta_item`, a button that clears on hover.
fn meta_button(ui: &mut egui::Ui, icon: Icon, text: &str) -> egui::Response {
    let theme = theme::current(ui.ctx());
    let font = egui::FontId::new(style::TEXT_CAPTION, style::medium());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, egui::Color32::PLACEHOLDER);
    let size = egui::vec2(2.0 * style::SPACE_2 + 12.0 + 6.0 + galley.size().x, style::CONTROL_HEIGHT_SMALL);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    let hovered = response.hovered();
    let color = if hovered { theme.text_strong } else { theme.text_weak }.color32();
    if hovered {
        ui.painter().rect_filled(rect, style::RADIUS_M, theme.hover.color32());
    }
    let mark = egui::Rect::from_min_size(
        egui::pos2(rect.left() + style::SPACE_2, rect.center().y - 6.0),
        egui::vec2(12.0, 12.0),
    );
    icons::paint(ui.painter(), mark, icon, color);
    ui.painter().galley(
        egui::pos2(mark.right() + 6.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    components::focus_ring(ui, &response, style::FOCUS_OFFSET);
    response
}

/// The bar of a column (`colHead` of the mockup): title, tools, maximize
/// and minimize; a double click on the bar maximizes too. `tools` is
/// called with `true` for the tools at the right, drawn right to left,
/// then with `false` for the ones after the title. Returns the minimize
/// button, for F6, and whether maximize was asked.
fn column_bar(
    ui: &mut egui::Ui,
    position: usize,
    minimized: &mut bool,
    maximized: bool,
    mut tools: impl FnMut(&mut egui::Ui, bool),
) -> (egui::Response, bool) {
    let theme = theme::current(ui.ctx());
    let title = COLUMN_TITLES[position];
    let (rect, bar) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), style::COLUMN_BAR_HEIGHT),
        egui::Sense::click(),
    );
    ui.painter().rect_filled(rect, 0.0, theme.panel.color32());
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        egui::Stroke::new(style::STROKE_THIN, theme.border.color32()),
    );
    let inner = egui::Rect::from_min_max(
        rect.min + egui::vec2(style::SPACE_3, 0.0),
        rect.max - egui::vec2(style::SPACE_1, 1.0),
    );
    let builder =
        egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center));
    let mut maximize = bar.double_clicked();
    let minimize = ui
        .scope_builder(builder, |ui| {
            // Inside the stacked session the bar scrolls: it keeps the
            // scroll area's clip so it never paints over the tabs.
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing.x = style::SPACE_1;
            ui.label(
                egui::RichText::new(title)
                    .font(egui::FontId::new(style::TEXT_CAPTION, style::semibold()))
                    .color(theme.text_strong.color32()),
            );
            ui.add_space(style::SPACE_2);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let hint = t!("app-minimize-column", column = title);
                let minimize = bar::button(ui, Icon::Minus, None, false, &hint);
                if minimize.clicked() {
                    *minimized = true;
                }
                let (icon, hint) = if maximized {
                    (Icon::Minimize, t!("app-restore-column"))
                } else {
                    (Icon::Maximize, t!("app-maximize-column", column = title))
                };
                maximize |= bar::button(ui, icon, None, maximized, &hint).clicked();
                tools(ui, true);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| tools(ui, false));
                minimize
            })
            .inner
        })
        .inner;
    // The body starts under the bar's border: the item spacing would leave
    // a strip of the window's clear color between them.
    ui.add_space(rect.bottom() - ui.cursor().top());
    (minimize, maximize)
}

/// Width of `capture_chip` with `text`.
fn capture_chip_width(ui: &egui::Ui, text: &str) -> f32 {
    let font = egui::FontId::proportional(style::TEXT_CAPTION);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, egui::Color32::PLACEHOLDER);
    2.0 * 8.0 + 14.0 + ui.spacing().item_spacing.x + galley.size().x
}

/// "Full capture · Right Ctrl releases" or "View only" in the VNC bar, so
/// the picture keeps its height.
fn capture_chip(ui: &mut egui::Ui, theme: &theme::AppTheme, icon: Icon, text: &str) -> egui::Response {
    egui::Frame::NONE
        .fill(theme.selection.color32())
        .stroke(egui::Stroke::new(style::STROKE_THIN, theme.accent.color32()))
        .corner_radius(style::RADIUS_M)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(14.0), egui::Sense::hover());
                icons::paint(ui.painter(), rect, icon, theme.accent.color32());
                ui.label(
                    egui::RichText::new(text).size(style::TEXT_CAPTION).color(theme.text_strong.color32()),
                );
            });
        })
        .response
}

/// The 28 point strip of a minimized column: upright beside the others,
/// lying down when the session is stacked. The whole strip shows it again.
fn minimized_strip(ui: &mut egui::Ui, title: &str, stacked: bool, minimized: &mut bool) {
    let theme = theme::current(ui.ctx());
    let rect = ui.max_rect();
    let response = ui
        .interact(rect, ui.scope_id().with(("strip", title)), egui::Sense::click())
        .on_hover_text(t!("app-show-column", column = title));
    let hovered = response.hovered();
    let fill = if hovered { theme.hover } else { theme.panel };
    let color = if hovered { theme.text_strong } else { theme.text_weak };
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, fill.color32());
    let font = egui::FontId::new(style::TEXT_CAPTION, style::medium());
    let galley = painter.layout_no_wrap(title.to_owned(), font, color.color32());
    let icon = style::ICON_SIZE;
    if stacked {
        let left = rect.left() + style::SPACE_3;
        let icon_rect = egui::Rect::from_min_size(
            egui::pos2(left, rect.center().y - icon / 2.0),
            egui::Vec2::splat(icon),
        );
        icons::paint(painter, icon_rect, Icon::Down, color.color32());
        let text = egui::pos2(icon_rect.right() + style::SPACE_2, rect.center().y - galley.size().y / 2.0);
        painter.galley(text, galley, color.color32());
    } else {
        let top = rect.top() + style::SPACE_2;
        let icon_rect =
            egui::Rect::from_min_size(egui::pos2(rect.center().x - icon / 2.0, top), egui::Vec2::splat(icon));
        icons::paint(painter, icon_rect, Icon::Right, color.color32());
        // Read bottom to top, as `writing-mode: vertical-rl` turned 180°.
        let height = galley.size().x;
        let origin =
            egui::pos2(rect.center().x - galley.size().y / 2.0, icon_rect.bottom() + style::SPACE_2 + height);
        let shape = egui::epaint::TextShape::new(origin, galley, color.color32())
            .with_angle(-std::f32::consts::FRAC_PI_2);
        painter.add(shape);
    }
    components::focus_ring(ui, &response, -style::STROKE_FOCUS);
    if response.clicked() {
        *minimized = false;
    }
}

/// The SFTP or SSH column: its bar and what is below it.
struct SideColumn {
    position: usize,
    /// F6 moved here this frame.
    focus: bool,
    maximized: bool,
}

impl SideColumn {
    #[allow(clippy::too_many_arguments)]
    fn show(
        self,
        ui: &mut egui::Ui,
        minimized: &mut bool,
        terminal: &mut Option<TerminalColumn>,
        sftp: &mut Option<SftpColumn>,
        settings: &TerminalSettings,
        release_key: egui::Key,
        action: &mut Option<terminal::Action>,
    ) -> bool {
        let (position, maximized) = (self.position, self.maximized);
        match (position, terminal, sftp) {
            (2, Some(terminal), _) => {
                // The tools go first so the tabs know the room left.
                let (_, maximize) = column_bar(ui, position, minimized, maximized, |ui, right| {
                    if right { terminal.tools_ui(ui) } else { terminal.tabs_ui(ui) }
                });
                if self.focus {
                    terminal.focus();
                }
                *action = terminal.show(ui, settings, release_key).or(action.take());
                maximize
            }
            (0, _, Some(sftp)) => {
                let (bar, maximize) = column_bar(ui, position, minimized, maximized, |ui, right| {
                    if right {
                        sftp.toolbar(ui);
                    }
                });
                if self.focus {
                    bar.request_focus();
                }
                sftp.show(ui);
                maximize
            }
            _ => {
                let (bar, maximize) = column_bar(ui, position, minimized, maximized, |_, _| {});
                if self.focus {
                    bar.request_focus();
                }
                ui.add_space(style::SPACE_3);
                ui.weak(t!("app-no-ssh-login"));
                maximize
            }
        }
    }
}

#[derive(Clone, Copy)]
struct VncOptions {
    jpeg_quality: Option<u8>,
    compress_level: Option<u8>,
    reconnect: bool,
    /// Shortest time between update requests; `None` for a full session.
    update_interval: Option<Duration>,
}

/// A weak 12 px caption over a fingerprint box.
fn fingerprint_block(ui: &mut egui::Ui, caption: &str, fingerprint: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = style::SPACE_1;
        components::note(ui, caption);
        components::fingerprint_box(ui, fingerprint);
    });
}

/// A host and port inside a sentence: mono in the strong text color, as
/// `.mono.strong` in the mockup.
/// "de todas as conexões" or "de Filiais", for the notice of a busy check.
fn scope_text(scope: &port_check::Scope) -> String {
    match scope {
        port_check::Scope::All => t!("app-check-scope-all"),
        port_check::Scope::Group(folder) => {
            t!("app-check-scope-group", group = folder.replace(catalog::FOLDER_SEPARATOR, " / "))
        }
        port_check::Scope::One { name, .. } => t!("app-check-scope-group", group = name.as_str()),
    }
}

fn mono_strong(ui: &mut egui::Ui, text: &str) {
    let color = theme::current(ui.ctx()).text_strong.color32();
    ui.label(egui::RichText::new(text).font(egui::FontId::monospace(style::TEXT_BODY)).color(color));
}

/// Opens the SSH connection when the session has a login, then VNC when it
/// is one of the services. A session without VNC only checks the login.
#[allow(clippy::too_many_arguments)]
async fn open_session(
    tab: TabId,
    target: Target,
    prompt: HostKeyPrompt,
    known_hosts: Option<PathBuf>,
    options: VncOptions,
    release_key: egui::Key,
    tx: &mpsc::Sender<Message>,
    ctx: &egui::Context,
) -> Result<OpenSession, String> {
    let mut ssh = target
        .ssh
        .as_ref()
        .map(|config| SshLink { link: Arc::new(Link::new(config.clone(), prompt.clone())) });
    let mut ssh_failed = None;
    // Outside the VNC timeout: it may wait for the user to accept the
    // host key.
    let connected = match &ssh {
        Some(ssh) => ssh.link.connection().await.map(|_| ()),
        None => Ok(()),
    };
    if let (Err(error), Some(config)) = (connected, &target.ssh) {
        if let trinect_ssh::Error::HostKeyChanged { host, algorithm, offered, recorded } = &error {
            let key = host_key::ChangedKey {
                host: host.clone(),
                port: config.port,
                algorithm: algorithm.clone(),
                offered: offered.clone(),
                recorded: recorded.clone(),
                known_hosts: config.known_hosts.clone(),
            };
            let _ = tx.send(Message::HostKeyChanged(tab, Box::new(key)));
        }
        // A key that does not open is corrected as a refused login is.
        let refused = matches!(
            error,
            trinect_ssh::Error::AuthFailed { .. }
                | trinect_ssh::Error::KeyNeedsPassphrase
                | trinect_ssh::Error::Key(_)
        );
        // A host key that changed or was turned down may be someone in the
        // middle: the screen does not go around it without the tunnel.
        let distrusted = matches!(
            error,
            trinect_ssh::Error::HostKeyChanged { .. } | trinect_ssh::Error::HostKeyRejected(_)
        );
        let failed = SshFailed {
            reason: format!("SSH: {}", failure::ssh_error(&error)),
            refused,
            password_tried: config.password.is_some(),
        };
        if !target.services.vnc || distrusted {
            if refused {
                let _ = tx.send(Message::LoginRefused(tab, failed.password_tried));
            }
            return Err(failed.reason);
        }
        // The screen may still open: the session takes what works and
        // keeps the cause, to set the login up from it.
        ssh_failed = Some(failed);
        ssh = None;
    }
    let address = match target.ssh.as_ref().filter(|_| ssh.is_some()) {
        Some(config) => format!("{}@{}:{}", config.user, config.host, config.port),
        None => format!("{}:{}", target.host, target.vnc_port),
    };
    let mut services = target.services;
    if ssh_failed.is_some() {
        (services.sftp, services.ssh) = (false, false);
    }
    let mut vnc_failed = None;
    let vnc = if target.services.vnc {
        let events_tx = tx.clone();
        let repaint = ctx.clone();
        let shown = shown::Shown::default();
        let view_shown = shown.clone();
        let on_event = move |event| {
            // A new frame changes nothing but the screen, which the view
            // reads from the framebuffer when it is drawn again.
            if matches!(event, Event::FramebufferUpdated) {
                if let Some(viewport) = shown.viewport(&repaint) {
                    repaint.request_repaint_of(viewport);
                }
                return;
            }
            let _ = events_tx.send(Message::Session(tab, event));
            repaint.request_repaint();
        };
        let link = ssh.as_ref().filter(|_| target.tunnel).map(|ssh| Arc::clone(&ssh.link));
        let changed_tx = tx.clone();
        let trust = VncTrust {
            known_hosts,
            prompt,
            on_changed: Box::new(move |key| {
                let _ = changed_tx.send(Message::HostKeyChanged(tab, Box::new(key)));
            }),
        };
        match open_vnc(&target, link, options, on_event, trust).await {
            Ok(session) => {
                let mut view = Box::new(VncView::new(release_key));
                view.shown = view_shown;
                Some((session, view))
            }
            // The login worked: the terminal and SFTP open without the
            // screen, which a server without VNC never had.
            Err(error) if ssh.is_some() && services.uses_ssh_login() => {
                services.vnc = false;
                vnc_failed = Some(error.message);
                None
            }
            // Nothing opened: the tab fails with both causes, and a
            // refused login is asked again.
            Err(error) => {
                let Some(failed) = ssh_failed else { return Err(error.message) };
                if failed.refused {
                    let _ = tx.send(Message::LoginRefused(tab, failed.password_tried));
                }
                return Err(format!("{}. VNC: {error}", failed.reason));
            }
        }
    } else {
        None
    };
    let terminal = ssh.as_ref().filter(|_| services.ssh).map(|ssh| {
        TerminalColumn::new(Arc::clone(&ssh.link), tokio::runtime::Handle::current(), target.name.clone())
    });
    let sftp = ssh
        .as_ref()
        .filter(|_| services.sftp)
        .map(|ssh| SftpColumn::new(Arc::clone(&ssh.link), tokio::runtime::Handle::current(), ctx));
    let ports = match &ssh {
        Some(ssh) => Some(ports::Ports::connect(Arc::clone(&ssh.link), &target.forwards).await),
        None => None,
    };
    Ok(OpenSession {
        ports,
        host: target.host.clone(),
        jump: target.jump.clone(),
        vnc_route: services.vnc.then(|| {
            let tunnel = target.tunnel && ssh.is_some();
            (tunnel, target.vnc_port, target.ssh.as_ref().map_or(22, |config| config.port))
        }),
        vnc_failed,
        ssh_failed,
        summary: None,
        name: target.name,
        address,
        services,
        vnc,
        ssh,
        terminal,
        sftp,
        columns: Columns::default(),
    })
}

/// What decides whether an RSA-AES (RA2) server key is trusted: the key
/// is recorded in Trinect's `known_hosts` under the VNC port, an unknown
/// one is asked with the same question as an unknown SSH key, and a changed
/// one goes to `on_changed`, which opens the dialog about it.
pub(crate) struct VncTrust {
    pub known_hosts: Option<PathBuf>,
    pub prompt: HostKeyPrompt,
    pub on_changed: Box<dyn FnOnce(host_key::ChangedKey) + Send>,
}

impl VncTrust {
    /// The check the handshake runs: only a recorded key passes.
    fn check(&self, host: &str, port: u16) -> Option<trinect_rfb::ServerKeyCheck> {
        let path = self.known_hosts.clone()?;
        let host = host.to_string();
        Some(trinect_rfb::ServerKeyCheck(Arc::new(move |key| {
            matches!(vnc_key_status(&path, &host, port, key), Ok(trinect_ssh::HostKeyStatus::Known))
        })))
    }

    /// Whether an RSA-AES key of the server is recorded. The server then
    /// has shown it speaks RSA-AES, and one that stops offering it may be
    /// someone else answering in its place. A file that cannot be read
    /// fails the opening: taking it as "not recorded" would drop that
    /// protection without a word.
    fn rsa_aes_known(&self, host: &str, port: u16) -> Result<bool, failure::Failed> {
        let Some(path) = &self.known_hosts else { return Ok(false) };
        known_hosts::is_recorded(path, host, port).map_err(|error| {
            failure::Failed::new(failure::Reason::Other, format!("{}: {error}", path.display()))
        })
    }

    /// Asks about a key the check turned down; `Ok` once it is recorded.
    async fn decide(self, host: &str, port: u16, offered: &trinect_rfb::ServerKey) -> Result<(), String> {
        let Some(path) = self.known_hosts else {
            return Err(t!("vnc-server-key-rejected", host = host));
        };
        let file_error =
            |error: trinect_ssh::Error| format!("{}: {}", path.display(), failure::ssh_error(&error));
        let key = known_hosts::rsa_key(&offered.modulus, &offered.exponent).map_err(file_error)?;
        let fingerprint = known_hosts::fingerprint(&key);
        match known_hosts::check(&path, host, port, &key).map_err(file_error)? {
            trinect_ssh::HostKeyStatus::Known => Ok(()),
            trinect_ssh::HostKeyStatus::Unknown => {
                let question = UnknownHostKey {
                    protocol: "VNC",
                    host: host.to_string(),
                    port,
                    algorithm: "RSA".into(),
                    fingerprint,
                };
                if !(self.prompt)(question).await {
                    return Err(t!("vnc-server-key-rejected", host = host));
                }
                known_hosts::learn(&path, host, port, &key).map_err(file_error)
            }
            trinect_ssh::HostKeyStatus::Changed { recorded } => {
                (self.on_changed)(host_key::ChangedKey {
                    host: host.to_string(),
                    port,
                    algorithm: "RSA".into(),
                    offered: fingerprint,
                    recorded,
                    known_hosts: path.clone(),
                });
                Err(t!("vnc-server-key-changed", host = host))
            }
        }
    }
}

fn vnc_key_status(
    path: &Path,
    host: &str,
    port: u16,
    offered: &trinect_rfb::ServerKey,
) -> Result<trinect_ssh::HostKeyStatus, trinect_ssh::Error> {
    let key = known_hosts::rsa_key(&offered.modulus, &offered.exponent)?;
    known_hosts::check(path, host, port, &key)
}

/// How a session tab reconnects. Every attempt gets as long as the first
/// connection: over a slow link or a tunnel the handshake takes more than
/// the library's 2 s default, and the attempts would expire one by one.
fn reconnect_policy() -> ReconnectPolicy {
    ReconnectPolicy {
        first_delay: RETRY_DELAY,
        max_delay: RETRY_DELAY,
        max_failures: RETRY_MAX,
        attempt_timeout: CONNECT_TIMEOUT,
        ..ReconnectPolicy::default()
    }
}

/// The CA file of the connection, read at every opening so a renewed CA is
/// picked up without editing the connection.
fn read_ca(path: Option<&Path>) -> Result<Option<Vec<u8>>, failure::Failed> {
    let Some(path) = path else { return Ok(None) };
    std::fs::read(path).map(Some).map_err(|error| {
        let detail = format!("{}: {error}", path.display());
        failure::Failed::new(failure::Reason::Other, t!("vnc-error-invalid-ca", detail = detail))
    })
}

/// Opens the RFB session, through the SSH tunnel when there is a link. An
/// RSA-AES key not yet trusted is asked about outside the connect timeout,
/// and the session is opened again once it is accepted.
pub(crate) async fn open_vnc(
    target: &Target,
    link: Option<Arc<Link>>,
    options: VncOptions,
    on_event: impl Fn(Event) + Send + Sync + 'static,
    trust: VncTrust,
) -> Result<Session, failure::Failed> {
    let host = target.host.clone();
    let vnc_port = target.vnc_port;
    let config = Config {
        password: target.vnc_password.clone(),
        username: target.vnc_user.clone(),
        shared: true,
        jpeg_quality: options.jpeg_quality,
        compress_level: options.compress_level,
        update_interval: options.update_interval,
        tls: TlsConfig { server_name: Some(host.clone()), ca_pem: read_ca(target.vnc_ca.as_deref())? },
        server_key_check: trust.check(&host, vnc_port),
        require_rsa_aes: trust.rsa_aes_known(&host, vnc_port)?,
        private_link: link.is_some(),
        ..Config::default()
    };
    let described = match link {
        Some(_) => t!("app-via-tunnel", address = format!("{TUNNEL_HOST}:{vnc_port}"), host = host.as_str()),
        None => format!("{host}:{vnc_port}"),
    };
    let dial = {
        let host = host.clone();
        move || {
            let host = host.clone();
            let link = link.clone();
            async move {
                let stream: Box<dyn Transport> = match link {
                    Some(link) => Box::new(
                        link.tunnel(TUNNEL_HOST, vnc_port, TUNNEL_OPEN_TIMEOUT).await.map_err(|error| {
                            // Tells the reconnect loop not to try again.
                            let kind = match error.is_retryable() {
                                true => std::io::ErrorKind::Other,
                                false => std::io::ErrorKind::PermissionDenied,
                            };
                            std::io::Error::new(kind, error)
                        })?,
                    ),
                    None => {
                        let stream = TcpStream::connect((host.as_str(), vnc_port)).await?;
                        stream.set_nodelay(true)?;
                        Box::new(stream)
                    }
                };
                Ok(stream)
            }
        }
    };
    let on_event = Arc::new(on_event);
    let mut trust = Some(trust);
    loop {
        let (config, dial, on_event) = (config.clone(), dial.clone(), Arc::clone(&on_event));
        let on_event = move |event| on_event(event);
        let connecting = async move {
            if options.reconnect {
                trinect_rfb::connect_with_reconnect(dial, config, reconnect_policy(), on_event).await
            } else {
                let stream = dial().await.map_err(trinect_rfb::Error::from)?;
                trinect_rfb::connect(stream, config, on_event).await
            }
        };
        let result = match tokio::time::timeout(CONNECT_TIMEOUT, connecting).await {
            Ok(result) => result,
            Err(_) => {
                return Err(failure::Failed::new(
                    failure::Reason::VncNoReply,
                    t!("app-connect-timeout", address = described),
                ));
            }
        };
        match (result, trust.take()) {
            (Err(trinect_rfb::Error::UntrustedServerKey(key)), Some(trust)) => {
                trust.decide(&host, vnc_port, &key).await.map_err(|reason| {
                    failure::Failed::new(failure::Reason::HostKey, format!("{described}: {reason}"))
                })?;
            }
            (result, _) => {
                return result.map_err(|error| {
                    failure::Failed::new(
                        failure::Reason::of_vnc(&error),
                        format!("{described}: {}", failure::vnc_error(&error)),
                    )
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_wall_takes_the_lowest_free_number() {
        assert_eq!(free_wall_number(&[]), 1);
        assert_eq!(free_wall_number(&[1, 2]), 3);
        // Closing Mural 1 frees its number for the next one.
        assert_eq!(free_wall_number(&[3, 2]), 1);
    }

    #[test]
    fn a_folder_kept_for_the_group_takes_the_place_of_the_connection_own() {
        let start =
            |dir: &str| catalog::SftpStart { dir: dir.into(), sort: Default::default(), ascending: true };
        let connection = Connection { folder: "Filiais".into(), ..Connection::new() };
        let mut catalog = Catalog { connections: vec![connection.clone()], ..Catalog::default() };
        pin_sftp_start(&mut catalog, connection.clone(), StartPin::Connection(start("/opt")));
        assert_eq!(catalog.connections[0].sftp_start, Some(start("/opt")));
        let saved = catalog.connections[0].clone();
        pin_sftp_start(&mut catalog, saved, StartPin::Group("Filiais".into(), start("/var/log")));
        assert_eq!(catalog.connections[0].sftp_start, None);
        assert_eq!(catalog.sftp_start(&catalog.connections[0]).map(|s| s.dir.as_str()), Some("/var/log"));
    }

    #[test]
    fn preferences_that_failed_to_save_go_again_on_the_next_change() {
        let saved = Preferences::default();
        let mut failed = saved.clone();
        failed.terminal_font_size += 1.0;
        assert!(prefs_pending(&failed, &saved, None));
        // The same failed state waits; it is not `saved`, so exit saves it.
        assert!(!prefs_pending(&failed, &saved, Some(&failed)));
        assert_ne!(failed, saved);
        let mut changed = failed.clone();
        changed.terminal_font_size += 1.0;
        assert!(prefs_pending(&changed, &saved, Some(&failed)));
        assert!(!prefs_pending(&saved, &saved, Some(&failed)));
    }

    #[test]
    fn every_waiting_host_key_is_trusted_at_once() {
        let mut questions = VecDeque::new();
        let mut answers = Vec::new();
        for host in ["192.0.2.1", "192.0.2.2", "192.0.2.3"] {
            let (reply, answer) = oneshot::channel();
            let question = UnknownHostKey {
                protocol: "SSH",
                host: host.into(),
                port: 22,
                algorithm: "ssh-ed25519".into(),
                fingerprint: "SHA256:x".into(),
            };
            questions.push_back((question, reply));
            answers.push(answer);
        }
        trust_waiting(&mut questions);
        assert!(questions.is_empty());
        for mut answer in answers {
            assert_eq!(answer.try_recv(), Ok(true));
        }
    }

    #[test]
    fn host_key_questions_of_ended_logins_are_dropped() {
        let question = |host: &str| UnknownHostKey {
            protocol: "SSH",
            host: host.into(),
            port: 22,
            algorithm: "ssh-ed25519".into(),
            fingerprint: "SHA256:x".into(),
        };
        let (ended, ended_answer) = oneshot::channel();
        let (waiting, _waiting_answer) = oneshot::channel();
        let mut questions = VecDeque::from([(question("a"), ended), (question("b"), waiting)]);
        drop(ended_answer);
        drop_abandoned(&mut questions);
        assert_eq!(questions.iter().map(|(q, _)| q.host.as_str()).collect::<Vec<_>>(), ["b"]);
    }

    fn vnc_key(fill: u8) -> trinect_rfb::ServerKey {
        let mut modulus = vec![fill; 256];
        modulus[255] |= 1;
        trinect_rfb::ServerKey { modulus, exponent: vec![1, 0, 1] }
    }

    fn vnc_trust(
        path: &Path,
        answer: bool,
        changed: Arc<std::sync::Mutex<Option<host_key::ChangedKey>>>,
    ) -> VncTrust {
        VncTrust {
            known_hosts: Some(path.to_path_buf()),
            prompt: Arc::new(move |question| {
                assert_eq!((question.protocol, question.port), ("VNC", 5900));
                Box::pin(async move { answer })
            }),
            on_changed: Box::new(move |key| *changed.lock().unwrap() = Some(key)),
        }
    }

    #[test]
    fn a_reconnect_attempt_gets_as_long_as_the_first_connection() {
        assert_eq!(reconnect_policy().attempt_timeout, CONNECT_TIMEOUT);
    }

    #[test]
    fn vnc_ca_file_that_cannot_be_read_names_the_field() {
        assert_eq!(read_ca(None).unwrap(), None);
        let missing = std::env::temp_dir().join(format!("trinect-no-ca-{}.pem", std::process::id()));
        let failed = read_ca(Some(&missing)).unwrap_err();
        assert!(failed.message.contains("Editar > VNC"), "{}", failed.message);
        let path = std::env::temp_dir().join(format!("trinect-ca-{}.pem", std::process::id()));
        std::fs::write(&path, b"pem").unwrap();
        assert_eq!(read_ca(Some(&path)).unwrap().as_deref(), Some(&b"pem"[..]));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn vnc_server_key_is_asked_once_then_checked_and_a_change_blocks() {
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let dir = std::env::temp_dir().join(format!("trinect-vnc-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("known_hosts");
        let changed = Arc::new(std::sync::Mutex::new(None));
        let (first, second) = (vnc_key(0xc3), vnc_key(0xa5));

        let check = vnc_trust(&path, true, Arc::clone(&changed)).check("srv", 5900).unwrap();
        assert!(!(check.0)(&first), "an unknown key does not pass the handshake");
        assert!(!vnc_trust(&path, true, Arc::clone(&changed)).rsa_aes_known("srv", 5900).unwrap());

        let refused =
            runtime.block_on(vnc_trust(&path, false, Arc::clone(&changed)).decide("srv", 5900, &first));
        assert!(refused.is_err());
        assert!(!(check.0)(&first), "a turned down key is not recorded");

        runtime.block_on(vnc_trust(&path, true, Arc::clone(&changed)).decide("srv", 5900, &first)).unwrap();
        assert!((check.0)(&first));
        let trust = vnc_trust(&path, true, Arc::clone(&changed));
        assert!(trust.rsa_aes_known("srv", 5900).unwrap(), "a recorded key makes RSA-AES required");
        assert!(!trust.rsa_aes_known("srv", 5901).unwrap() && !trust.rsa_aes_known("other", 5900).unwrap());
        assert!(!(check.0)(&second));

        let blocked =
            runtime.block_on(vnc_trust(&path, true, Arc::clone(&changed)).decide("srv", 5900, &second));
        assert!(blocked.is_err(), "a changed key is never asked as a new one");
        let key = changed.lock().unwrap().take().expect("the changed key is reported");
        assert_eq!((key.host.as_str(), key.port, key.recorded.len()), ("srv", 5900, 1));
        assert!(!(check.0)(&second));
        // The SSH key of the same host on port 22 is a separate entry.
        assert!(matches!(vnc_key_status(&path, "srv", 22, &first), Ok(trinect_ssh::HostKeyStatus::Unknown)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A known_hosts that did not parse used to read as "no RSA-AES key",
    /// which silently stopped requiring RSA-AES.
    #[test]
    fn an_unreadable_known_hosts_fails_instead_of_dropping_rsa_aes() {
        let dir = std::env::temp_dir().join(format!("trinect-vnc-bad-hosts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("known_hosts");
        std::fs::write(&path, "[srv]:5900 ssh-rsa not-base64\n").unwrap();
        let changed = Arc::new(std::sync::Mutex::new(None));
        let failed = vnc_trust(&path, true, changed).rsa_aes_known("srv", 5900).unwrap_err();
        assert!(failed.message.contains("known_hosts"), "{}", failed.message);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_divider_not_moved_keeps_the_default_layout() {
        assert_eq!(stored_or([0.0, 0.0, 512.0], [280.0, 0.0, 420.0]), [280.0, 0.0, 512.0]);
    }

    /// Runs one frame with a side-by-side divider of a left column that has
    /// the focus and returns the column width after `events`.
    fn divider_frame(ctx: &egui::Context, events: Vec<egui::Event>) -> f32 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
            events,
            ..Default::default()
        };
        let mut size = 0.0;
        let mut output = ctx.run_ui(input, |ui| {
            let divider = Divider {
                id: egui::Id::unique("divider-test"),
                edge: 300.0,
                span: egui::Rangef::new(0.0, 600.0),
                stacked: false,
                sign: 1.0,
                title: "SFTP",
            };
            size = divider.show(ui, 300.0, 260.0..=400.0);
        });
        output.textures_delta.clear();
        size
    }

    #[test]
    fn arrows_move_a_focused_divider_within_its_range() {
        let ctx = egui::Context::default();
        divider_frame(&ctx, vec![]);
        ctx.memory_mut(|memory| memory.request_focus(egui::Id::unique("divider-test")));
        divider_frame(&ctx, vec![]);
        let arrow = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(divider_frame(&ctx, vec![arrow(egui::Key::ArrowRight)]), 316.0);
        assert_eq!(divider_frame(&ctx, vec![arrow(egui::Key::ArrowLeft)]), 284.0);
        assert_eq!(divider_frame(&ctx, vec![]), 300.0);
    }
    use crate::catalog_list::QuickTarget;

    #[test]
    fn failed_quick_connection_closes_the_dialog_and_keeps_the_form() {
        let runtime = Runtime::new().unwrap();
        let task = runtime.spawn(async {});
        let mut app = Trinect::new(runtime, None);
        let target = QuickTarget { user: "ops".into(), host: "127.0.0.1".into(), port: Some(2222) };
        app.quick = Some(ConnectForm::quick(&target));
        let tab = app.sessions.open_with(|_| Tab {
            name: "127.0.0.1".into(),
            host: "127.0.0.1".into(),
            connection: None,
            form: None,
            state: TabState::Connecting(task),
        });
        app.quick_tab = Some(tab);
        app.tx.send(Message::Failed(tab, "connection refused".into())).unwrap();
        app.handle_messages(&egui::Context::default());
        assert!(app.quick.is_none());
        assert!(app.quick_tab.is_none());
        let failed = app.sessions.get_mut(tab).unwrap();
        assert!(matches!(failed.state, TabState::Failed(_)));
        assert_eq!(failed.form.as_ref().unwrap().target().unwrap().name, "127.0.0.1");

        // "Edit" on the failure screen brings the form back for that tab.
        app.edit_quick(tab);
        assert_eq!(app.quick_tab, Some(tab));
        assert!(app.quick.is_some() && app.sessions.get_mut(tab).unwrap().form.is_none());
    }

    #[test]
    fn refused_quick_login_keeps_the_dialog_to_correct_it() {
        let runtime = Runtime::new().unwrap();
        let task = runtime.spawn(async {});
        let mut app = Trinect::new(runtime, None);
        let target = QuickTarget { user: "ops".into(), host: "127.0.0.1".into(), port: Some(2222) };
        let mut form = ConnectForm::quick(&target);
        form.ssh_password = "errada".into();
        app.quick = Some(form);
        let tab = app.sessions.open_with(|_| Tab {
            name: "127.0.0.1".into(),
            host: "127.0.0.1".into(),
            connection: None,
            form: None,
            state: TabState::Connecting(task),
        });
        app.quick_tab = Some(tab);
        app.tx.send(Message::LoginRefused(tab, true)).unwrap();
        app.tx.send(Message::Failed(tab, "SSH 127.0.0.1: authentication refused".into())).unwrap();
        app.handle_messages(&egui::Context::default());
        let form = app.quick.as_ref().unwrap();
        assert!(form.refused.is_some() && form.ssh_password.is_empty());
        assert_eq!(app.quick_tab, Some(tab));
        assert!(matches!(app.sessions.get_mut(tab).unwrap().state, TabState::Failed(_)));

        // Cancelling leaves the form with the tab.
        app.close_quick();
        assert!(app.quick.is_none() && app.sessions.get_mut(tab).unwrap().form.is_some());
    }

    /// An open session of `127.0.0.1` with the terminal and, when `vnc`,
    /// the screen; nothing is connected.
    pub(crate) fn open_session_tab(app: &mut Trinect, vnc: bool, terminal: bool) -> TabId {
        let session = test_session(app, vnc, terminal);
        app.sessions.open_with(|_| Tab {
            name: "127.0.0.1".into(),
            host: "127.0.0.1".into(),
            connection: None,
            form: None,
            state: TabState::Open(Box::new(session)),
        })
    }

    pub(crate) fn test_session(app: &Trinect, vnc: bool, terminal: bool) -> OpenSession {
        let config = trinect_ssh::Config::new("127.0.0.1", "ops").unwrap();
        let link = Arc::new(Link::new(config, Arc::new(|_| Box::pin(async { false }))));
        let terminal = terminal.then(|| {
            TerminalColumn::new(Arc::clone(&link), app.runtime.handle().clone(), "127.0.0.1".into())
        });
        OpenSession {
            name: "127.0.0.1".into(),
            address: "ops@127.0.0.1:22".into(),
            services: Services { sftp: false, vnc, ssh: terminal.is_some() },
            vnc: None,
            ssh: Some(SshLink { link }),
            terminal,
            sftp: None,
            columns: Columns::default(),
            ports: None,
            host: "127.0.0.1".into(),
            jump: None,
            vnc_route: vnc.then_some((true, 5900, 22)),
            vnc_failed: None,
            ssh_failed: None,
            summary: None,
        }
    }

    #[test]
    fn a_session_in_its_own_window_leaves_the_tab_bar_and_comes_back() {
        let mut app = Trinect::new(Runtime::new().unwrap(), None);
        let ctx = egui::Context::default();
        let tab = open_session_tab(&mut app, false, true);
        let other = open_session_tab(&mut app, false, true);
        app.sessions.activate(tab);
        app.tab_click(&ctx, TabClick::Detach(tab));
        app.tab_click(&ctx, TabClick::Detach(tab));
        assert_eq!(app.away(), [tab], "one window per session");
        assert_eq!(app.sessions.active(), None, "the main window shows the catalog");

        // Ctrl+number on it brings its window up before the main window
        // draws, instead of drawing it twice.
        app.sessions.activate(tab);
        app.raise_away_tab(&ctx);
        assert_eq!(app.sessions.active(), None);
        let mut click = None;
        let mut frame =
            ctx.run_ui(egui::RawInput::default(), |ui| app.session_windows_ui(ui.ctx(), &mut click));
        frame.textures_delta.clear();
        assert!(app.grab.is_none(), "the main window's grab is put back");

        app.tab_click(&ctx, TabClick::Attach(tab));
        assert!(app.away().is_empty());
        assert_eq!(app.sessions.active(), Some(tab));

        // A session closed in its window takes the window with it.
        app.tab_click(&ctx, TabClick::Detach(other));
        app.close_tab(other);
        let mut frame =
            ctx.run_ui(egui::RawInput::default(), |ui| app.session_windows_ui(ui.ctx(), &mut click));
        frame.textures_delta.clear();
        assert!(app.away().is_empty());
    }

    #[test]
    fn dragged_tabs_join_windows_and_come_back_where_let_go() {
        let mut app = Trinect::new(Runtime::new().unwrap(), None);
        let ctx = egui::Context::default();
        let (a, b, c) = (
            open_session_tab(&mut app, false, true),
            open_session_tab(&mut app, false, true),
            open_session_tab(&mut app, false, true),
        );
        let drop = |app: &mut Trinect, tab, from, target| {
            let drag = tab_drag::Drag { tab, from, target, pointer: egui::Pos2::ZERO };
            app.tab_click(&ctx, TabClick::Drop(drag));
        };
        let main = tab_drag::Bar::Main;
        // Reordering in the main bar.
        drop(&mut app, c, main, tab_drag::Target::Bar { bar: main, before: Some(a) });
        assert_eq!(app.sessions.iter().map(|(id, _)| id).collect::<Vec<_>>(), [c, a, b]);

        // Out of the bar: a window where it was let go.
        drop(&mut app, a, main, tab_drag::Target::Out(Some(egui::pos2(900.0, 300.0))));
        assert_eq!(app.windows.len(), 1);
        let first = app.windows[0].key;
        assert_eq!((app.windows[0].place.x, app.windows[0].place.y), (Some(840.0), Some(282.0)));
        // Into that window's bar: one window with two tabs.
        drop(&mut app, b, main, tab_drag::Target::Bar { bar: tab_drag::Bar::Window(first), before: Some(a) });
        assert_eq!(app.windows.len(), 1);
        assert_eq!(app.windows[0].tabs, [b, a]);
        assert_eq!(app.windows[0].active, b);
        assert_eq!(app.away(), [b, a]);

        // A tab out of a window with others opens a second window; its only
        // tab dragged out stays put.
        drop(&mut app, a, tab_drag::Bar::Window(first), tab_drag::Target::Out(None));
        assert_eq!(app.windows.len(), 2);
        let second = app.windows[1].key;
        app.tab_click(&ctx, TabClick::Detach(a));
        assert_eq!(app.windows.len(), 2);
        // Joining the two windows closes the emptied one.
        drop(
            &mut app,
            a,
            tab_drag::Bar::Window(second),
            tab_drag::Target::Bar { bar: tab_drag::Bar::Window(first), before: None },
        );
        assert_eq!(app.windows.len(), 1);
        assert_eq!(app.windows[0].tabs, [b, a]);

        // Back to the main bar where it is let go, shown there.
        drop(&mut app, a, tab_drag::Bar::Window(first), tab_drag::Target::Bar { bar: main, before: Some(c) });
        assert_eq!(app.sessions.iter().map(|(id, _)| id).collect::<Vec<_>>(), [a, c, b]);
        assert_eq!(app.sessions.active(), Some(a));
        assert_eq!(app.away(), [b]);

        // Closing the window: its sessions come back, or close.
        app.tab_click(&ctx, TabClick::AttachWindow(first));
        assert!(app.windows.is_empty());
        assert_eq!(app.sessions.len(), 3, "nothing disconnected");
        app.tab_click(&ctx, TabClick::Detach(b));
        let key = app.windows[0].key;
        app.windows[0].now =
            Some(prefs::WindowPlace { x: Some(10.0), y: Some(20.0), width: 800.0, height: 600.0 });
        app.tab_click(&ctx, TabClick::CloseWindow(key));
        assert!(app.windows.is_empty());
        assert_eq!(app.sessions.len(), 2);
        assert!(app.sessions.get(b).is_none());
    }

    #[test]
    fn the_main_window_opens_maximized() {
        assert_eq!(native_options().viewport.maximized, Some(true));
    }

    #[test]
    fn a_window_opens_where_its_connection_left_it_if_a_monitor_shows_it() {
        let kept = prefs::WindowPlace { x: Some(2000.0), y: Some(100.0), width: 900.0, height: 650.0 };
        let on = |_| Some(true);
        let gone = |_| Some(false);
        let unknown = |_| None;
        assert_eq!(window_place(Some(kept), None, 1.0, on), kept);
        // The monitor it was on is gone: the size stays, the place is the
        // system's.
        let moved = window_place(Some(kept), None, 1.0, gone);
        assert_eq!((moved.x, moved.y, moved.width, moved.height), (None, None, 900.0, 650.0));
        assert_eq!(window_place(Some(kept), None, 1.0, unknown), kept);
        // A tab let go somewhere opens there, in the kept size.
        let dropped = window_place(Some(kept), Some(egui::pos2(500.0, 400.0)), 1.0, gone);
        assert_eq!((dropped.x, dropped.y, dropped.width), (Some(440.0), Some(382.0), 900.0));
        let fresh = window_place(None, None, 1.0, on);
        assert_eq!([fresh.width, fresh.height], SESSION_WINDOW_SIZE);
        assert_eq!(fresh.x, None);
        // The monitor check runs in physical pixels.
        let scaled = |area: screens::Area| Some(area.x == 4000 && area.width == 1800);
        assert_eq!(window_place(Some(kept), None, 2.0, scaled), kept);
    }

    #[test]
    fn the_machine_summary_reaches_its_session() {
        let mut app = Trinect::new(Runtime::new().unwrap(), None);
        let tab = open_session_tab(&mut app, false, true);
        let output = "web117\n 10:00:00 up 5 min,  1 user\nFilesystem Size Used Avail Use% Mounted\n/dev/sda1 20G 8G 11G 43% /\n";
        let summary = MachineSummary::parse(output).unwrap();
        app.tx.send(Message::Summary(tab, summary.clone())).unwrap();
        app.handle_messages(&egui::Context::default());
        let Some(Tab { state: TabState::Open(session), .. }) = app.sessions.get_mut(tab) else {
            unreachable!()
        };
        assert_eq!(session.summary, Some(summary));
    }

    #[test]
    fn a_connection_opens_with_the_columns_its_last_session_closed_with() {
        let runtime = Runtime::new().unwrap();
        let task = runtime.spawn(async {});
        let mut app = Trinect::new(runtime, None);
        let tab = open_session_tab(&mut app, false, true);
        let untouched = open_session_tab(&mut app, false, true);
        for id in [tab, untouched] {
            app.sessions.get_mut(id).unwrap().connection = Some(format!("db{}", id == tab));
        }
        let Some(Tab { state: TabState::Open(session), .. }) = app.sessions.get_mut(tab) else {
            unreachable!()
        };
        session.columns.widths[2] = 900.0;
        app.close_tab(tab);
        app.close_tab(untouched);
        let kept = app.prefs.column_layouts.get("dbtrue").copied().unwrap();
        assert_eq!(kept, prefs::Layout { ssh_width: 900.0, ..app.prefs.layout });
        assert!(!app.prefs.column_layouts.contains_key("dbfalse"), "no divider moved");

        let again = app.sessions.open_with(|_| Tab {
            name: "db".into(),
            host: "127.0.0.1".into(),
            connection: Some("dbtrue".into()),
            form: None,
            state: TabState::Connecting(task),
        });
        let session = test_session(&app, false, true);
        app.tx.send(Message::Connected(again, Box::new(session))).unwrap();
        app.handle_messages(&egui::Context::default());
        let Some(Tab { state: TabState::Open(session), .. }) = app.sessions.get_mut(again) else {
            panic!("the session opened")
        };
        assert_eq!(session.columns.defaults, kept);
    }

    #[test]
    fn a_session_that_drops_before_its_tab_closes_keeps_its_columns() {
        let mut app = Trinect::new(Runtime::new().unwrap(), None);
        let tab = open_session_tab(&mut app, false, true);
        app.sessions.get_mut(tab).unwrap().connection = Some("db117".into());
        let Some(Tab { state: TabState::Open(session), .. }) = app.sessions.get_mut(tab) else {
            unreachable!()
        };
        session.columns.widths[2] = 700.0;
        app.fail(tab, failure::Stage::Lost, "closed".into());
        app.close_tab(tab);
        let kept = app.prefs.column_layouts.get("db117").map(|layout| layout.ssh_width);
        assert_eq!(kept, Some(700.0));
    }

    #[test]
    fn the_release_key_hint_needs_a_screen_that_takes_the_keyboard() {
        let mut view = VncView::new(egui::Key::F12);
        assert!(takes_keyboard(Some(&view), false));
        assert!(!takes_keyboard(Some(&view), true), "minimized screen");
        assert!(!takes_keyboard(None, false), "no screen");
        view.view_only = true;
        assert!(!takes_keyboard(Some(&view), false), "view-only captures nothing");
    }

    #[test]
    fn a_screen_that_drops_for_good_keeps_the_terminal() {
        let mut app = Trinect::new(Runtime::new().unwrap(), None);
        let ctx = egui::Context::default();
        let tab = open_session_tab(&mut app, true, true);
        let refused = trinect_rfb::Error::AuthFailed("senha trocada".into());
        app.session_event(&ctx, tab, Event::Disconnected(Some(refused)));
        let Some(Tab { state: TabState::Open(session), .. }) = app.sessions.get_mut(tab) else {
            panic!("the tab failed with its terminal")
        };
        assert!(session.terminal.is_some());
        assert!(!session.services.vnc && session.vnc_route.is_none());
        assert!(session.vnc_failed.as_deref().is_some_and(|reason| reason.contains("senha trocada")));

        // Without a terminal or SFTP, nothing is left to keep.
        let alone = open_session_tab(&mut app, true, false);
        app.session_event(&ctx, alone, Event::Disconnected(None));
        assert!(matches!(app.sessions.get_mut(alone).unwrap().state, TabState::Failed(_)));
    }

    #[test]
    fn the_host_coming_back_reopens_the_shells_and_reads_the_files_again() {
        let mut app = Trinect::new(Runtime::new().unwrap(), None);
        let ctx = egui::Context::default();
        let tab = open_session_tab(&mut app, true, true);
        // A port nobody listens on: SFTP fails as on a host that rebooted.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let config = trinect_ssh::Config { port, ..trinect_ssh::Config::new("127.0.0.1", "ops").unwrap() };
        let link = Arc::new(Link::new(config, Arc::new(|_| Box::pin(async { false }))));
        let sftp = SftpColumn::new(link, app.runtime.handle().clone(), &ctx);
        let Some(Tab { state: TabState::Open(session), .. }) = app.sessions.get_mut(tab) else {
            unreachable!()
        };
        let sftp = session.sftp.insert(sftp);
        let deadline = Instant::now() + Duration::from_secs(10);
        while sftp.error().is_none() {
            assert!(Instant::now() < deadline, "SFTP did not fail");
            std::thread::sleep(Duration::from_millis(10));
            sftp.poll();
        }

        // The screen coming back by itself, as with automatic reconnection.
        session.host_back();
        let terminal = session.terminal.as_ref().unwrap();
        assert!(terminal.reopening(), "the tabs that lost their shell open again");
        assert!(session.sftp.as_ref().unwrap().error().is_none(), "SFTP starts again");
    }

    #[test]
    fn the_forwards_of_a_background_session_start_again() {
        use ports::ssh_server::*;
        let mut app = Trinect::new(Runtime::new().unwrap(), None);
        let runtime = app.runtime.handle().clone();
        let (port, echo) =
            runtime.block_on(async { (start_server("host_a", ALL_METHODS).await, start_echo().await) });
        let dir = TempDir::new("ports-background");
        let config = trinect_ssh::Config { password: Some(PASSWORD.into()), ..config(port, &dir) };
        let link = Arc::new(Link::new(config, accept_all()));
        let listen = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let forward = catalog::Forward {
            remote: false,
            listen,
            host: "127.0.0.1".into(),
            port: echo,
            auto: true,
            note: String::new(),
        };
        let ports = runtime.block_on(ports::Ports::connect(Arc::clone(&link), &[forward]));
        let tunnel = open_session_tab(&mut app, false, false);
        let Some(Tab { state: TabState::Open(session), .. }) = app.sessions.get_mut(tunnel) else {
            unreachable!()
        };
        session.ports = Some(ports);
        // Work goes on in another tab.
        open_session_tab(&mut app, false, true);

        runtime.block_on(async {
            let first = link.connection().await.unwrap();
            first.close().await;
            while !first.is_closed() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        let ctx = egui::Context::default();
        let active = |app: &Trinect| match &app.sessions.get(tunnel).unwrap().state {
            TabState::Open(session) => session.ports.as_ref().unwrap().active(),
            _ => unreachable!(),
        };
        app.poll_ports(&ctx);
        assert_eq!(active(&app), 0);
        let deadline = Instant::now() + Duration::from_secs(10);
        while active(&app) == 0 {
            assert!(Instant::now() < deadline, "the forward of the background tab did not start again");
            std::thread::sleep(Duration::from_millis(10));
            app.poll_ports(&ctx);
        }
    }

    /// A configuration folder with a team `n2` whose team file,
    /// `base.toml` and `local.toml` hold connection `a`.
    fn team_config(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("trinect-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let shared = dir.join("shared.toml");
        let mut source = team::Source::new("n2".into(), "N2".into(), shared.to_string_lossy().into_owned());
        source.synced = Some(1);
        Catalog { teams: vec![source], ..Catalog::default() }.save(&dir.join(CATALOG_FILE)).unwrap();
        let mut a = Connection::new();
        a.id = "a".into();
        a.name = "Sensor".into();
        a.host = "192.0.2.30".into();
        a.folder = "Rede".into();
        let part = Catalog { connections: vec![a], ..Catalog::default() };
        let team_dir = team::dir(&dir, "n2");
        for file in [shared.clone(), team_dir.join("base.toml"), team::local_path(&team_dir)] {
            part.save(&file).unwrap();
        }
        (dir, team_dir)
    }

    #[test]
    fn an_imported_file_with_sealed_passwords_asks_the_team_password() {
        let dir = std::env::temp_dir().join(format!("trinect-import-sealed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = Trinect::new(Runtime::new().unwrap(), Some(dir.clone()));
        let mut machine = Connection::new();
        machine.host = "192.0.2.40".into();
        machine.folder = "Loja".into();
        let credential =
            catalog::GroupCredential { id: "g1".into(), user: "root".into(), ..Default::default() };
        let file = Catalog {
            connections: vec![machine],
            folder_credentials: BTreeMap::from([("Loja".to_string(), credential)]),
            ..Catalog::default()
        };
        let mut table: toml::Table = toml::from_str(&file.to_toml()).unwrap();
        let secrets =
            BTreeMap::from([("Loja".to_string(), vec![(vault::Secret::SshPassword, "x".to_string())])]);
        let (seal, key) = team_seal::TeamKey::create("da equipe 1").unwrap();
        team_seal::seal_passwords(&mut table, &key, &secrets).unwrap();
        let text = team_seal::sign(&toml::to_string(&table).unwrap(), &seal, &key).unwrap();
        assert!(!text.contains("\"x\""), "the password goes sealed");
        let path = dir.join("equipe.toml");
        std::fs::write(&path, text).unwrap();
        let path = path.to_string_lossy().into_owned();
        app.import_catalog_file(&egui::Context::default(), &path).unwrap();
        assert_eq!(app.catalog.connections.len(), 1);
        assert_eq!(app.catalog.folder_credentials["Loja"].user, "root");
        let ask = app.team_password.front().unwrap();
        assert_eq!(ask.import.as_deref(), Some(path.as_str()));
        let opened = ask.locked.open("da equipe 1").unwrap().unwrap();
        assert_eq!(opened.set[0].0, "group-g1", "an imported copy keeps its own id");
        // Imported again, the credential is already here: its passwords
        // stay the ones kept here and nothing asks.
        app.import_catalog_file(&egui::Context::default(), &path).unwrap();
        assert_eq!(app.team_password.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_team_connection_with_the_id_of_a_personal_one_stays_personal() {
        let (dir, team_dir) = team_config("team-personal-id");
        let mut app = Trinect::new(Runtime::new().unwrap(), Some(dir.clone()));
        let mut mine = Connection::new();
        mine.id = "p".into();
        mine.folder = "Casa".into();
        app.catalog.upsert(mine.clone());
        let mut shared = Catalog::load(&dir.join("shared.toml")).unwrap();
        shared.upsert(mine);
        shared.save(&dir.join("shared.toml")).unwrap();
        for _ in 0..2 {
            let before = team::part(&app.catalog, "n2");
            let synced = team::sync(&app.catalog.teams[0], &team_dir, &before).unwrap();
            app.team_synced(&egui::Context::default(), "n2".into(), false, before, Ok(synced));
            let copies: Vec<&str> =
                app.catalog.connections.iter().filter(|c| c.id == "p").map(|c| c.folder.as_str()).collect();
            assert_eq!(copies, ["Casa"]);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_team_connection_changes_here_in_its_group_and_goes_back_to_the_team() {
        let (dir, team_dir) = team_config("team-adjust");
        let ctx = egui::Context::default();
        let mut app = Trinect::new(Runtime::new().unwrap(), Some(dir.clone()));
        let base = team::load_base(&team_dir).unwrap();
        let mut changed = app.catalog.get("a").unwrap().clone();
        assert_eq!(changed.folder, "@n2/Rede");
        changed.ssh.port = 2201;
        app.save_connection(&ctx, changed.clone(), Vec::new());
        assert_eq!(app.catalog.get("a").unwrap().ssh.port, 2201);
        assert!(team::adjusted(&base, &team::part(&app.catalog, "n2"), "a"));
        assert_eq!(
            team::load_local(&team_dir).unwrap().get("a").unwrap().ssh.port,
            2201,
            "kept in local.toml"
        );
        let moved = Connection { folder: "Casa".into(), ..changed };
        app.save_connection(&ctx, moved, Vec::new());
        assert_eq!(app.catalog.get("a").unwrap().folder, "@n2/Rede", "the group is the team's");
        app.revert_to_team(&ctx, "a");
        assert_eq!(app.catalog.get("a").unwrap().ssh.port, base.get("a").unwrap().ssh.port);
        assert!(!team::adjusted(&base, &team::part(&app.catalog, "n2"), "a"));
        app.undo_catalog(&ctx);
        assert_eq!(app.catalog.get("a").unwrap().ssh.port, 2201, "Ctrl+Z brings the change back");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn joining_a_team_offers_to_take_out_the_personal_copies() {
        let (dir, team_dir) = team_config("team-join-copies");
        let ctx = egui::Context::default();
        let mut app = Trinect::new(Runtime::new().unwrap(), Some(dir.clone()));
        app.catalog.teams[0].synced = None;
        let mut mine = Connection::new();
        mine.id = "p".into();
        mine.host = "192.0.2.30".into();
        mine.folder = "Lojas/Loja 1".into();
        mine.favorite = true;
        app.catalog.upsert(mine);
        app.catalog.folders.push("Vazia".into());
        app.catalog.normalize();
        let before = team::part(&app.catalog, "n2");
        let synced = team::sync(&app.catalog.teams[0], &team_dir, &before).unwrap();
        app.team_synced(&ctx, "n2".into(), false, before, Ok(synced));
        let pairs = app.team_migrate.front().expect("offered at the first sync").pairs.clone();
        assert_eq!(pairs, [("p".to_string(), "a".to_string())]);
        app.migrate_to_team(&ctx, &pairs, "N2");
        assert!(app.catalog.get("p").is_none());
        assert!(app.catalog.get("a").unwrap().favorite, "the favorite goes to the team one");
        assert!(!app.catalog.folders.iter().any(|f| f.starts_with("Lojas")), "{:?}", app.catalog.folders);
        assert!(app.catalog.folders.contains(&"Vazia".to_string()), "a group it did not empty stays");
        app.undo_catalog(&ctx);
        assert_eq!(app.catalog.get("p").unwrap().folder, "Lojas/Loja 1");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_sync_whose_local_copy_was_not_written_keeps_the_base() {
        let (dir, team_dir) = team_config("team-local-unwritten");
        let mut app = Trinect::new(Runtime::new().unwrap(), Some(dir.clone()));
        let mut shared = Catalog::load(&dir.join("shared.toml")).unwrap();
        let mut b = shared.get("a").unwrap().clone();
        b.id = "b".into();
        shared.upsert(b);
        shared.save(&dir.join("shared.toml")).unwrap();
        let before = team::part(&app.catalog, "n2");
        let synced = team::sync(&app.catalog.teams[0], &team_dir, &before).unwrap();
        // A directory in the place of `local.toml` fails the write on
        // every platform, as a full disk would.
        let local = team::local_path(&team_dir);
        std::fs::remove_file(&local).unwrap();
        std::fs::create_dir(&local).unwrap();
        app.team_synced(&egui::Context::default(), "n2".into(), false, before, Ok(synced));
        let base = Catalog::load(&team_dir.join("base.toml")).unwrap();
        assert!(base.get("b").is_none(), "the base does not get ahead of `local.toml`");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_connection_opened_during_a_sync_takes_the_team_change() {
        let (dir, team_dir) = team_config("team-opened-during-sync");
        let mut app = Trinect::new(Runtime::new().unwrap(), Some(dir.clone()));
        let mut shared = Catalog::load(&dir.join("shared.toml")).unwrap();
        shared.connections[0].ssh.port = 2222;
        shared.save(&dir.join("shared.toml")).unwrap();
        let before = team::part(&app.catalog, "n2");
        let synced = team::sync(&app.catalog.teams[0], &team_dir, &before).unwrap();
        // Opened while the sync read the team file.
        app.catalog.connections.iter_mut().find(|c| c.id == "a").unwrap().last_used = Some(9);
        app.team_synced(&egui::Context::default(), "n2".into(), false, before, Ok(synced));
        let a = app.catalog.get("a").unwrap();
        assert_eq!((a.ssh.port, a.last_used), (2222, Some(9)));
        // The next change of the team comes too: the port was not changed here.
        let mut shared = Catalog::load(&dir.join("shared.toml")).unwrap();
        shared.connections[0].ssh.port = 2300;
        shared.save(&dir.join("shared.toml")).unwrap();
        let before = team::part(&app.catalog, "n2");
        let synced = team::sync(&app.catalog.teams[0], &team_dir, &before).unwrap();
        app.team_synced(&egui::Context::default(), "n2".into(), false, before, Ok(synced));
        assert_eq!(app.catalog.get("a").unwrap().ssh.port, 2300);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_team_whose_local_copy_did_not_load_is_not_saved_synced_or_edited() {
        let (dir, team_dir) = team_config("team-unloaded");
        let local = team::local_path(&team_dir);
        std::fs::write(&local, "[[connection]\n").unwrap();
        let mut app = Trinect::new(Runtime::new().unwrap(), Some(dir.clone()));
        assert!(app.catalog.teams[0].unloaded);
        assert!(app.catalog.read_only("@n2/Rede"), "nothing moves into its groups");
        app.save_catalog();
        assert_eq!(std::fs::read_to_string(&local).unwrap(), "[[connection]\n", "the file stays as it was");
        app.sync_team(&egui::Context::default(), "n2");
        assert!(app.team_syncing.is_none(), "no sync starts");
        let shared = Catalog::load(&dir.join("shared.toml")).unwrap();
        assert!(shared.get("a").is_some(), "the team keeps its connection");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_catalog_file_imported_over_an_id_here_leaves_a_step_to_undo() {
        let (dir, _) = team_config("import-toml");
        let mut app = Trinect::new(Runtime::new().unwrap(), Some(dir.clone()));
        let mut mine = Connection::new();
        mine.id = "p".into();
        mine.name = "Antiga".into();
        app.catalog.upsert(mine.clone());
        app.save_catalog();
        let file = dir.join("import.toml");
        let mut theirs = Connection { name: "Nova".into(), ..mine };
        theirs.host = "192.0.2.40".into();
        Catalog { connections: vec![theirs], ..Catalog::default() }.save(&file).unwrap();
        app.catalog_view.select("p".into());
        let text = app.import_catalog_file(&egui::Context::default(), &file.to_string_lossy()).unwrap();
        assert!(app.catalog_view.picked().is_empty(), "the rows picked before are dropped");
        assert!(text.contains(&t!("app-imported-replaced", count = 1)), "{text}");
        assert_eq!(Catalog::load(&dir.join(CATALOG_FILE)).unwrap().get("p").unwrap().name, "Nova");
        let restored = app.undo.undo(&app.catalog).expect("the import is a step");
        assert_eq!(restored.get("p").unwrap().name, "Antiga");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn applying_a_wizard_import_drops_the_rows_picked_before() {
        let mut app = Trinect::new(Runtime::new().unwrap(), None);
        let mut picked = Connection::new();
        picked.id = "p".into();
        app.catalog.upsert(picked);
        app.catalog_view.select("p".into());
        assert!(!app.catalog_view.picked().is_empty());
        let mut wizard = import_view::ImportWizard::new(import::Source::Csv);
        app.apply_import(&egui::Context::default(), &mut wizard);
        assert!(app.catalog_view.picked().is_empty(), "closing the summary leaves no stale picks");
    }

    #[test]
    fn a_team_copy_another_window_wrote_is_merged_before_save_and_sync() {
        let (dir, team_dir) = team_config("team-two-windows");
        let mut first = Trinect::new(Runtime::new().unwrap(), Some(dir.clone()));
        let mut second = Trinect::new(Runtime::new().unwrap(), Some(dir.clone()));
        let mut stale = Trinect::new(Runtime::new().unwrap(), Some(dir.clone()));
        let port = |catalog: &Catalog| catalog.get("a").unwrap().ssh.port;
        // The first window changes a field of `a` here.
        first.catalog.connections.iter_mut().find(|c| c.id == "a").unwrap().ssh.port = 2201;
        first.save_catalog();
        // The second window, which never saw it, saves its own change.
        let credential = GroupCredential { user: "suporte".into(), ..Default::default() };
        second.catalog.set_group_credential("@n2/Rede", Some(credential));
        second.save_catalog();
        let local = team::load_local(&team_dir).unwrap();
        assert_eq!(port(&local), 2201, "the second window keeps the port");
        assert!(local.folder_credentials.contains_key("Rede") && port(&second.catalog) == 2201);
        // A window that saved nothing since reads the file before a sync,
        // or the port would go back to the team value.
        let shared = std::fs::read_to_string(dir.join("shared.toml")).unwrap();
        stale.sync_team(&egui::Context::default(), "n2");
        assert_eq!(port(&stale.catalog), 2201);
        let Ok(Message::TeamSynced(id, asked, before, Ok(synced))) =
            stale.rx.recv_timeout(Duration::from_secs(10))
        else {
            panic!("the sync ends");
        };
        stale.team_synced(&egui::Context::default(), id, asked, *before, Ok(*synced));
        assert_eq!(port(&stale.catalog), 2201);
        assert_eq!(std::fs::read_to_string(dir.join("shared.toml")).unwrap(), shared, "the team file stays");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
