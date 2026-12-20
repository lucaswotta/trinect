//! Files over the VNC connection, for servers with UltraVNC's or
//! TightVNC's extension: what is dropped or pasted on the screen goes to
//! the folder the panel shows, and the panel downloads from the remote
//! folders. The protocol is in `trinect_rfb::files`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui;
use trinect_rfb::{Channel, FileError, FileEvent, RemoteEntry, Session, TransferId};

use crate::components;
use crate::i18n::t;
use crate::icons::{self, Icon};
use crate::notices::Kind;
use crate::sftp;
use crate::style;
use crate::theme;

/// Width of the panel beside the remote screen.
pub const PANEL_WIDTH: f32 = 300.0;

/// What the server said of files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Offer {
    /// Nothing yet, which after the setup means no extension.
    Unknown,
    /// UltraVNC, which says whether the session may use it on the first
    /// file action.
    Available(Channel),
    Ready(Channel),
    Refused,
}

enum Listing {
    NotAsked,
    Loading,
    Entries(Vec<RemoteEntry>),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
enum State {
    Waiting,
    Running,
    Done,
    Failed(String),
    Cancelled,
}

struct Transfer {
    id: TransferId,
    name: String,
    upload: bool,
    /// The remote folder of an upload, to list again when it ends there.
    dir: Vec<String>,
    /// Where a download lands.
    local: Option<PathBuf>,
    done: u64,
    total: u64,
    state: State,
}

type Picked = Arc<Mutex<Option<Vec<PathBuf>>>>;

pub struct VncFiles {
    offer: Offer,
    /// The panel is shown beside the screen.
    pub open: bool,
    /// The folder the panel shows, where dropped and pasted files go;
    /// `None` until the server names its home folder, where they go then.
    folder: Option<Vec<String>>,
    /// The home folder was asked for since the connection was made.
    home_asked: bool,
    listing: Listing,
    transfers: Vec<Transfer>,
    download_dir: PathBuf,
    /// For the app's notices, taken each frame.
    notices: Vec<(Kind, String)>,
    /// The system window of "Enviar arquivos…", while open.
    picking: Option<Picked>,
    /// The folder of the session's SFTP column, set by the app each frame:
    /// files this server cannot take go there instead.
    pub sftp_dir: Option<String>,
    /// Files dropped or pasted on the screen for the SFTP column to send.
    for_sftp: Vec<PathBuf>,
}

/// Where files dropped or pasted on the screen go.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Route {
    Vnc,
    Sftp(String),
    Unsupported,
    Refused,
}

/// VNC when the server moves files; otherwise the SFTP of the same
/// session, if it has one; otherwise the reason it cannot.
fn route(offer: Offer, sftp_dir: Option<&str>) -> Route {
    match (offer, sftp_dir) {
        (Offer::Available(_) | Offer::Ready(_), _) => Route::Vnc,
        (Offer::Unknown | Offer::Refused, Some(dir)) => Route::Sftp(dir.to_string()),
        (Offer::Unknown, None) => Route::Unsupported,
        (Offer::Refused, None) => Route::Refused,
    }
}

impl Default for VncFiles {
    fn default() -> Self {
        Self::new()
    }
}

impl VncFiles {
    pub fn new() -> Self {
        Self {
            offer: Offer::Unknown,
            open: false,
            folder: None,
            home_asked: false,
            listing: Listing::NotAsked,
            transfers: Vec::new(),
            download_dir: sftp::download_dir(),
            notices: Vec::new(),
            picking: None,
            sftp_dir: None,
            for_sftp: Vec::new(),
        }
    }

    /// The files the SFTP column is to send, taken once.
    pub fn take_for_sftp(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.for_sftp)
    }

    pub fn take_notices(&mut self) -> Vec<(Kind, String)> {
        std::mem::take(&mut self.notices)
    }

    /// The connection is being made again: the server says anew what it
    /// takes.
    pub fn reconnecting(&mut self) {
        self.offer = Offer::Unknown;
        self.home_asked = false;
    }

    pub fn event(&mut self, session: &Session, event: FileEvent) {
        match event {
            FileEvent::Available { channel } => {
                if !matches!(self.offer, Offer::Ready(_)) {
                    self.offer = Offer::Available(channel);
                }
            }
            FileEvent::Ready { channel, home } => {
                self.offer = Offer::Ready(channel);
                if self.folder.is_none() {
                    self.folder = Some(home);
                }
                if self.open {
                    self.list(session);
                }
            }
            FileEvent::Refused { .. } => self.offer = Offer::Refused,
            FileEvent::Listing { path, mut entries } if Some(&path) == self.folder.as_ref() => {
                entries.retain(|entry| entry.name != "." && entry.name != "..");
                entries.sort_by_cached_key(|entry| (!entry.dir, entry.name.to_lowercase()));
                self.listing = Listing::Entries(entries);
            }
            FileEvent::ListingFailed { path, error } if Some(&path) == self.folder.as_ref() => {
                self.listing = Listing::Failed(error_text(&error));
            }
            FileEvent::Listing { .. } | FileEvent::ListingFailed { .. } => {}
            FileEvent::Started { id, name, total } => {
                if let Some(transfer) = self.transfer(id) {
                    (transfer.name, transfer.state) = (name, State::Running);
                    // TightVNC does not say the size of a download; the
                    // listing did.
                    if total > 0 {
                        transfer.total = total;
                    }
                }
            }
            FileEvent::Progress { id, done, total } => {
                if let Some(transfer) = self.transfer(id) {
                    (transfer.done, transfer.total) = (done, transfer.total.max(total));
                }
            }
            FileEvent::Finished { id } => {
                let folder = &self.folder;
                let Some(transfer) = self.transfers.iter_mut().find(|transfer| transfer.id == id) else {
                    return;
                };
                transfer.state = State::Done;
                transfer.done = transfer.total;
                let relist = transfer.upload && Some(&transfer.dir) == folder.as_ref();
                if relist && self.open {
                    self.list(session);
                }
            }
            FileEvent::Failed { id, error } => {
                if let Some(transfer) = self.transfer(id) {
                    transfer.state = State::Failed(error_text(&error));
                }
            }
            FileEvent::Cancelled { id } => {
                if let Some(transfer) = self.transfer(id) {
                    transfer.state = State::Cancelled;
                }
            }
        }
    }

    fn transfer(&mut self, id: TransferId) -> Option<&mut Transfer> {
        self.transfers.iter_mut().find(|transfer| transfer.id == id)
    }

    /// Lists the folder shown, or asks the server for its home folder
    /// first.
    fn list(&mut self, session: &Session) {
        match &self.folder {
            Some(folder) => {
                self.listing = Listing::Loading;
                session.list_files(folder.clone());
            }
            None if !self.home_asked => {
                self.home_asked = true;
                self.listing = Listing::Loading;
                session.files_home();
            }
            None => {}
        }
    }

    fn go(&mut self, session: &Session, folder: Vec<String>) {
        self.folder = Some(folder);
        self.list(session);
    }

    /// Sends `paths` to the folder shown, or says why it cannot.
    pub fn send(&mut self, session: &Session, paths: Vec<PathBuf>) {
        match route(self.offer, self.sftp_dir.as_deref()) {
            Route::Sftp(_) => return self.for_sftp.extend(paths),
            Route::Unsupported => return self.notices.push((Kind::Warn, t!("vnc-files-unsupported"))),
            Route::Refused => return self.notices.push((Kind::Warn, t!("vnc-files-refused"))),
            Route::Vnc => {}
        }
        let (files, folders): (Vec<PathBuf>, Vec<PathBuf>) =
            paths.into_iter().partition(|path| !path.is_dir());
        if let Some(folder) = folders.first() {
            let name = file_name(folder);
            self.notices.push((Kind::Warn, t!("vnc-files-no-folders", name = name, count = folders.len())));
        }
        // No folder yet: the server's home folder.
        let dir = self.folder.clone().unwrap_or_default();
        for local in files {
            let name = file_name(&local);
            let id = session.upload_file(local, dir.clone());
            self.transfers.push(Transfer {
                id,
                name,
                upload: true,
                dir: dir.clone(),
                local: None,
                done: 0,
                total: 0,
                state: State::Waiting,
            });
            self.open = true;
        }
    }

    fn download(&mut self, session: &Session, entry: &RemoteEntry) {
        let Some(name) = sftp::safe_local_name(&entry.name) else {
            self.notices.push((Kind::Warn, t!("sftp-unsafe-names", names = entry.name.as_str())));
            return;
        };
        let queued: Vec<PathBuf> = self
            .transfers
            .iter()
            .filter(|transfer| matches!(transfer.state, State::Waiting | State::Running))
            .filter_map(|transfer| transfer.local.clone())
            .collect();
        let local = sftp::unique_local(&self.download_dir, &name, &queued);
        let dir = self.folder.clone().unwrap_or_default();
        let mut remote = dir.clone();
        remote.push(entry.name.clone());
        let id = session.download_file(remote, local.clone());
        self.transfers.push(Transfer {
            id,
            name: entry.name.clone(),
            upload: false,
            dir,
            local: Some(local),
            done: 0,
            total: entry.size,
            state: State::Waiting,
        });
    }

    /// Opens the system window to pick files, apart from the frame.
    fn pick(&mut self, ctx: &egui::Context) {
        let picked = Picked::default();
        self.picking = Some(Arc::clone(&picked));
        let ctx = ctx.clone();
        let title = t!("vnc-files-send-title", folder = self.folder_label());
        std::thread::spawn(move || {
            let files = rfd::FileDialog::new().set_title(title).pick_files().unwrap_or_default();
            *picked.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(files);
            ctx.request_repaint();
        });
    }

    fn take_picked(&mut self, session: &Session) {
        let Some(picking) = &self.picking else { return };
        let files = picking.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(files) = files {
            self.picking = None;
            if !files.is_empty() {
                self.send(session, files);
            }
        }
    }

    /// Files dropped from the system's file manager on `zone`, the screen
    /// and the panel. While they hover, says where they go or why they
    /// cannot.
    pub fn take_drops(&mut self, ui: &egui::Ui, zone: egui::Rect, session: &Session) {
        let (hovering, dropped) = ui.input(|input| {
            (
                !input.raw.hovered_files.is_empty(),
                input.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).collect::<Vec<_>>(),
            )
        });
        remember_drop_zone(ui.ctx(), zone);
        if !hovering && dropped.is_empty() {
            return;
        }
        if !drop_point(ui.ctx()).is_some_and(|point| zone.contains(point)) {
            if hovering {
                // The pointer is not followed during a drag from another
                // program: its place is read again until the drop.
                ui.ctx().request_repaint_after(Duration::from_millis(50));
            }
            return;
        }
        if hovering {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
            let text = match route(self.offer, self.sftp_dir.as_deref()) {
                Route::Vnc => t!("vnc-files-drop", folder = self.folder_label()),
                Route::Sftp(dir) => t!("vnc-files-drop-sftp", folder = dir),
                Route::Refused => t!("vnc-files-refused"),
                Route::Unsupported => t!("vnc-files-unsupported"),
            };
            let layer = egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique(("vnc-drop", zone.min.x as i32)),
            );
            let painter = ui.ctx().layer_painter(layer);
            painter.rect_filled(zone, style::RADIUS_M, style::OVERLAY_SCRIM);
            let galley = painter.layout(
                text,
                style::proportional(style::TEXT_EMPHASIS),
                style::OVERLAY_TEXT,
                (zone.width() - 2.0 * style::SPACE_6).max(80.0),
            );
            let at = zone.center() - galley.size() / 2.0;
            painter.galley(at, galley, style::OVERLAY_TEXT);
        }
        if !dropped.is_empty() {
            self.send(session, dropped);
        }
    }

    /// The panel beside the screen: the remote folder, its files to
    /// download, "Enviar arquivos…" and the transfers.
    pub fn ui(&mut self, ui: &mut egui::Ui, session: &Session) {
        self.take_picked(session);
        if matches!(self.listing, Listing::NotAsked)
            && matches!(self.offer, Offer::Available(_) | Offer::Ready(_))
        {
            self.list(session);
        }
        let theme = theme::current(ui.ctx());
        ui.spacing_mut().item_spacing.y = style::SPACE_2;
        ui.horizontal(|ui| {
            let title = match self.offer {
                Offer::Available(channel) | Offer::Ready(channel) => {
                    t!("vnc-files-title-via", channel = channel.name())
                }
                _ => t!("vnc-files-title"),
            };
            ui.label(egui::RichText::new(title).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if components::icon_button(ui, Icon::X, t!("vnc-files-close")).clicked() {
                    self.open = false;
                }
            });
        });
        match route(self.offer, self.sftp_dir.as_deref()) {
            Route::Sftp(dir) => {
                components::note_box(ui, Icon::Info, &t!("vnc-files-via-sftp", folder = dir));
                return;
            }
            Route::Unsupported => {
                components::note_box(ui, Icon::Info, &t!("vnc-files-unsupported"));
                return;
            }
            Route::Refused => {
                components::note_box(ui, Icon::Info, &t!("vnc-files-refused"));
                return;
            }
            Route::Vnc => {}
        }
        ui.horizontal(|ui| {
            let parent = self.folder.as_ref().filter(|folder| !folder.is_empty()).map(|folder| {
                let mut parent = folder.clone();
                parent.pop();
                parent
            });
            let up = ui.add_enabled_ui(parent.is_some(), |ui| {
                components::icon_button(ui, Icon::Up, t!("vnc-files-up"))
            });
            if up.inner.clicked()
                && let Some(parent) = parent
            {
                self.go(session, parent);
            }
            if components::icon_button(ui, Icon::Refresh, t!("vnc-files-refresh")).clicked() {
                self.list(session);
            }
            let path = egui::RichText::new(self.folder_label())
                .monospace()
                .size(style::TEXT_CAPTION)
                .color(theme.text_strong.color32());
            ui.add(egui::Label::new(path).truncate());
        });
        let picking = self.picking.is_some();
        let send = ui.add_enabled(!picking, components::button(t!("vnc-files-send")));
        if send.on_hover_text(t!("vnc-files-send-hint")).clicked() {
            self.pick(ui.ctx());
        }
        let transfers_height = if self.transfers.is_empty() { 0.0 } else { ui.available_height() * 0.4 };
        let list_height = (ui.available_height() - transfers_height).max(style::ROW_HEIGHT * 2.0);
        egui::ScrollArea::vertical().id_salt("vnc-files-list").max_height(list_height).show(ui, |ui| {
            self.entries_ui(ui, session);
        });
        if !self.transfers.is_empty() {
            self.transfers_ui(ui, session);
        }
    }

    fn entries_ui(&mut self, ui: &mut egui::Ui, session: &Session) {
        let theme = theme::current(ui.ctx());
        let entries = match &self.listing {
            Listing::NotAsked | Listing::Loading => {
                ui.add(egui::Spinner::new());
                return;
            }
            Listing::Failed(error) => {
                components::note(ui, &t!("vnc-files-list-failed", error = error.as_str()));
                return;
            }
            Listing::Entries(entries) if entries.is_empty() => {
                components::note(ui, &t!("vnc-files-empty"));
                return;
            }
            Listing::Entries(entries) => entries.clone(),
        };
        ui.spacing_mut().item_spacing.y = 0.0;
        for entry in &entries {
            let (rect, response) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), style::TREE_ROW_HEIGHT),
                egui::Sense::click(),
            );
            if response.hovered() {
                ui.painter().rect_filled(rect, style::RADIUS_M, theme.hover.color32());
            }
            let icon = if entry.dir { Icon::Folder } else { Icon::File };
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(rect.left() + style::SPACE_3, rect.center().y),
                egui::Vec2::splat(14.0),
            );
            icons::paint(ui.painter(), icon_rect, icon, theme.text_weak.color32());
            let size = if entry.dir { String::new() } else { sftp::human_size(entry.size) };
            let size_galley = ui.painter().layout_no_wrap(
                size,
                style::proportional(style::TEXT_CAPTION),
                theme.text_weak.color32(),
            );
            let size_at = egui::pos2(rect.right() - style::SPACE_2 - size_galley.size().x, rect.center().y);
            let name_left = icon_rect.right() + style::SPACE_2;
            let name_width = (size_at.x - name_left - style::SPACE_2).max(0.0);
            let mut job = egui::text::LayoutJob::simple_singleline(
                entry.name.clone(),
                egui::FontId::monospace(style::TEXT_MONO),
                theme.text_strong.color32(),
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(name_width);
            let name_galley = ui.painter().layout_job(job);
            let name_at = egui::pos2(name_left, rect.center().y - name_galley.size().y / 2.0);
            ui.painter().galley(name_at, name_galley, theme.text_strong.color32());
            let size_top = rect.center().y - size_galley.size().y / 2.0;
            ui.painter().galley(egui::pos2(size_at.x, size_top), size_galley, theme.text_weak.color32());
            let hint = if entry.dir { t!("vnc-files-open-hint") } else { t!("vnc-files-download-hint") };
            if response.on_hover_text(hint).clicked() {
                if entry.dir {
                    let mut folder = self.folder.clone().unwrap_or_default();
                    folder.push(entry.name.clone());
                    self.go(session, folder);
                } else {
                    self.download(session, entry);
                }
            }
        }
    }

    fn transfers_ui(&mut self, ui: &mut egui::Ui, session: &Session) {
        let theme = theme::current(ui.ctx());
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(t!("vnc-files-transfers")).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ended = self.transfers.iter().any(|transfer| !transfer.state.running());
                if ended && ui.add(components::ghost(t!("vnc-files-clear"))).clicked() {
                    self.transfers.retain(|transfer| transfer.state.running());
                }
            });
        });
        let mut cancel = None;
        let mut open_folder = None;
        egui::ScrollArea::vertical().id_salt("vnc-files-transfers").show(ui, |ui| {
            for transfer in self.transfers.iter().rev() {
                ui.horizontal(|ui| {
                    let icon = if transfer.upload { Icon::Upload } else { Icon::Download };
                    let (icon_rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(14.0), egui::Sense::hover());
                    icons::paint(ui.painter(), icon_rect, icon, theme.text_weak.color32());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if transfer.state.running() {
                            if ui.add(components::ghost(t!("sftp-cancel-job"))).clicked() {
                                cancel = Some(transfer.id);
                            }
                        } else if let (State::Done, Some(local)) = (&transfer.state, &transfer.local)
                            && ui.add(components::ghost(t!("sftp-open-folder"))).clicked()
                        {
                            open_folder = local.parent().map(Path::to_path_buf);
                        }
                        let name = egui::RichText::new(&transfer.name)
                            .monospace()
                            .size(style::TEXT_CAPTION)
                            .color(theme.text_strong.color32());
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(name).truncate());
                        });
                    });
                });
                let fraction =
                    if transfer.total > 0 { transfer.done as f32 / transfer.total as f32 } else { 0.0 };
                let fill = match transfer.state {
                    State::Done => theme.ok,
                    State::Failed(_) | State::Cancelled => theme.danger,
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
                let status = match &transfer.state {
                    State::Waiting => t!("sftp-job-waiting"),
                    State::Running => t!(
                        "sftp-job-progress",
                        done = sftp::human_size(transfer.done),
                        total = sftp::human_size(transfer.total)
                    ),
                    State::Done if transfer.upload => {
                        let folder = if transfer.dir.is_empty() {
                            t!("vnc-files-home")
                        } else {
                            remote_path(&transfer.dir)
                        };
                        t!("vnc-files-sent", folder = folder)
                    }
                    State::Done => t!("vnc-files-received", size = sftp::human_size(transfer.total)),
                    State::Failed(error) => t!("sftp-job-failed", error = error.as_str()),
                    State::Cancelled => t!("sftp-job-cancelled"),
                };
                let color =
                    if matches!(transfer.state, State::Failed(_)) { theme.danger } else { theme.text_weak };
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(status).size(style::TEXT_CAPTION).color(color.color32()),
                    )
                    .wrap(),
                );
            }
        });
        if let Some(id) = cancel {
            session.cancel_transfer(id);
        }
        if let Some(folder) = open_folder
            && let Err(error) = sftp::open_with_system(&folder)
        {
            self.notices.push((Kind::Error, error));
        }
    }
}

impl VncFiles {
    fn folder_label(&self) -> String {
        match &self.folder {
            Some(folder) => remote_path(folder),
            None => t!("vnc-files-home"),
        }
    }
}

impl State {
    fn running(&self) -> bool {
        matches!(self, State::Waiting | State::Running)
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

/// A remote path as Windows writes it, `C:\Users\Ana`; the list of drives
/// when empty.
fn remote_path(path: &[String]) -> String {
    match path {
        [] => t!("vnc-files-drives"),
        [drive] => format!("{drive}\\"),
        _ => path.join("\\"),
    }
}

fn error_text(error: &FileError) -> String {
    match error {
        FileError::Unsupported => t!("vnc-files-unsupported"),
        FileError::Refused => t!("vnc-files-refused"),
        FileError::Rejected => t!("vnc-files-rejected"),
        FileError::Inaccessible => t!("vnc-files-inaccessible"),
        FileError::Server(text) => text.clone(),
        FileError::Local(error) => error.to_string(),
        FileError::Lost => t!("vnc-files-lost"),
        FileError::NoAnswer => t!("vnc-files-no-answer"),
        FileError::TooLarge => t!("vnc-files-too-large"),
    }
}

/// The VNC screen of a window and the pass that drew it, for the SFTP
/// column to leave the files dropped there.
#[derive(Clone, Copy)]
struct DropZone {
    rect: egui::Rect,
    pass: u64,
}

// Called outside `ctx.data` and `ctx.data_mut`: `viewport_id` takes the
// context's lock, which those hold, and the window would wait on itself.
fn drop_zone_id(ctx: &egui::Context) -> egui::Id {
    egui::Id::unique(("vnc-drop-zone", ctx.viewport_id()))
}

fn remember_drop_zone(ctx: &egui::Context, zone: egui::Rect) {
    let (id, pass) = (drop_zone_id(ctx), ctx.cumulative_pass_nr());
    ctx.data_mut(|data| data.insert_temp(id, DropZone { rect: zone, pass }));
}

/// `point` falls on the VNC screen drawn in this window in the last pass
/// or this one.
pub fn over_vnc_screen(ctx: &egui::Context, point: egui::Pos2) -> bool {
    let (id, pass) = (drop_zone_id(ctx), ctx.cumulative_pass_nr());
    let zone = ctx.data(|data| data.get_temp::<DropZone>(id));
    zone.is_some_and(|zone| zone.pass + 1 >= pass && zone.rect.contains(point))
}

/// Where the pointer is in the window, in points, while files from
/// another program hover or drop. winit reports neither, and the pointer
/// events stop during the drag, so on Windows the place is asked of the
/// system; elsewhere it is not known.
pub fn drop_point(ctx: &egui::Context) -> Option<egui::Pos2> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut point = POINT { x: 0, y: 0 };
        // SAFETY: `point` is a valid place for the call to write to.
        if unsafe { GetCursorPos(&mut point) } == 0 {
            return None;
        }
        let inner = ctx.input(|input| input.viewport().inner_rect)?;
        let scale = ctx.pixels_per_point();
        Some(egui::pos2(point.x as f32 / scale - inner.min.x, point.y as f32 / scale - inner.min.y))
    }
    #[cfg(not(windows))]
    {
        let _ = ctx;
        None
    }
}

/// The files copied in the system's file manager, for Ctrl+V on the
/// screen. Empty when the clipboard holds anything else or cannot be read.
pub fn clipboard_files() -> Vec<PathBuf> {
    arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get().file_list()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_take_vnc_then_the_sessions_sftp_then_say_why_not() {
        let ready = Offer::Ready(Channel::UltraVnc);
        assert_eq!(route(ready, Some("/home/pdv")), Route::Vnc, "a server that moves files keeps them");
        assert_eq!(route(Offer::Unknown, Some("/home/pdv")), Route::Sftp("/home/pdv".into()));
        assert_eq!(route(Offer::Refused, Some("/tmp")), Route::Sftp("/tmp".into()));
        assert_eq!(route(Offer::Unknown, None), Route::Unsupported);
        assert_eq!(route(Offer::Refused, None), Route::Refused);
    }

    #[test]
    fn remote_paths_read_as_windows_writes_them() {
        assert_eq!(remote_path(&["C:".into()]), "C:\\");
        assert_eq!(remote_path(&["C:".into(), "Users".into(), "Ana".into()]), "C:\\Users\\Ana");
    }

    #[test]
    fn the_drop_zone_is_kept_and_read_without_waiting_on_itself() {
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let ctx = egui::Context::default();
            let zone = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(100.0, 50.0));
            remember_drop_zone(&ctx, zone);
            let _ = done
                .send((over_vnc_screen(&ctx, zone.center()), over_vnc_screen(&ctx, egui::pos2(0.0, 0.0))));
        });
        let answer = finished.recv_timeout(std::time::Duration::from_secs(10));
        assert_eq!(answer, Ok((true, false)), "the context lock was taken twice: the window hangs");
    }
}
