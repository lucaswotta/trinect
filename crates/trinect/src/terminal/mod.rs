//! SSH terminal column: tabs of `alacritty_terminal` emulators, each on its
//! own PTY channel of the session's SSH connection.

pub mod keys;
pub mod links;
pub mod log;
mod mouse;
pub mod osc7;
pub mod palette;
pub mod vars;
mod view;

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event as TermEvent, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::{Config as TermConfig, TermMode};
use alacritty_terminal::vte::ansi::Processor;
use eframe::egui;
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, WeakUnboundedSender, unbounded_channel};
use trinect_ssh::{Link, PtySize};

use self::log::SessionLog;
pub use self::view::Action;
use self::view::TabView;
use crate::bar;
use crate::catalog::SavedCommand;
use crate::components;
use crate::failure::ssh_error;
use crate::i18n::t;
use crate::icons::Icon;
use crate::menu;
use crate::sftp::{RemotePath, shell_quote};
use crate::shown::Shown;
use crate::style;

/// What the emulator understands; servers without its terminfo entry fall
/// back to `xterm`.
const TERM: &str = "xterm-256color";

/// Font and history, from the preferences.
#[derive(Debug, Clone, PartialEq)]
pub struct TerminalSettings {
    pub font_size: f32,
    pub scrollback: usize,
}

/// Columns and rows of the visible screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GridSize {
    cols: usize,
    rows: usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

enum Command {
    Write(Vec<u8>),
    Resize(PtySize),
    Log(Option<Box<SessionLog>>),
}

/// Answers the emulator's queries through the channel and keeps the window
/// title a program sets.
struct Proxy {
    /// Weak because the proxy lives in the `Term` that the shell task
    /// holds: a strong sender would keep the task waiting for commands, and
    /// with it the SSH connection, after the tab is closed.
    commands: WeakUnboundedSender<Command>,
    title: Arc<Mutex<Option<String>>>,
}

impl Proxy {
    fn write(&self, bytes: Vec<u8>) {
        if let Some(commands) = self.commands.upgrade() {
            let _ = commands.send(Command::Write(bytes));
        }
    }
}

impl EventListener for Proxy {
    fn send_event(&self, event: TermEvent) {
        match event {
            TermEvent::PtyWrite(text) => {
                self.write(text.into_bytes());
            }
            TermEvent::Title(title) => *lock(&self.title) = Some(title),
            TermEvent::ResetTitle => *lock(&self.title) = None,
            TermEvent::ColorRequest(index, format) => {
                // Programs such as vim ask for the background to pick a
                // light or dark scheme.
                let reply = format(palette::current().default_rgb(index));
                self.write(reply.into_bytes());
            }
            _ => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TabStatus {
    Opening,
    Open,
    Closed(String),
    /// The SSH connection did not open the shell or dropped it; the tab
    /// can open a new shell in place.
    Lost(String),
}

/// What the I/O task and the UI share for one tab.
struct Shared {
    term: Mutex<Term<Proxy>>,
    status: Mutex<TabStatus>,
    title: Arc<Mutex<Option<String>>>,
    /// The directory last reported by OSC 7, for the SFTP column.
    cwd: Mutex<Option<String>>,
    /// The value of [`SHELL_TAG`] in the shell's environment, which finds
    /// its process on the server when the shell does not report OSC 7.
    tag: String,
    /// The log that stopped on an error and why, until the column tells the
    /// app and turns the tab's log off.
    log_failed: Mutex<Option<(PathBuf, String)>>,
    /// Output repaints only a tab in sight; the grid keeps what arrives
    /// meanwhile.
    shown: Shown,
}

/// Under `LC_`, which OpenSSH servers accept from the client by default.
pub const SHELL_TAG: &str = "LC_TRINECT_TAB";

/// A poisoned lock only means a panic elsewhere; the terminal state is
/// still drawable.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct Tab {
    number: usize,
    shared: Arc<Shared>,
    commands: UnboundedSender<Command>,
    size: GridSize,
    log_path: Option<PathBuf>,
    view: TabView,
}

impl Tab {
    fn open(
        number: usize,
        link: Arc<Link>,
        runtime: &Handle,
        ctx: &egui::Context,
        settings: &TerminalSettings,
        size: GridSize,
        pixels: (u32, u32),
    ) -> Self {
        let (commands, receiver) = unbounded_channel();
        let title = Arc::new(Mutex::new(None));
        let proxy = Proxy { commands: commands.downgrade(), title: Arc::clone(&title) };
        let config = TermConfig { scrolling_history: settings.scrollback, ..TermConfig::default() };
        let shared = Arc::new(Shared {
            term: Mutex::new(Term::new(config, &size, proxy)),
            status: Mutex::new(TabStatus::Opening),
            title,
            cwd: Mutex::new(None),
            tag: format!("{:016x}", RandomState::new().build_hasher().finish()),
            log_failed: Mutex::new(None),
            shown: Shown::default(),
        });
        let pty = pty_size(size, pixels);
        runtime.spawn(run(link, Arc::clone(&shared), receiver, pty, ctx.clone()));
        Self { number, shared, commands, size, log_path: None, view: TabView::default() }
    }

    /// What the shell put in the title (OSC 0 or 2), else "shell".
    pub fn title(&self) -> String {
        lock(&self.shared.title).clone().unwrap_or_else(|| t!("terminal-tab-shell"))
    }

    /// "1 bash" of the tab in the bar: its number and title.
    fn label(&self) -> String {
        let label = t!("terminal-tab-title", number = self.number, title = self.title());
        match self.status() {
            TabStatus::Closed(_) | TabStatus::Lost(_) => t!("terminal-tab-closed", title = label),
            _ => label,
        }
    }

    pub fn status(&self) -> TabStatus {
        lock(&self.shared.status).clone()
    }

    pub fn cwd(&self) -> Option<String> {
        lock(&self.shared.cwd).clone()
    }

    pub fn tag(&self) -> String {
        self.shared.tag.clone()
    }

    /// Resizes the emulator at once and tells the server, which sends
    /// SIGWINCH to the programs in the PTY.
    fn resize(&mut self, size: GridSize, pixels: (u32, u32)) {
        if size == self.size {
            return;
        }
        self.size = size;
        lock(&self.shared.term).resize(size);
        let _ = self.commands.send(Command::Resize(pty_size(size, pixels)));
    }

    fn set_log(&mut self, session_name: &str, on: bool) -> Result<(), String> {
        if !on {
            self.log_path = None;
            let _ = self.commands.send(Command::Log(None));
            return Ok(());
        }
        let dir = log_dir().ok_or_else(|| t!("terminal-no-log-dir"))?;
        let name = format!("{session_name}-terminal{}", self.number);
        let log = SessionLog::create(&dir, &name, SystemTime::now()).map_err(|error| {
            t!("terminal-log-not-created", dir = dir.display().to_string(), error = error.to_string())
        })?;
        self.log_path = Some(log.path().to_path_buf());
        let _ = self.commands.send(Command::Log(Some(Box::new(log))));
        Ok(())
    }

    /// Why the log of this tab stopped, once: the tab no longer records
    /// unless a newer log took its place since.
    fn take_log_failure(&mut self) -> Option<String> {
        let (path, error) = lock(&self.shared.log_failed).take()?;
        if self.log_path.as_ref() == Some(&path) {
            self.log_path = None;
        }
        Some(t!("terminal-log-interrupted", path = path.display().to_string(), error = error))
    }

    fn apply(&mut self, settings: &TerminalSettings) {
        let config = TermConfig { scrolling_history: settings.scrollback, ..TermConfig::default() };
        lock(&self.shared.term).set_options(config);
    }
}

fn pty_size(size: GridSize, (width, height): (u32, u32)) -> PtySize {
    PtySize { cols: size.cols as u32, rows: size.rows as u32, width, height }
}

/// `$XDG_DATA_HOME/trinect/logs`, `%APPDATA%\trinect\logs` on Windows.
pub fn log_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|dirs| dirs.data_dir().join("trinect").join("logs"))
}

/// Opens the shell on the session's connection and moves bytes both ways
/// until the channel or the tab closes.
async fn run(
    link: Arc<Link>,
    shared: Arc<Shared>,
    mut commands: UnboundedReceiver<Command>,
    size: PtySize,
    ctx: egui::Context,
) {
    let set_status = |status: TabStatus| {
        *lock(&shared.status) = status;
        ctx.request_repaint();
    };
    let connection = link.connection().await;
    let opened = match &connection {
        Ok(connection) => {
            connection.shell(TERM, size, &[(SHELL_TAG, &shared.tag)]).await.map_err(|error| ssh_error(&error))
        }
        Err(error) => Err(ssh_error(error)),
    };
    let (mut reader, writer) = match opened {
        Ok(shell) => shell,
        Err(error) => {
            return set_status(TabStatus::Lost(t!("terminal-not-opened", error = error)));
        }
    };
    set_status(TabStatus::Open);
    let mut processor: Processor = Processor::new();
    let mut osc7 = osc7::Osc7Scanner::default();
    let mut log: Option<Box<SessionLog>> = None;
    let ended = loop {
        tokio::select! {
            output = reader.read() => {
                let Some(bytes) = output else { break None };
                processor.advance(&mut *lock(&shared.term), &bytes);
                if let Some(cwd) = osc7.feed(&bytes) {
                    *lock(&shared.cwd) = Some(cwd);
                }
                if let Some(file) = &mut log
                    && let Err(error) = file.write(&bytes)
                {
                    log_failed(&shared, file.path(), &error);
                    log = None;
                }
                if let Some(viewport) = shared.shown.viewport(&ctx) {
                    ctx.request_repaint_of(viewport);
                }
            }
            command = commands.recv() => match command {
                Some(Command::Write(bytes)) => {
                    if let Err(error) = writer.write(&bytes).await {
                        break Some(error.to_string());
                    }
                }
                Some(Command::Resize(size)) => {
                    if let Err(error) = writer.resize(size).await {
                        break Some(error.to_string());
                    }
                }
                Some(Command::Log(new)) => {
                    if let Some(old) = log.take() {
                        finish_log(&shared, *old);
                    }
                    log = new;
                }
                // The tab was closed or the session ended.
                None => {
                    let _ = writer.close().await;
                    break None;
                }
            }
        }
    };
    if let Some(file) = log {
        finish_log(&shared, *file);
    }
    let closed = connection.as_ref().is_ok_and(|connection| connection.is_closed());
    let lost = went_with_connection(ended.is_some(), reader.exit_status(), closed);
    let reason = match (ended, reader.exit_status()) {
        (Some(error), _) => t!("terminal-connection-lost", error = error),
        (None, Some(code)) => t!("terminal-shell-exited-code", code = code),
        (None, None) => t!("terminal-shell-exited"),
    };
    set_status(if lost { TabStatus::Lost(reason) } else { TabStatus::Closed(reason) });
}

/// The tag the SFTP column looks for in `/proc`, only while the shell is
/// open: before, the server has no process with it yet, and a search then
/// would give up on the tab; after, each probe would open a connection to
/// a host that is down or refuses the login.
fn probe_tag(status: &TabStatus, tag: String) -> Option<String> {
    (*status == TabStatus::Open).then_some(tag)
}

/// Leaves why the log at `path` stopped for the column, which tells the
/// app at once rather than when the tab closes.
fn log_failed(shared: &Shared, path: &std::path::Path, error: &std::io::Error) {
    *lock(&shared.log_failed) = Some((path.to_path_buf(), error.to_string()));
}

/// The last line of a log may not reach the file either.
fn finish_log(shared: &Shared, log: SessionLog) {
    let path = log.path().to_path_buf();
    if let Err(error) = log.finish() {
        log_failed(shared, &path, &error);
    }
}

/// Whether a shell that ended went with the connection, and so opens again
/// when the host comes back: its writer failed, or its channel closed
/// without an exit status together with the connection. `exit` or a
/// shell that reported its status stays closed.
fn went_with_connection(write_failed: bool, exit_status: Option<u32>, connection_closed: bool) -> bool {
    write_failed || (exit_status.is_none() && connection_closed)
}

/// The terminal column of a session.
pub struct TerminalColumn {
    link: Arc<Link>,
    runtime: Handle,
    session_name: String,
    tabs: Vec<Tab>,
    active: usize,
    next_number: usize,
    settings: Option<TerminalSettings>,
    error: Option<String>,
    /// "+" was clicked in the bar; the tab opens with the size of the body.
    new_tab: bool,
    /// The tabs that lost their shell open a new one with the size of the
    /// body.
    reopen: bool,
    /// Typed with Enter in the tab `new_tab` opens.
    new_tab_command: Option<String>,
    /// Saved commands for this connection, set by the app every frame.
    pub saved: Vec<SavedCommand>,
    /// What the `{variables}` of a saved command become in this session.
    pub vars: vars::Vars,
    /// What the bar asked this frame, returned by `show`.
    request: Option<Action>,
}

/// Narrowest terminal tab: "1 bash" whole, with its close button.
const TAB_MIN: f32 = 88.0;
/// Longest label of a tab before the ellipsis, `.ttab .lbl`.
const LABEL_MAX: f32 = 96.0;
/// Between two tabs, `.ttabs`.
const TAB_GAP: f32 = 2.0;
const CLOSE: f32 = style::CONTROL_HEIGHT_SMALL;
/// Room kept for the "+N" button when some tabs do not fit.
const MORE_WIDTH: f32 = 36.0;

/// The tabs shown in `width`, at `TAB_MIN` each: the ones that do not fit
/// leave from the last to the first and go to "+N"; the active one stays.
fn shown_tabs(count: usize, active: usize, width: f32) -> Vec<usize> {
    let fit = |width: f32| ((width + style::SPACE_1) / (TAB_MIN + style::SPACE_1)).floor().max(1.0) as usize;
    if count <= fit(width) {
        return (0..count).collect();
    }
    let slots = fit(width - MORE_WIDTH);
    let mut shown: Vec<usize> = (0..count).filter(|&index| index != active).take(slots - 1).collect();
    if active < count {
        shown.push(active);
    }
    shown.sort_unstable();
    shown
}

/// Width of a tab with `label`: 8 before it, 4 to the close button of 24
/// and the outline, at least `TAB_MIN`.
fn tab_width(ui: &egui::Ui, label: &str) -> f32 {
    let font = egui::FontId::monospace(style::TEXT_CAPTION);
    let text = ui.painter().layout_no_wrap(label.to_owned(), font, egui::Color32::PLACEHOLDER).size().x;
    (style::SPACE_2 + text.min(LABEL_MAX) + style::SPACE_1 + CLOSE + 2.0).max(TAB_MIN)
}

/// A terminal tab of the SSH bar (`.ttab` of the mockup): mono 12, the
/// active one on `selection` with an `accent` outline, a red dot while it
/// records its log. Returns the tab and whether its close button or the
/// middle button was clicked.
fn terminal_tab(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    recording: bool,
    width: f32,
) -> (egui::Response, bool) {
    let theme = crate::theme::current(ui.ctx());
    let height = style::CONTROL_HEIGHT_SMALL;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let hovered = response.hovered();
    let fill = if active {
        theme.selection.color32()
    } else if hovered {
        theme.hover.color32()
    } else {
        egui::Color32::TRANSPARENT
    };
    let border = if active { theme.accent.color32() } else { egui::Color32::TRANSPARENT };
    let painter = ui.painter();
    let radius = egui::CornerRadius::same(style::RADIUS_M);
    painter.rect_filled(rect, radius, fill);
    painter.rect_stroke(
        rect,
        radius,
        egui::Stroke::new(style::STROKE_THIN, border),
        egui::StrokeKind::Inside,
    );
    let close_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - 1.0 - CLOSE / 2.0, rect.center().y),
        egui::Vec2::splat(CLOSE - 2.0),
    );
    let mut left = rect.left() + style::SPACE_2;
    if recording {
        let dot = egui::pos2(left + style::STATE_DOT / 2.0, rect.center().y);
        painter.circle_filled(dot, style::STATE_DOT / 2.0, theme.danger.color32());
        left += style::STATE_DOT + style::SPACE_1;
    }
    let text_rect = egui::Rect::from_min_max(
        egui::pos2(left, rect.top()),
        egui::pos2(close_rect.left() - style::SPACE_1, rect.bottom()),
    );
    let color = if active || hovered { theme.text_strong } else { theme.text };
    let mut job = egui::text::LayoutJob::simple_singleline(
        label.to_owned(),
        egui::FontId::monospace(style::TEXT_CAPTION),
        color.color32(),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(text_rect.width());
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    painter.galley(
        egui::pos2(text_rect.left(), rect.center().y - galley.size().y / 2.0),
        galley,
        color.color32(),
    );
    let close = ui.interact(close_rect, response.id.with("close"), egui::Sense::click());
    if close.hovered() {
        ui.painter().rect_filled(close_rect, radius, theme.hover.color32());
    }
    let icon = egui::Rect::from_center_size(close_rect.center(), egui::Vec2::splat(bar::ICON));
    let color = if close.hovered() { theme.text_strong } else { theme.text_weak };
    crate::icons::paint(ui.painter(), icon, Icon::X, color.color32());
    let close = close.on_hover_text(t!("terminal-close-tab"));
    components::focus_ring(ui, &response, -style::STROKE_FOCUS);
    let closed = close.clicked() || response.middle_clicked();
    (response, closed)
}

impl TerminalColumn {
    pub fn new(link: Arc<Link>, runtime: Handle, session_name: String) -> Self {
        Self {
            link,
            runtime,
            session_name,
            tabs: Vec::new(),
            active: 0,
            next_number: 1,
            settings: None,
            error: None,
            new_tab: false,
            reopen: false,
            new_tab_command: None,
            saved: Vec::new(),
            vars: vars::Vars::default(),
            request: None,
        }
    }

    /// The working directory of the active tab, when its shell reports it.
    pub fn cwd(&self) -> Option<String> {
        self.tabs.get(self.active).and_then(Tab::cwd)
    }

    /// Opens a new shell in each tab whose shell went with the connection,
    /// once the column is drawn.
    pub fn reopen_lost(&mut self) {
        self.reopen = true;
    }

    #[cfg(test)]
    pub fn reopening(&self) -> bool {
        self.reopen
    }

    /// The [`SHELL_TAG`] of the active tab's shell, once it runs on the
    /// server.
    pub fn shell_tag(&self) -> Option<String> {
        self.tabs.get(self.active).and_then(|tab| probe_tag(&tab.status(), tab.tag()))
    }

    /// Gives the keyboard to the active terminal, for F6.
    pub fn focus(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.view.focus_next_frame();
        }
    }

    /// The tabs of the column bar at the width of their label, down to
    /// `TAB_MIN` each, then "+N", and the button for a new one.
    pub fn tabs_ui(&mut self, ui: &mut egui::Ui) {
        let labels: Vec<String> = self.tabs.iter().map(Tab::label).collect();
        let natural: Vec<f32> = labels.iter().map(|label| tab_width(ui, label)).collect();
        ui.spacing_mut().item_spacing.x = TAB_GAP;
        let plus = style::CONTROL_HEIGHT_SMALL + style::SPACE_1;
        let room = (ui.available_width() - plus).max(TAB_MIN);
        let wanted: f32 = natural.iter().map(|width| width + TAB_GAP).sum();
        let shown = if wanted <= room + 0.5 {
            (0..labels.len()).collect()
        } else {
            shown_tabs(labels.len(), self.active, room)
        };
        let hidden = labels.len() - shown.len();
        let tabs_room = if hidden > 0 { room - MORE_WIDTH } else { room };
        let shared = (tabs_room / shown.len().max(1) as f32 - TAB_GAP).max(TAB_MIN);
        let mut close = None;
        for &index in &shown {
            let width = if wanted <= room + 0.5 { natural[index] } else { natural[index].min(shared) };
            let active = index == self.active;
            let hint =
                t!("terminal-tab-hint", number = self.tabs[index].number, title = self.tabs[index].title());
            let (response, closed) =
                terminal_tab(ui, &labels[index], active, self.tabs[index].log_path.is_some(), width);
            if response.on_hover_text(hint).clicked() {
                self.active = index;
            }
            if closed {
                close = Some(index);
            }
        }
        ui.spacing_mut().item_spacing.x = style::SPACE_1;
        if hidden > 0 {
            let more = bar::button_text(ui, &format!("+{hidden}"), &t!("terminal-more-tabs", count = hidden));
            egui::Popup::menu(&more).show(|ui| {
                for (index, label) in labels.iter().enumerate() {
                    if menu::check(ui, label, index == self.active).clicked() {
                        self.active = index;
                        ui.close();
                    }
                }
            });
        }
        if bar::button(ui, Icon::Plus, None, false, &t!("terminal-new-tab")).clicked() {
            self.new_tab = true;
        }
        if let Some(index) = close {
            self.tabs.remove(index);
            self.active = self.active.min(self.tabs.len().saturating_sub(1));
        }
    }

    /// Commands, "Em várias…", log and search at the right of the column
    /// bar, drawn right to left. As `fitBar` of the mockup, log and search
    /// go to the "…" menu when the column is narrow, then Commands and
    /// "Em várias…" lose their labels.
    pub fn tools_ui(&mut self, ui: &mut egui::Ui) {
        let gap = ui.spacing().item_spacing.x;
        let recording = self.tabs.get(self.active).and_then(|tab| tab.log_path.clone());
        let log_label =
            if recording.is_some() { t!("terminal-log-recording-label") } else { t!("terminal-log") };
        let tabs: f32 = self.tabs.iter().map(|tab| tab_width(ui, &tab.label()) + TAB_GAP).sum();
        let fixed = tabs + gap + style::CONTROL_HEIGHT_SMALL;
        let slots = [
            bar::Slot::compact(bar::width(ui, &t!("terminal-commands"))),
            bar::Slot::compact(bar::width(ui, &t!("terminal-multi"))),
            bar::Slot::overflow(bar::width(ui, &log_label), 2),
            bar::Slot::overflow(bar::SQUARE, 1),
        ];
        let fit = bar::fit(&slots, fixed, ui.available_width(), gap);
        let has_tab = !self.tabs.is_empty();
        let mut search = false;
        let mut log = false;
        if fit.more() {
            let more = bar::button(ui, Icon::More, None, false, &t!("terminal-column-more"));
            egui::Popup::menu(&more).show(|ui| {
                if fit.hidden[2] {
                    let label =
                        if recording.is_some() { t!("terminal-log-stop") } else { t!("terminal-log-start") };
                    let item = menu::Item::new(Icon::Log).enabled(has_tab);
                    log |= menu::item(ui, &label, item).clicked();
                }
                if fit.hidden[3] {
                    let item = menu::Item::new(Icon::Search).shortcut("Ctrl+Shift+F").enabled(has_tab);
                    search |= menu::item(ui, &t!("terminal-search-hint"), item).clicked();
                }
            });
        }
        ui.add_enabled_ui(has_tab, |ui| {
            if !fit.hidden[3] {
                let hint = t!("terminal-search-button", key = "Ctrl+Shift+F");
                let open = self.tabs.get(self.active).is_some_and(|tab| tab.view.search_open());
                search |= bar::button(ui, Icon::Search, None, open, &hint).clicked();
            }
            if !fit.hidden[2] {
                log |= match &recording {
                    Some(path) => {
                        let hint = t!("terminal-log-recording", path = path.display().to_string());
                        bar::recording(ui, &log_label, &hint).clicked()
                    }
                    None => bar::button(ui, Icon::Log, Some(&log_label), false, &t!("terminal-log-hint"))
                        .clicked(),
                };
            }
        });
        if search && let Some(tab) = self.tabs.get_mut(self.active) {
            tab.view.open_search();
        }
        if log && let Some(tab) = self.tabs.get_mut(self.active) {
            let on = tab.log_path.is_none();
            match tab.set_log(&self.session_name, on) {
                Ok(()) => {
                    if let Some(path) = recording {
                        self.request = Some(Action::LogSaved(path));
                    }
                }
                Err(error) => self.error = Some(error),
            }
        }
        let label = |text: String| if fit.compact { None } else { Some(text) };
        let multi = label(t!("terminal-multi"));
        if bar::button(ui, Icon::Many, multi.as_deref(), false, &t!("terminal-multi-hint")).clicked() {
            self.request = Some(Action::Multi);
        }
        let commands = label(t!("terminal-commands"));
        let button =
            bar::button(ui, Icon::Command, commands.as_deref(), false, &t!("terminal-commands-hint"));
        let mut picked = None;
        egui::Popup::menu(&button).show(|ui| {
            picked = commands_menu(ui, &self.saved);
        });
        let picked = match picked {
            Some(MenuPick::Command(saved)) => {
                let command = vars::expand(&saved.command, &self.vars);
                Some(MenuPick::Command(SavedCommand { command, ..saved }))
            }
            other => other,
        };
        match picked {
            Some(MenuPick::Edit) => self.request = Some(Action::EditCommands),
            Some(MenuPick::Command(saved)) if saved.paste => self.type_command(&saved.command, false),
            Some(MenuPick::Command(saved)) if saved.needs_confirm() => {
                self.request = Some(Action::ConfirmSaved(saved))
            }
            Some(MenuPick::Command(saved)) => self.type_command(&saved.command, true),
            None => {}
        }
    }

    /// Opens a tab that runs `command`, as "Acompanhar log" of the SFTP
    /// column asks.
    pub fn run_in_new_tab(&mut self, command: String) {
        self.new_tab = true;
        self.new_tab_command = Some(command);
    }

    /// The text of the active tab: the screen and up to `lines` lines in
    /// all, history included, without the blank lines at the end; `None`
    /// before a tab opens.
    pub fn text(&self, lines: usize) -> Option<String> {
        use alacritty_terminal::grid::Dimensions;
        use alacritty_terminal::index::{Column, Line, Point};
        let tab = self.tabs.get(self.active)?;
        let term = lock(&tab.shared.term);
        let rows = term.screen_lines() as i32;
        let history = term.grid().history_size() as i32;
        let top = (rows - lines.max(1) as i32).max(-history);
        let start = Point::new(Line(top), Column(0));
        let end = Point::new(Line(rows - 1), Column(term.columns().saturating_sub(1)));
        Some(term.bounds_to_string(start, end).trim_end().to_owned())
    }

    /// Writes `command` at the prompt of the active tab; `run` adds Enter.
    pub fn type_command(&mut self, command: &str, run: bool) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        let mut bytes = command.as_bytes().to_vec();
        if run {
            bytes.push(b'\r');
        }
        let _ = tab.commands.send(Command::Write(bytes));
        tab.view.focus_next_frame();
    }

    /// Draws the active terminal; the tabs are in the column bar.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        settings: &TerminalSettings,
        release_key: egui::Key,
    ) -> Option<Action> {
        if self.settings.as_ref() != Some(settings) {
            for tab in &mut self.tabs {
                tab.apply(settings);
            }
            self.settings = Some(settings.clone());
        }
        let mut request = self.request.take();
        if request.is_none() {
            request = self.tabs.iter_mut().find_map(Tab::take_log_failure).map(Action::LogFailed);
        }
        let new_tab = std::mem::take(&mut self.new_tab) || (self.tabs.is_empty() && self.next_number == 1);
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        }

        // Like `.term` in the mockup: the terminal's background reaches the
        // column's edges past the panel margin, and the text sits 12 by 8
        // inside it.
        let body = ui.available_rect_before_wrap();
        let clip = ui.clip_rect();
        let mut body = egui::Rect::from_x_y_ranges(clip.x_range(), body.top()..=clip.bottom());
        // The search band sits under the column bar, over the terminal.
        let band = self.tabs.get(self.active).is_some_and(|tab| tab.view.search_open()).then(|| {
            let band = egui::Rect::from_min_size(body.min, egui::vec2(body.width(), view::FIND_BAR));
            body.min.y = band.bottom();
            band
        });
        ui.painter().rect_filled(body, 0.0, palette::to_color32(palette::current().background));
        let available = body.shrink2(egui::vec2(style::SPACE_3, style::SPACE_2));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(available));
        let ui = &mut ui;

        let font = view::TermFont::new(ui.ctx(), settings.font_size);
        let (size, pixels) = view::grid_for(available.size(), &font);
        if std::mem::take(&mut self.reopen) {
            for tab in &mut self.tabs {
                if matches!(tab.status(), TabStatus::Lost(_)) {
                    let link = Arc::clone(&self.link);
                    *tab = Tab::open(tab.number, link, &self.runtime, ui.ctx(), settings, size, pixels);
                }
            }
        }
        if new_tab {
            let tab = Tab::open(
                self.next_number,
                Arc::clone(&self.link),
                &self.runtime,
                ui.ctx(),
                settings,
                size,
                pixels,
            );
            self.next_number += 1;
            self.tabs.push(tab);
            self.active = self.tabs.len() - 1;
            self.tabs[self.active].view.focus_next_frame();
            // Queued until the shell starts, which then reads it.
            if let Some(command) = self.new_tab_command.take() {
                self.type_command(&command, true);
            }
        }
        let Some(tab) = self.tabs.get_mut(self.active) else {
            empty_state(ui, body);
            return request;
        };
        tab.resize(size, pixels);
        let status = tab.status();
        let (shared, commands) = (Arc::clone(&tab.shared), tab.commands.clone());
        shared.shown.mark(ui.ctx());
        let action = tab.view.show(ui, &shared, &font, release_key, &|bytes| {
            let _ = commands.send(Command::Write(bytes));
        });
        if let Some(band) = band {
            tab.view.search_ui(ui, &shared, band);
        }
        if tab.view.take_log_request() && tab.log_path.is_none() {
            self.error = tab.set_log(&self.session_name, true).err();
        }
        if let Some(path) = sftp_drop(ui, available) {
            // As a paste, so the name lands as text even where the shell
            // has no `$'...'`.
            let bracketed = lock(&shared.term).mode().contains(TermMode::BRACKETED_PASTE);
            let text = format!("{} ", shell_quote(&path.0));
            let _ = commands.send(Command::Write(keys::paste_bytes(&text, bracketed)));
        }
        if let TabStatus::Opening | TabStatus::Closed(_) | TabStatus::Lost(_) = &status {
            let text = match &status {
                TabStatus::Closed(reason) | TabStatus::Lost(reason) => reason.clone(),
                _ => t!("terminal-opening"),
            };
            let area = body;
            ui.painter().rect_filled(area, 0.0, style::OVERLAY_SCRIM);
            ui.painter().text(
                area.center(),
                egui::Align2::CENTER_CENTER,
                text,
                style::proportional(style::TEXT_SECTION),
                style::OVERLAY_TEXT,
            );
        }
        request.or(action)
    }
}

/// `.empty` of the column without a terminal, centered.
fn empty_state(ui: &egui::Ui, body: egui::Rect) {
    let theme = crate::theme::current(ui.ctx());
    let painter = ui.painter();
    let title = painter.layout_no_wrap(
        t!("terminal-no-tabs-title"),
        style::strong(style::TEXT_BODY),
        theme.text_strong.color32(),
    );
    let hint = painter.layout_no_wrap(
        t!("terminal-no-tabs"),
        style::proportional(style::TEXT_BODY),
        theme.text.color32(),
    );
    let height = title.size().y + style::SPACE_1 + hint.size().y;
    let top = body.center().y - height / 2.0;
    let title_at = egui::pos2(body.center().x - title.size().x / 2.0, top);
    let hint_at = egui::pos2(body.center().x - hint.size().x / 2.0, top + title.size().y + style::SPACE_1);
    painter.galley(title_at, title, theme.text_strong.color32());
    painter.galley(hint_at, hint, theme.text.color32());
}

enum MenuPick {
    Command(SavedCommand),
    Edit,
}

/// `commandsMenu` of the mockup: the commands by scope, each with its line
/// under the name, then "Editar comandos…".
fn commands_menu(ui: &mut egui::Ui, saved: &[SavedCommand]) -> Option<MenuPick> {
    let theme = crate::theme::current(ui.ctx());
    let mut picked = None;
    let mut scopes: Vec<&str> = Vec::new();
    for command in saved {
        if !scopes.contains(&command.scope.as_str()) {
            scopes.push(&command.scope);
        }
    }
    for scope in scopes {
        let heading = if scope.is_empty() { t!("terminal-commands-all") } else { scope.replace('/', " / ") };
        ui.label(egui::RichText::new(heading).size(style::TEXT_CAPTION).color(theme.text_weak.color32()));
        for command in saved.iter().filter(|x| x.scope == scope) {
            let icon = if command.paste {
                Icon::Clipboard
            } else if command.needs_confirm() {
                Icon::Alert
            } else {
                Icon::Terminal
            };
            let mut job = egui::text::LayoutJob::default();
            let strong =
                egui::TextFormat::simple(style::proportional(style::TEXT_BODY), theme.text.color32());
            job.append(&command.name, 0.0, strong);
            let line = if command.paste {
                t!("terminal-commands-paste", command = command.command.as_str())
            } else {
                command.command.clone()
            };
            let weak =
                egui::TextFormat::simple(style::monospace(style::TEXT_CAPTION), theme.text_weak.color32());
            job.append(&format!("\n{line}"), 0.0, weak);
            let hint = if command.paste {
                t!("terminal-commands-paste-hint", command = command.command.as_str())
            } else {
                command.command.clone()
            };
            if ui.add(components::ghost(job).icon(icon)).on_hover_text(hint).clicked() {
                picked = Some(MenuPick::Command(command.clone()));
            }
        }
    }
    if saved.is_empty() {
        ui.weak(t!("terminal-commands-none"));
    }
    ui.separator();
    if ui.add(components::ghost(t!("terminal-commands-edit")).icon(Icon::Edit)).clicked() {
        picked = Some(MenuPick::Edit);
    }
    picked
}

/// A path dragged from the SFTP tree and released over `area`; outlines the
/// area while the path is held over it.
fn sftp_drop(ui: &egui::Ui, area: egui::Rect) -> Option<Arc<RemotePath>> {
    egui::DragAndDrop::payload::<RemotePath>(ui.ctx())?;
    let inside = ui.ctx().pointer_latest_pos().is_some_and(|pos| area.contains(pos));
    if !inside {
        return None;
    }
    if ui.input(|input| input.pointer.any_released()) {
        return egui::DragAndDrop::take_payload::<RemotePath>(ui.ctx());
    }
    ui.painter().rect_stroke(
        area.shrink(2.0),
        4.0,
        egui::Stroke::new(style::STROKE_FOCUS, ui.visuals().selection.stroke.color),
        egui::StrokeKind::Inside,
    );
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn tabs_that_do_not_fit_leave_from_the_last_and_the_active_stays() {
        use super::shown_tabs;
        assert_eq!(shown_tabs(3, 0, 400.0), vec![0, 1, 2]);
        // 300 points: 3 tabs of 88 fit; 5 do not, so "+N" takes room for one.
        assert_eq!(shown_tabs(5, 0, 300.0), vec![0, 1]);
        assert_eq!(shown_tabs(5, 4, 300.0), vec![0, 4]);
        assert_eq!(shown_tabs(5, 1, 60.0), vec![1]);
    }

    use super::*;

    #[test]
    fn closing_the_tab_ends_the_command_channel_while_the_term_lives() {
        let (commands, mut receiver) = unbounded_channel();
        let proxy = Proxy { commands: commands.downgrade(), title: Arc::default() };
        proxy.send_event(TermEvent::PtyWrite("\x1b[0n".into()));
        assert!(matches!(receiver.try_recv(), Ok(Command::Write(bytes)) if bytes == b"\x1b[0n"));
        drop(commands);
        assert_eq!(receiver.try_recv().err(), Some(tokio::sync::mpsc::error::TryRecvError::Disconnected));
        proxy.send_event(TermEvent::PtyWrite("ignored".into()));
    }

    fn tab_recording(path: &str) -> Tab {
        let (commands, _) = unbounded_channel();
        let proxy = Proxy { commands: commands.downgrade(), title: Arc::default() };
        let size = GridSize { cols: 10, rows: 2 };
        let shared = Arc::new(Shared {
            term: Mutex::new(Term::new(TermConfig::default(), &size, proxy)),
            status: Mutex::new(TabStatus::Open),
            title: Arc::default(),
            cwd: Mutex::new(None),
            tag: String::new(),
            log_failed: Mutex::new(None),
            shown: Shown::default(),
        });
        let log_path = Some(PathBuf::from(path));
        Tab { number: 1, shared, commands, size, log_path, view: TabView::default() }
    }

    #[test]
    fn a_log_that_fails_is_reported_once_and_turns_the_tab_log_off() {
        let mut tab = tab_recording("a.log");
        assert_eq!(tab.take_log_failure(), None);
        let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
        log_failed(&tab.shared, std::path::Path::new("a.log"), &full);
        let text = tab.take_log_failure().expect("reported");
        assert!(text.contains("a.log"), "{text}");
        assert_eq!(tab.log_path, None);
        assert_eq!(tab.take_log_failure(), None);
        // A log started since keeps recording when the old one reports.
        let mut tab = tab_recording("b.log");
        log_failed(&tab.shared, std::path::Path::new("a.log"), &full);
        assert!(tab.take_log_failure().is_some());
        assert_eq!(tab.log_path, Some(PathBuf::from("b.log")));
    }

    #[test]
    fn the_shell_is_looked_for_only_while_it_is_open() {
        let tag = || "aba-1".to_string();
        assert_eq!(probe_tag(&TabStatus::Opening, tag()), None);
        assert_eq!(probe_tag(&TabStatus::Open, tag()), Some(tag()));
        assert_eq!(probe_tag(&TabStatus::Lost("caiu".into()), tag()), None);
        assert_eq!(probe_tag(&TabStatus::Closed("exit".into()), tag()), None);
    }

    #[test]
    fn a_shell_that_went_with_the_connection_is_lost_not_closed() {
        // A reboot: the channel closes with the connection, no status.
        assert!(went_with_connection(false, None, true));
        assert!(went_with_connection(true, None, false));
        // `exit` reports a status; a shell closed by the server alone
        // leaves the connection up.
        assert!(!went_with_connection(false, Some(0), true));
        assert!(!went_with_connection(false, None, false));
    }
}
