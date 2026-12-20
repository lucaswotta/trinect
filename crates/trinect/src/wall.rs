//! The wall: live screens of the VNC connections the user picks, opened
//! only on request and never more than `WALL_MAX` at a time.
//!
//! Every screen is its own shared, view-only RFB session, paced by the
//! server-side `update_interval` and shrunk on this side before it becomes a
//! texture. Taking a screen off or closing the wall drops its session, so
//! nothing keeps talking to the servers once it is gone.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage, Rect, Sense, TextureHandle, TextureOptions, pos2, vec2};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use trinect_rfb::{Changes, Event, Framebuffer, Session};
use trinect_ssh::{HostKeyPrompt, Link};

use crate::catalog::Connection;
use crate::components;
use crate::failure::{Failed, Reason};
use crate::i18n::t;
use crate::icons::{self, Icon};
use crate::prefs::Preferences;
use crate::snapshot::{self, Snapshot};
use crate::style;
use crate::target::{Jump, Secrets, Target};
use crate::theme;

/// Most screens on the wall; each one is an open connection.
pub const WALL_MAX: usize = 12;
/// JPEG frame size behind the network estimate.
const FRAME_KB: f32 = 25.0;
const PAD: f32 = style::SPACE_2;
const GAP: f32 = style::SPACE_2;
/// At most one screen per this width; narrower walls scroll.
const MIN_CELL_WIDTH: f32 = 320.0;
const MIN_ROW_HEIGHT: f32 = 220.0;
/// The column of the other screens beside an enlarged one.
const SIDE_WIDTH: f32 = 232.0;
const SIDE_CELL_HEIGHT: f32 = 176.0;
/// Below this width the other screens go to a strip under the enlarged one.
const NARROW: f32 = 760.0;
const STRIP_HEIGHT: f32 = 184.0;
const HEAD_HEIGHT: f32 = 40.0;
const CELL_HEAD: f32 = 32.0;
/// Width of the shrunk picture; the cells are never much wider on screen.
const PICTURE_WIDTH: usize = 960;
/// Longest an update waits for its repaint. Updates of every server within
/// one rate interval, up to this, share one repaint.
const MAX_REPAINT_DELAY: Duration = Duration::from_secs(1);
/// Waits before the automatic tries of a screen whose failure may pass;
/// after the last one only Try again connects. x11vnc 0.9.13 stops
/// greeting anyone once enough connections queue up, so a screen that
/// does not answer is not dialed again every few seconds.
const RETRY_DELAYS: [Duration; 3] =
    [Duration::from_secs(20), Duration::from_secs(60), Duration::from_secs(180)];
/// A screen live this long counts as working: losing it later starts the
/// tries over. A server that drops every session soon after opening it
/// uses up the tries like one that never answers.
const STEADY: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WallRate {
    Half,
    #[default]
    One,
    Two,
    Five,
}

impl WallRate {
    pub const ALL: [WallRate; 4] = [WallRate::Half, WallRate::One, WallRate::Two, WallRate::Five];

    fn per_second(self) -> f32 {
        match self {
            WallRate::Half => 0.5,
            WallRate::One => 1.0,
            WallRate::Two => 2.0,
            WallRate::Five => 5.0,
        }
    }

    /// The `update_interval` asked of the server.
    pub fn interval(self) -> Duration {
        Duration::from_millis((1000.0 / self.per_second()) as u64)
    }

    /// "0,5", "1": the number as the language writes it.
    fn number(self) -> String {
        match self {
            WallRate::Half => t!("wall-half"),
            rate => format!("{}", rate.per_second()),
        }
    }

    pub fn label(self) -> String {
        t!("wall-rate", rate = self.number())
    }
}

/// Rough network use of `screens` at `rate`, in KB/s.
pub fn cost_kb(screens: usize, rate: WallRate) -> u32 {
    (screens as f32 * rate.per_second() * FRAME_KB).round() as u32
}

/// Columns and rows of the wall without an enlarged screen: as square as
/// the count allows, at most one screen per `MIN_CELL_WIDTH`.
pub fn grid_shape(count: usize, width: f32) -> (usize, usize) {
    let fit = ((width - 2.0 * PAD) / MIN_CELL_WIDTH).floor().max(0.0) as usize;
    let square = (count as f32).sqrt().ceil() as usize;
    let columns = square.min(fit).max(1);
    (columns, count.div_ceil(columns).max(1))
}

/// Where each screen goes, relative to the top left of the wall, and the
/// height the cells take (more than the wall when it scrolls).
pub fn grid_cells(count: usize, size: egui::Vec2) -> (Vec<Rect>, f32) {
    let (columns, rows) = grid_shape(count, size.x);
    let width = (size.x - 2.0 * PAD - GAP * (columns - 1) as f32) / columns as f32;
    let height = ((size.y - 2.0 * PAD - GAP * (rows - 1) as f32) / rows as f32).max(MIN_ROW_HEIGHT);
    let cells = (0..count)
        .map(|index| {
            let (column, row) = (index % columns, index / columns);
            let min = pos2(PAD + column as f32 * (width + GAP), PAD + row as f32 * (height + GAP));
            Rect::from_min_size(min, vec2(width, height))
        })
        .collect();
    (cells, 2.0 * PAD + rows as f32 * height + (rows - 1) as f32 * GAP)
}

/// With one screen enlarged: its place, the place of the others and
/// whether they go in a strip underneath (narrow wall) or a column beside.
pub fn focus_split(size: egui::Vec2) -> (Rect, Rect, bool) {
    let inner = Rect::from_min_size(pos2(PAD, PAD), size - vec2(2.0 * PAD, 2.0 * PAD));
    if size.x < NARROW {
        let main = Rect::from_min_max(inner.min, pos2(inner.max.x, inner.max.y - STRIP_HEIGHT - GAP));
        let side = Rect::from_min_max(pos2(inner.min.x, inner.max.y - STRIP_HEIGHT), inner.max);
        (main, side, true)
    } else {
        let main = Rect::from_min_max(inner.min, pos2(inner.max.x - SIDE_WIDTH - GAP, inner.max.y));
        let side = Rect::from_min_max(pos2(inner.max.x - SIDE_WIDTH, inner.min.y), inner.max);
        (main, side, false)
    }
}

/// The other screens in the side column or strip, relative to its start,
/// and how far they reach along it.
pub fn side_cells(count: usize, side: egui::Vec2, narrow: bool) -> (Vec<Rect>, f32) {
    let step = if narrow { SIDE_WIDTH } else { SIDE_CELL_HEIGHT };
    let cells = (0..count)
        .map(|index| {
            let along = index as f32 * (step + GAP);
            if narrow {
                Rect::from_min_size(pos2(along, 0.0), vec2(SIDE_WIDTH, side.y))
            } else {
                Rect::from_min_size(pos2(0.0, along), vec2(side.x, SIDE_CELL_HEIGHT))
            }
        })
        .collect();
    (cells, (count as f32 * (step + GAP) - GAP).max(0.0))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellState {
    Connecting,
    Live,
    Failed,
}

/// What a screen's session task shares with the UI.
#[derive(Default)]
struct TileState {
    session: Option<Session>,
    /// Why it stopped; the screen shows the reason and Try again.
    failed: Option<Failed>,
    /// The automatic try after `failed`: when it starts and its number.
    next_try: Option<(Instant, usize)>,
    /// The screens of the latest session and of the last one the server
    /// drew on, oldest first. They outlive a lost session, so the catalog
    /// card still gets the last picture when the wall closes on a screen
    /// that failed or is trying again.
    screens: Vec<LastScreen>,
    /// The screen shrunk to the picture width, waiting for the texture.
    picture: Option<ColorImage>,
}

impl TileState {
    fn keep_screen(&mut self, screen: LastScreen) {
        self.screens.retain(LastScreen::painted);
        let older = self.screens.len().saturating_sub(1);
        self.screens.drain(..older);
        self.screens.push(screen);
    }

    fn snapshot(&self) -> Option<Snapshot> {
        self.screens.iter().rev().find_map(LastScreen::snapshot)
    }
}

#[derive(Clone)]
struct LastScreen {
    framebuffer: Arc<Mutex<Framebuffer>>,
    painted: Arc<AtomicBool>,
}

impl LastScreen {
    fn painted(&self) -> bool {
        self.painted.load(Ordering::Relaxed)
    }

    /// The picture for the catalog card; `None` until the server drew.
    fn snapshot(&self) -> Option<Snapshot> {
        if !self.painted() {
            return None;
        }
        let fb = self.framebuffer.lock().unwrap_or_else(PoisonError::into_inner);
        let (width, height) = (usize::from(fb.width()), usize::from(fb.height()));
        (width > 0 && height > 0)
            .then(|| Snapshot::from_framebuffer(fb.rgba(), width, height, snapshot::now()))
    }
}

struct Tile {
    connection: Connection,
    jump: Option<Jump>,
    state: Arc<Mutex<TileState>>,
    task: JoinHandle<()>,
    texture: Option<TextureHandle>,
}

impl Drop for Tile {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Tile {
    fn snapshot(&self) -> Option<(String, Snapshot)> {
        let snapshot = self.state.lock().expect("tile lock poisoned").snapshot()?;
        Some((self.connection.id.clone(), snapshot))
    }

    fn cell_state(&self) -> CellState {
        let state = self.state.lock().expect("tile lock poisoned");
        match (&state.failed, &state.session) {
            (Some(_), _) => CellState::Failed,
            (None, Some(_)) => CellState::Live,
            (None, None) => CellState::Connecting,
        }
    }
}

pub enum WallAction {
    Close,
    /// The full session of the connection.
    Open(String),
    /// Ask to add these connections.
    Add(Vec<String>),
}

pub struct WallView {
    runtime: Handle,
    prompt: HostKeyPrompt,
    rate: WallRate,
    tiles: Vec<Tile>,
    focus: Option<String>,
    /// Last pictures of the screens taken off, for the catalog cards.
    kept: Vec<(String, Snapshot)>,
}

impl WallView {
    pub fn new(runtime: Handle, prompt: HostKeyPrompt, rate: WallRate) -> Self {
        Self { runtime, prompt, rate, tiles: Vec::new(), focus: None, kept: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    pub fn room(&self) -> usize {
        WALL_MAX - self.tiles.len()
    }

    pub fn contains(&self, id: &str) -> bool {
        self.tiles.iter().any(|tile| tile.connection.id == id)
    }

    /// Opens the screens of `connections` that fit and are not on the wall;
    /// returns how many opened.
    pub fn add(
        &mut self,
        ctx: &egui::Context,
        connections: Vec<(Connection, Option<Jump>)>,
        prefs: &Preferences,
    ) -> usize {
        let mut added = 0;
        for (connection, jump) in connections {
            if self.room() == 0 || self.contains(&connection.id) || !connection.services.vnc {
                continue;
            }
            let state = Arc::new(Mutex::new(TileState::default()));
            let task = self.spawn(ctx, &connection, jump.clone(), prefs, &state);
            self.tiles.push(Tile { connection, jump, state, task, texture: None });
            added += 1;
        }
        added
    }

    fn spawn(
        &self,
        ctx: &egui::Context,
        connection: &Connection,
        jump: Option<Jump>,
        prefs: &Preferences,
        state: &Arc<Mutex<TileState>>,
    ) -> JoinHandle<()> {
        let params = prefs.thumbnail_quality.params();
        let options = crate::VncOptions {
            jpeg_quality: Some(params.jpeg_quality),
            compress_level: Some(params.compress_level),
            // The tile tries again itself, at the pace of `RETRY_DELAYS`.
            reconnect: false,
            update_interval: Some(self.rate.interval()),
        };
        self.runtime.spawn(run_tile(
            connection.clone(),
            jump,
            prefs.clone(),
            self.prompt.clone(),
            options,
            Arc::downgrade(state),
            ctx.clone(),
        ))
    }

    /// Puts any future in place of a screen's session, so the tests can
    /// watch what closing does to its socket.
    #[cfg(test)]
    fn add_task(
        &mut self,
        connection: Connection,
        task: impl std::future::Future<Output = ()> + Send + 'static,
    ) {
        let state = Arc::new(Mutex::new(TileState::default()));
        let task = self.runtime.spawn(task);
        self.tiles.push(Tile { connection, jump: None, state, task, texture: None });
    }

    /// Takes one screen off and closes its connection, keeping its last
    /// picture for [`Self::take_pictures`].
    pub fn remove(&mut self, id: &str) {
        let picture = self.tiles.iter().filter(|tile| tile.connection.id == id).find_map(Tile::snapshot);
        self.kept.extend(picture);
        self.tiles.retain(|tile| tile.connection.id != id);
        if self.focus.as_deref() == Some(id) {
            self.focus = None;
        }
    }

    /// The last pictures of the screens taken off since the previous call.
    pub fn take_pictures(&mut self) -> Vec<(String, Snapshot)> {
        std::mem::take(&mut self.kept)
    }

    /// Closes every screen and returns the last picture of each one that
    /// showed something; one that never did keeps the card's old picture.
    pub fn close(mut self) -> Vec<(String, Snapshot)> {
        let mut pictures = self.take_pictures();
        pictures.extend(self.tiles.iter().filter_map(Tile::snapshot));
        pictures
    }

    fn reconnect(&mut self, ctx: &egui::Context, prefs: &Preferences, index: usize) {
        let tile = &self.tiles[index];
        // Carried over so a try that never draws still leaves the old picture.
        let screens = tile.state.lock().expect("tile lock poisoned").screens.clone();
        let state = Arc::new(Mutex::new(TileState { screens, ..TileState::default() }));
        let task = self.spawn(ctx, &tile.connection, tile.jump.clone(), prefs, &state);
        let tile = &mut self.tiles[index];
        tile.state = state;
        // The old task stops and its session closes as the tile drops them.
        std::mem::replace(&mut tile.task, task).abort();
        tile.texture = None;
    }

    /// "4 telas · 3 ao vivo · 1 conectando": the same words in the header,
    /// the tab and the status bar.
    /// The estimated traffic of this wall, in KB/s.
    pub fn cost(&self) -> u32 {
        cost_kb(self.tiles.len(), self.rate)
    }

    pub fn rate(&self) -> WallRate {
        self.rate
    }

    pub fn summary(&self) -> String {
        let count = |wanted| self.tiles.iter().filter(|tile| tile.cell_state() == wanted).count();
        let mut parts = vec![
            t!("wall-screens", count = self.tiles.len()),
            t!("wall-live-count", count = count(CellState::Live)),
        ];
        let connecting = count(CellState::Connecting);
        if connecting > 0 {
            parts.push(t!("wall-connecting-count", count = connecting));
        }
        let failed = count(CellState::Failed);
        if failed > 0 {
            parts.push(t!("wall-failed-count", count = failed));
        }
        parts.join(" · ")
    }

    /// `others` are the catalog connections with VNC, for the Screen menu.
    /// `name` heads the wall; `total_kb`, with more than one wall open, is
    /// the traffic of all of them.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        prefs: &Preferences,
        others: &[(String, String, String)],
        name: &str,
        total_kb: Option<u32>,
    ) -> Option<WallAction> {
        let mut action = None;
        let theme = theme::current(ui.ctx());
        egui::Panel::top("wall-head")
            .exact_size(HEAD_HEIGHT)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(theme.background.color32())
                    .inner_margin(egui::Margin::symmetric(style::SPACE_3 as i8, 0)),
            )
            .show(ui, |ui| self.head_ui(ui, prefs, others, name, total_kb, &mut action));
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme.background.color32()))
            .show(ui, |ui| self.cells_ui(ui, prefs, &mut action));
        action
    }

    fn head_ui(
        &mut self,
        ui: &mut egui::Ui,
        prefs: &Preferences,
        others: &[(String, String, String)],
        name: &str,
        total_kb: Option<u32>,
        action: &mut Option<WallAction>,
    ) {
        let theme = theme::current(ui.ctx());
        let rect = ui.max_rect();
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            egui::Stroke::new(style::STROKE_THIN, theme.border.color32()),
        );
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = style::SPACE_3;
            ui.label(
                egui::RichText::new(name)
                    .font(style::strong(style::TEXT_EMPHASIS))
                    .color(theme.text_strong.color32()),
            );
            ui.label(
                egui::RichText::new(t!("wall-head-summary", summary = self.summary(), max = WALL_MAX))
                    .size(style::TEXT_CAPTION),
            )
            .on_hover_text(t!("wall-head-hint"));
            ui.label(egui::RichText::new(t!("wall-rate-label")).size(style::TEXT_CAPTION));
            let mut rate = self.rate;
            ui.scope(|ui| {
                ui.spacing_mut().interact_size.y = style::CONTROL_HEIGHT_SMALL;
                ui.spacing_mut().button_padding.y = 2.0;
                egui::ComboBox::from_id_salt("wall-rate").selected_text(rate.label()).show_ui(ui, |ui| {
                    for choice in WallRate::ALL {
                        ui.selectable_value(&mut rate, choice, choice.label());
                    }
                });
            });
            if rate != self.rate {
                self.rate = rate;
                for index in 0..self.tiles.len() {
                    self.reconnect(ui.ctx(), prefs, index);
                }
            }
            let cost = match total_kb {
                Some(total) => t!("wall-cost-total", kb = self.cost(), total = total),
                None => t!("wall-cost-short", kb = self.cost()),
            };
            ui.label(egui::RichText::new(cost).size(style::TEXT_CAPTION).color(theme.text_weak.color32()))
                .on_hover_text(t!("wall-cost-hint", kb = FRAME_KB as u32));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = style::SPACE_2;
                let count = self.tiles.len();
                if ui
                    .add(components::danger(t!("wall-close")).small())
                    .on_hover_text(t!("wall-close-hint", count = count))
                    .clicked()
                {
                    *action = Some(WallAction::Close);
                }
                let full = count >= WALL_MAX;
                let add = ui
                    .add_enabled(!full, components::button(t!("wall-add-screen")).icon(Icon::Plus).small())
                    .on_disabled_hover_text(t!("wall-full", max = WALL_MAX));
                egui::Popup::menu(&add).show(|ui| {
                    ui.label(egui::RichText::new(t!("wall-add-title")).strong());
                    let left: Vec<_> = others.iter().filter(|(id, ..)| !self.contains(id)).collect();
                    if left.is_empty() {
                        ui.weak(t!("wall-all-in"));
                    }
                    for (id, name, host) in left {
                        if ui.button(format!("{name}  {host}")).clicked() {
                            *action = Some(WallAction::Add(vec![id.clone()]));
                        }
                    }
                });
            });
        });
    }

    fn cells_ui(&mut self, ui: &mut egui::Ui, prefs: &Preferences, action: &mut Option<WallAction>) {
        let area = ui.max_rect();
        let mut clicks = Vec::new();
        let focus =
            self.focus.as_ref().and_then(|id| self.tiles.iter().position(|tile| &tile.connection.id == id));
        match focus {
            None => {
                let (cells, height) = grid_cells(self.tiles.len(), area.size());
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    let (content, _) = ui.allocate_exact_size(vec2(area.width(), height), Sense::hover());
                    for (index, cell) in cells.into_iter().enumerate() {
                        let rect = cell.translate(content.min.to_vec2());
                        clicks.extend(self.cell_ui(ui, index, rect, false).map(|click| (index, click)));
                    }
                });
            }
            Some(main) => {
                let (main_rect, side, narrow) = focus_split(area.size());
                let main_rect = main_rect.translate(area.min.to_vec2());
                clicks.extend(self.cell_ui(ui, main, main_rect, true).map(|click| (main, click)));
                let side = side.translate(area.min.to_vec2());
                let others: Vec<usize> = (0..self.tiles.len()).filter(|&index| index != main).collect();
                let (cells, reach) = side_cells(others.len(), side.size(), narrow);
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(side));
                let scroll =
                    if narrow { egui::ScrollArea::horizontal() } else { egui::ScrollArea::vertical() };
                scroll.id_salt("wall-side").auto_shrink(false).show(&mut child, |ui| {
                    let size = if narrow { vec2(reach, side.height()) } else { vec2(side.width(), reach) };
                    let (content, _) = ui.allocate_exact_size(size, Sense::hover());
                    for (index, cell) in others.into_iter().zip(cells) {
                        let rect = cell.translate(content.min.to_vec2());
                        clicks.extend(self.cell_ui(ui, index, rect, false).map(|click| (index, click)));
                    }
                });
            }
        }
        for (index, click) in clicks {
            let id = self.tiles[index].connection.id.clone();
            match click {
                CellClick::Focus => {
                    self.focus = if self.focus.as_ref() == Some(&id) { None } else { Some(id) }
                }
                CellClick::Open => *action = Some(WallAction::Open(id)),
                CellClick::Remove => {
                    self.remove(&id);
                    if self.tiles.is_empty() {
                        *action = Some(WallAction::Close);
                    }
                }
                CellClick::Retry => self.reconnect(ui.ctx(), prefs, index),
            }
        }
    }

    /// One `.wcell`: the 32 px header and the screen fitted under it.
    fn cell_ui(&mut self, ui: &mut egui::Ui, index: usize, rect: Rect, focused: bool) -> Option<CellClick> {
        let theme = theme::current(ui.ctx());
        let tile = &mut self.tiles[index];
        let cell_state = tile.cell_state();
        let (failure, next_try) = {
            let mut state = tile.state.lock().expect("tile lock poisoned");
            if let Some(picture) = state.picture.take() {
                load_picture(ui.ctx(), &mut tile.texture, picture);
            }
            (state.failed.clone(), state.next_try)
        };
        let connection = &tile.connection;
        let mut click = None;
        let id = egui::Id::unique(("wall-cell", &connection.id));
        let view = Rect::from_min_max(pos2(rect.min.x, rect.min.y + CELL_HEAD), rect.max);
        let mut hint = t!("wall-cell-hint", name = connection.name.as_str(), host = connection.host.as_str());
        if let Some(failure) = failure.as_ref().filter(|failure| !failure.message.is_empty()) {
            hint = format!("{}\n{hint}", failure.message);
        }
        let response = ui.interact(view, id, Sense::click()).on_hover_text(hint);
        let hovered = ui.rect_contains_pointer(rect);
        if response.double_clicked() {
            click = Some(CellClick::Open);
        } else if response.clicked() {
            click = Some(CellClick::Focus);
        }
        if cell_state == CellState::Live {
            response.on_hover_cursor(egui::CursorIcon::ZoomIn);
        }

        let painter = ui.painter_at(rect);
        let radius = style::RADIUS_M;
        painter.rect_filled(rect, radius, theme.surface.color32());
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), CELL_HEAD));
        painter.rect_filled(
            head,
            egui::CornerRadius { nw: radius, ne: radius, sw: 0, se: 0 },
            theme.panel.color32(),
        );
        painter.hline(
            head.x_range(),
            head.bottom() - 0.5,
            egui::Stroke::new(style::STROKE_THIN, theme.border.color32()),
        );
        painter.rect_filled(
            view.shrink(0.5),
            egui::CornerRadius { nw: 0, ne: 0, sw: radius, se: radius },
            egui::Color32::BLACK,
        );

        let (dot, word) = match cell_state {
            CellState::Connecting => (theme.warn, t!("wall-state-connecting")),
            CellState::Live => (theme.ok, t!("wall-state-live", rate = self.rate.number())),
            CellState::Failed => (theme.danger, t!("wall-state-failed")),
        };
        let mut x = head.min.x + style::SPACE_2;
        painter.circle_filled(pos2(x + 4.0, head.center().y), 4.0, dot.color32());
        x += 8.0 + 6.0;
        let buttons = 3.0 * style::CONTROL_HEIGHT_SMALL + 2.0 * 2.0 + style::SPACE_1;
        let word_galley =
            painter.layout_no_wrap(word, style::proportional(style::TEXT_CAPTION), theme.text_weak.color32());
        let name_room = (head.max.x - buttons - x - word_galley.size().x - 6.0).max(0.0);
        let name_galley = painter.layout(
            connection.name.clone(),
            style::strong(style::TEXT_CAPTION),
            theme.text_strong.color32(),
            name_room,
        );
        let name_galley = if name_galley.rows.len() > 1 {
            let mut job = egui::text::LayoutJob::simple_singleline(
                connection.name.clone(),
                style::strong(style::TEXT_CAPTION),
                theme.text_strong.color32(),
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(name_room);
            ui.fonts_mut(|fonts| fonts.layout_job(job))
        } else {
            name_galley
        };
        let name_width = name_galley.size().x;
        painter.galley(
            pos2(x, head.center().y - name_galley.size().y / 2.0),
            name_galley,
            egui::Color32::PLACEHOLDER,
        );
        x += name_width + 6.0;
        painter.galley(
            pos2(x, head.center().y - word_galley.size().y / 2.0),
            word_galley,
            egui::Color32::PLACEHOLDER,
        );

        let button_rect = Rect::from_min_max(pos2(head.max.x - buttons, head.min.y), head.max);
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(button_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        row.spacing_mut().item_spacing.x = 2.0;
        let (zoom_icon, zoom_hint) =
            if focused { (Icon::Minimize, t!("wall-unfocus")) } else { (Icon::Maximize, t!("wall-focus")) };
        if components::icon_toggle(&mut row, zoom_icon, focused, zoom_hint).clicked() {
            click = Some(CellClick::Focus);
        }
        if components::icon_button(&mut row, Icon::Open, t!("wall-open", name = connection.name.as_str()))
            .clicked()
        {
            click = Some(CellClick::Open);
        }
        if components::icon_button(&mut row, Icon::X, t!("wall-remove", name = connection.name.as_str()))
            .clicked()
        {
            click = Some(CellClick::Remove);
        }

        let inner = view.shrink(1.0);
        match (cell_state, &tile.texture) {
            (CellState::Live, Some(texture)) | (CellState::Connecting, Some(texture)) => {
                let fitted = fit(texture.size_vec2(), inner);
                painter.image(
                    texture.id(),
                    fitted,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
                if cell_state == CellState::Connecting {
                    painter.rect_filled(inner, 0.0, style::OVERLAY_SCRIM);
                    message(&painter, inner, None, &t!("wall-connecting"));
                }
            }
            (CellState::Failed, _) => {
                let failure = failure.unwrap_or_else(|| Failed::new(Reason::Other, String::new()));
                let mut text = failure_text(&failure, connection);
                if let Some((at, attempt)) = next_try {
                    let seconds = at.saturating_duration_since(Instant::now()).as_secs_f32().ceil() as u64;
                    text.push('\n');
                    text.push_str(&t!(
                        "wall-retry-in",
                        seconds = seconds,
                        attempt = attempt,
                        max = RETRY_DELAYS.len()
                    ));
                    ui.ctx().request_repaint_after(Duration::from_secs(1));
                }
                let top = message(&painter, inner, Some(Icon::Alert), &text);
                let retry = Rect::from_center_size(
                    pos2(inner.center().x, top + 30.0),
                    vec2(140.0, style::CONTROL_HEIGHT_SMALL),
                );
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(retry)
                        .layout(egui::Layout::top_down(egui::Align::Center)),
                );
                let button = child.add(components::button(t!("wall-retry")).icon(Icon::Refresh).small());
                if !failure.message.is_empty() {
                    button.clone().on_hover_text(&failure.message);
                }
                if button.clicked() {
                    click = Some(CellClick::Retry);
                }
            }
            _ => {
                message(&painter, inner, None, &t!("wall-connecting"));
            }
        }
        let stroke = if hovered { theme.border_strong } else { theme.border };
        painter.rect_stroke(
            rect,
            radius,
            egui::Stroke::new(style::STROKE_THIN, stroke.color32()),
            egui::StrokeKind::Inside,
        );
        click
    }
}

enum CellClick {
    Focus,
    Open,
    Remove,
    Retry,
}

/// The cell text of a failure: the reason and where, or the message
/// itself when the reason has no name of its own.
fn failure_text(failure: &Failed, connection: &Connection) -> String {
    let place = match failure.reason {
        Reason::SshLogin | Reason::HostKey | Reason::NoRoute => connection.host.clone(),
        Reason::Other => shorten(&failure.message, 140),
        _ => format!("{}:{}", connection.host, connection.vnc.port),
    };
    if place.is_empty() { failure.reason.text() } else { format!("{}\n{place}", failure.reason.text()) }
}

fn shorten(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// The `.msg` of a cell: optional icon over centered text; returns the
/// bottom of the text.
fn message(painter: &egui::Painter, area: Rect, icon: Option<Icon>, text: &str) -> f32 {
    let mut job = egui::text::LayoutJob::simple(
        text.to_string(),
        style::proportional(style::TEXT_CAPTION),
        style::OVERLAY_TEXT,
        area.width() - 2.0 * style::SPACE_2,
    );
    job.halign = egui::Align::Center;
    let galley = painter.layout_job(job);
    let icon_room = if icon.is_some() { style::ICON_SIZE + style::SPACE_2 } else { 0.0 };
    let top = area.center().y - (galley.size().y + icon_room) / 2.0;
    if let Some(icon) = icon {
        let rect = Rect::from_center_size(
            pos2(area.center().x, top + style::ICON_SIZE / 2.0),
            egui::Vec2::splat(style::ICON_SIZE),
        );
        icons::paint(painter, rect, icon, style::OVERLAY_TEXT);
    }
    // Centered lines are laid out around x = 0.
    let at = pos2(area.center().x, top + icon_room);
    let bottom = at.y + galley.size().y;
    painter.galley(at, galley, style::OVERLAY_TEXT);
    bottom
}

/// Puts a shrunk screen into the picture texture.
fn load_picture(ctx: &egui::Context, texture: &mut Option<TextureHandle>, picture: ColorImage) {
    match texture {
        // Written over the old pixels, without allocating a new texture.
        Some(texture) if texture.size() == picture.size => {
            texture.set_partial([0, 0], picture, TextureOptions::LINEAR)
        }
        _ => *texture = Some(ctx.load_texture("wall-screen", picture, TextureOptions::LINEAR)),
    }
}

/// The framebuffer shrunk to the picture width when it changed since the
/// last call. The shrink reads the framebuffer under its lock instead of
/// copying it out: a copy is another full screen in memory per tile,
/// while the decoder waits only the few milliseconds of one shrink.
fn shrink_changed(framebuffer: &Mutex<Framebuffer>, max_height: usize) -> Option<ColorImage> {
    let mut fb = framebuffer.lock().unwrap_or_else(PoisonError::into_inner);
    if matches!(fb.take_changes(), Changes::None) {
        return None;
    }
    let (width, height) = (usize::from(fb.width()), usize::from(fb.height()));
    if width == 0 || height == 0 {
        return None;
    }
    let (rgba, size) = shrink(fb.rgba(), [width, height], [PICTURE_WIDTH, max_height]);
    drop(fb);
    Some(ColorImage::from_rgba_unmultiplied(size, &rgba))
}

/// Shrinks the screen off the UI thread on each new frame: nine screens
/// of 1920x1080 at 5 frames/s are 45 shrinks of 8 MB a second. Frames
/// that come during a shrink are taken by the next one. Ends with the
/// session, which holds the sender.
async fn shrink_pictures(
    framebuffer: Arc<Mutex<Framebuffer>>,
    mut frames: mpsc::Receiver<()>,
    state: Weak<Mutex<TileState>>,
    ctx: egui::Context,
    repaint_delay: Duration,
) {
    while frames.recv().await.is_some() {
        // Narrowing to the picture width can leave a very tall desktop
        // above the GPU's texture limit, past which wgpu panics.
        let max_height = ctx.input(|input| input.max_texture_side);
        let framebuffer = Arc::clone(&framebuffer);
        let shrunk = tokio::task::spawn_blocking(move || shrink_changed(&framebuffer, max_height)).await;
        let Ok(Some(picture)) = shrunk else { continue };
        let Some(state) = state.upgrade() else { return };
        state.lock().expect("tile lock poisoned").picture = Some(picture);
        ctx.request_repaint_after(repaint_delay);
    }
}

/// Keeps one screen connected: opens it, and after a failure that may pass
/// tries again on `RETRY_DELAYS`.
async fn run_tile(
    connection: Connection,
    jump: Option<Jump>,
    prefs: Preferences,
    prompt: HostKeyPrompt,
    options: crate::VncOptions,
    state: Weak<Mutex<TileState>>,
    ctx: egui::Context,
) {
    let attempt = || open_tile(&connection, jump.clone(), &prefs, &prompt, options, &state, &ctx);
    keep_trying(&state, &ctx, &RETRY_DELAYS, attempt).await;
}

/// Runs `attempt` until it fails for a reason that will not pass by itself
/// or the `delays` run out, waiting each delay in turn before trying again.
/// An attempt gives the channel its session reports the loss on.
async fn keep_trying<F, Fut>(
    state: &Weak<Mutex<TileState>>,
    ctx: &egui::Context,
    delays: &[Duration],
    mut attempt: F,
) where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<mpsc::UnboundedReceiver<Failed>, Failed>>,
{
    let mut tries = 0;
    loop {
        let failed = match attempt().await {
            Ok(mut lost) => {
                let live_since = Instant::now();
                // Closed without a word: the session was dropped.
                let Some(failed) = lost.recv().await else { return };
                if live_since.elapsed() >= STEADY {
                    tries = 0;
                }
                failed
            }
            Err(failed) => failed,
        };
        let delay = delays.get(tries).copied().filter(|_| failed.reason.may_pass());
        {
            let Some(state) = state.upgrade() else { return };
            let mut state = state.lock().expect("tile lock poisoned");
            state.session = None;
            state.failed = Some(failed);
            state.next_try = delay.map(|delay| (Instant::now() + delay, tries + 1));
        }
        ctx.request_repaint();
        let Some(delay) = delay else { return };
        tokio::time::sleep(delay).await;
        tries += 1;
        {
            let Some(state) = state.upgrade() else { return };
            let mut state = state.lock().expect("tile lock poisoned");
            state.failed = None;
            state.next_try = None;
        }
        ctx.request_repaint();
    }
}

/// Connects one screen, through the connection's SSH tunnel when it has
/// one, and hands the session to the tile.
async fn open_tile(
    connection: &Connection,
    jump: Option<Jump>,
    prefs: &Preferences,
    prompt: &HostKeyPrompt,
    options: crate::VncOptions,
    state: &Weak<Mutex<TileState>>,
    ctx: &egui::Context,
) -> Result<mpsc::UnboundedReceiver<Failed>, Failed> {
    let loaded = {
        let (connection, prefs) = (connection.clone(), prefs.clone());
        tokio::task::spawn_blocking(move || {
            let (secrets, vault_error) = Secrets::load(&connection.id, &connection.inherited_vaults);
            let from_group = secrets.vnc_from_group;
            Target::from_connection(&connection, &prefs, secrets, jump)
                .map(|target| (target, vault_error, from_group))
        })
        .await
        .unwrap_or_else(|error| Err(error.to_string()))
    };
    let (target, vault_error, from_group) = loaded.map_err(|error| Failed::new(Reason::Other, error))?;
    let link = match target.ssh.as_ref().filter(|_| target.tunnel) {
        Some(config) => {
            let link = Arc::new(Link::new(config.clone(), prompt.clone()));
            if let Err(error) = link.connection().await {
                let message = t!("wall-ssh-error", error = crate::failure::ssh_error(&error));
                return Err(Failed::new(Reason::of_ssh(&error), with_vault(message, &vault_error)));
            }
            Some(link)
        }
        None => None,
    };
    let repaint_delay = options.update_interval.unwrap_or_default().min(MAX_REPAINT_DELAY);
    let (lost_tx, lost_rx) = mpsc::unbounded_channel();
    let painted = Arc::new(AtomicBool::new(false));
    let drawn = painted.clone();
    // One pending frame is enough: the shrink takes every change since.
    let (frame_tx, frame_rx) = mpsc::channel(1);
    let on_event = move |event| match event {
        Event::FramebufferUpdated => {
            drawn.store(true, Ordering::Relaxed);
            let _ = frame_tx.try_send(());
        }
        Event::Disconnected(error) => {
            let failed = match error {
                Some(error) => Failed::new(Reason::of_vnc(&error), crate::failure::vnc_error(&error)),
                None => Failed::new(Reason::Closed, t!("wall-closed-by-server")),
            };
            let _ = lost_tx.send(failed);
        }
        // Without `reconnect` the session never tries again by itself.
        Event::Reconnecting { .. } | Event::Reconnected { .. } | Event::GaveUp { .. } => {}
        Event::CursorChanged
        | Event::Bell
        | Event::CutText(_)
        | Event::CutTextTooLong { .. }
        | Event::Files(_) => {}
    };
    // A changed key fails the tile with its reason; the dialog to remove
    // the old key belongs to a session tab.
    let trust = crate::VncTrust {
        known_hosts: prefs.known_hosts_path(),
        prompt: prompt.clone(),
        on_changed: Box::new(|_| {}),
    };
    let session = crate::open_vnc(&target, link, options, on_event, trust).await.map_err(|failed| {
        // Points at the group credential, the one place to fix it for
        // every screen of the group.
        let reason = match failed.reason {
            Reason::PasswordRefused if from_group => Reason::GroupPasswordRefused,
            reason => reason,
        };
        Failed::new(reason, with_vault(failed.message, &vault_error))
    })?;
    let shrinker =
        shrink_pictures(session.framebuffer.clone(), frame_rx, state.clone(), ctx.clone(), repaint_delay);
    tokio::spawn(shrinker);
    if let Some(state) = state.upgrade() {
        let mut state = state.lock().expect("tile lock poisoned");
        state.keep_screen(LastScreen { framebuffer: session.framebuffer.clone(), painted });
        state.session = Some(session);
        state.failed = None;
    }
    ctx.request_repaint();
    Ok(lost_rx)
}

/// A missing password may be why the login failed: the vault error goes
/// with the message.
fn with_vault(message: String, vault_error: &Option<String>) -> String {
    match vault_error {
        Some(vault) => t!("wall-error-with-vault", error = message, vault = vault.as_str()),
        None => message,
    }
}

/// The largest rectangle of the picture's proportions centered in `area`.
fn fit(picture: egui::Vec2, area: Rect) -> Rect {
    let scale = (area.width() / picture.x).min(area.height() / picture.y);
    Rect::from_center_size(area.center(), picture * scale.max(0.0))
}

/// Shrinks RGBA pixels to fit `max_width` x `max_height`, keeping the
/// proportions, by averaging every source pixel that falls in each output
/// pixel.
fn shrink(
    rgba: &[u8],
    [width, height]: [usize; 2],
    [max_width, max_height]: [usize; 2],
) -> (Vec<u8>, [usize; 2]) {
    if (width <= max_width && height <= max_height) || max_width == 0 || max_height == 0 {
        return (rgba.to_vec(), [width, height]);
    }
    // The side that overflows more sets the scale.
    let (out_width, out_height) = if width * max_height >= height * max_width {
        (max_width, ((height * max_width + width / 2) / width).max(1))
    } else {
        (((width * max_height + height / 2) / height).max(1), max_height)
    };
    let mut out = vec![0u8; out_width * out_height * 4];
    for out_y in 0..out_height {
        let (y0, y1) = span(out_y, out_height, height);
        for out_x in 0..out_width {
            let (x0, x1) = span(out_x, out_width, width);
            let mut sum = [0u32; 4];
            for y in y0..y1 {
                let row = &rgba[(y * width + x0) * 4..(y * width + x1) * 4];
                for pixel in row.as_chunks::<4>().0 {
                    for (total, &value) in sum.iter_mut().zip(pixel) {
                        *total += u32::from(value);
                    }
                }
            }
            let count = ((y1 - y0) * (x1 - x0)) as u32;
            let at = (out_y * out_width + out_x) * 4;
            for (channel, total) in sum.iter().enumerate() {
                out[at + channel] = ((total + count / 2) / count) as u8;
            }
        }
    }
    (out, [out_width, out_height])
}

/// Source pixels `[start, end)` behind output pixel `index` of `out_len`;
/// never empty.
fn span(index: usize, out_len: usize, len: usize) -> (usize, usize) {
    let start = index * len / out_len;
    let end = ((index + 1) * len / out_len).max(start + 1);
    (start, end.min(len))
}

/// One connection offered by the Open in the wall dialog.
pub struct Candidate {
    pub id: String,
    pub name: String,
    pub host: String,
    pub tags: Vec<String>,
    /// Down at the last check, or its tab failed: unchecked, with a warning.
    pub down: Option<String>,
    /// Answered at the last check, for "Only the ones up".
    pub up: bool,
    pub checked: bool,
}

impl Candidate {
    /// `needle` is already lowercase.
    fn matches(&self, needle: &str) -> bool {
        needle.is_empty()
            || self.name.to_lowercase().contains(needle)
            || self.host.to_lowercase().contains(needle)
            || self.tags.iter().any(|tag| tag.to_lowercase().contains(needle))
    }
}

/// The Open in the wall (or Add to the wall) dialog.
/// An open wall with room, where the checked screens can go.
#[derive(Debug, Clone)]
pub struct Destination {
    pub number: usize,
    pub name: String,
    /// Screens already on it.
    pub len: usize,
    /// The rate its screens run at, which the added ones take.
    pub rate: WallRate,
}

pub struct WallAsk {
    pub candidates: Vec<Candidate>,
    /// Picked connections left out: no VNC or already on the wall.
    pub skipped: usize,
    /// Screens already on the wall; `None` when the wall is closed and the
    /// dialog chooses the rate.
    pub existing: Option<usize>,
    /// The open walls with room.
    pub destinations: Vec<Destination>,
    /// The number of the wall picked among `destinations`; `None` opens a
    /// new wall.
    pub target: Option<usize>,
    /// The rate of the wall the screens go to: the one picked for a new
    /// wall, or the open wall's own.
    pub rate: WallRate,
    /// The rate picked for a new wall, kept while an open one is picked.
    new_rate: WallRate,
    /// Narrows the list by name, host or tag.
    pub filter: String,
    /// The row a Shift+click checks or unchecks from.
    anchor: Option<usize>,
    /// The last bulk check stopped at the limit.
    limited: bool,
}

impl WallAsk {
    /// The first ones that fit come checked, unless they were down.
    pub fn new(
        mut candidates: Vec<Candidate>,
        skipped: usize,
        existing: Option<usize>,
        rate: WallRate,
    ) -> Self {
        let room = WALL_MAX - existing.unwrap_or(0);
        for (index, candidate) in candidates.iter_mut().enumerate() {
            candidate.checked = index < room && candidate.down.is_none();
        }
        Self {
            candidates,
            skipped,
            existing,
            destinations: Vec::new(),
            target: None,
            rate,
            new_rate: rate,
            filter: String::new(),
            anchor: None,
            limited: false,
        }
    }

    /// The open walls the screens can join, and the one picked first.
    pub fn toward(mut self, destinations: Vec<Destination>, target: Option<usize>) -> Self {
        self.destinations = destinations;
        self.pick(target);
        self
    }

    /// Where the screens go; the first ones that fit there come checked,
    /// unless they were down. A wall not among the destinations is a new one.
    fn pick(&mut self, target: Option<usize>) {
        if self.target.is_none() {
            self.new_rate = self.rate;
        }
        let wall = target.and_then(|number| self.destinations.iter().find(|wall| wall.number == number));
        self.target = wall.map(|wall| wall.number);
        self.existing = wall.map(|wall| wall.len);
        self.rate = wall.map_or(self.new_rate, |wall| wall.rate);
        let room = WALL_MAX - self.existing.unwrap_or(0);
        for (index, candidate) in self.candidates.iter_mut().enumerate() {
            candidate.checked = index < room && candidate.down.is_none();
        }
        self.limited = false;
    }

    /// The choice between a new wall and an open one with room.
    fn target_ui(&mut self, ui: &mut egui::Ui) {
        if self.destinations.is_empty() {
            return;
        }
        let label = |target: Option<usize>| match target
            .and_then(|number| self.destinations.iter().find(|wall| wall.number == number))
        {
            Some(wall) => t!("wall-ask-target-open", name = wall.name.as_str(), room = WALL_MAX - wall.len),
            None => t!("wall-ask-target-new"),
        };
        let mut target = self.target;
        egui::Grid::new("wall-ask-target")
            .num_columns(2)
            .min_col_width(LABEL_WIDTH - style::SPACE_4)
            .spacing([style::SPACE_4, 0.0])
            .show(ui, |ui| {
                ui.label(t!("wall-ask-target"));
                egui::ComboBox::from_id_salt("wall-ask-target-pick")
                    .width(ui.available_width())
                    .selected_text(label(target))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut target, None, label(None));
                        for wall in &self.destinations {
                            ui.selectable_value(&mut target, Some(wall.number), label(Some(wall.number)));
                        }
                    });
                ui.end_row();
            });
        if target != self.target {
            self.pick(target);
        }
    }

    /// The rows the filter leaves, by index.
    pub fn visible(&self) -> Vec<usize> {
        let needle = self.filter.trim().to_lowercase();
        (0..self.candidates.len()).filter(|&index| self.candidates[index].matches(&needle)).collect()
    }

    /// Sets the shown rows of `rows` to `checked`, checking only while the
    /// wall has room; the rows that did not fit stay unchecked.
    fn set_rows(&mut self, rows: impl IntoIterator<Item = usize>, checked: impl Fn(&Candidate) -> bool) {
        let mut total = self.total();
        self.limited = false;
        for index in rows {
            let candidate = &mut self.candidates[index];
            let wanted = checked(candidate);
            if wanted == candidate.checked {
                continue;
            }
            if wanted && total >= WALL_MAX {
                self.limited = true;
                continue;
            }
            candidate.checked = wanted;
            if wanted { total += 1 } else { total -= 1 }
        }
    }

    /// Checks the shown rows in order until the wall is full.
    pub fn check_all(&mut self) {
        self.set_rows(self.visible(), |_| true);
    }

    pub fn uncheck_all(&mut self) {
        self.set_rows(self.visible(), |_| false);
    }

    /// Checks only the shown rows that answered at the last check.
    pub fn check_up(&mut self) {
        let visible = self.visible();
        // Unchecking first frees the room the ones up need.
        self.set_rows(visible.iter().copied(), |candidate| candidate.checked && candidate.up);
        self.set_rows(visible, |candidate| candidate.up);
    }

    /// Records a click on `index`; with Shift the shown rows since the
    /// previous click take its new state.
    pub fn clicked(&mut self, index: usize, shift: bool) {
        self.limited = false;
        let Some(anchor) = self.anchor.filter(|_| shift) else {
            self.anchor = Some(index);
            return;
        };
        let checked = self.candidates[index].checked;
        let (low, high) = (anchor.min(index), anchor.max(index));
        let rows: Vec<_> = self.visible().into_iter().filter(|row| (low..=high).contains(row)).collect();
        // The clicked row already changed and holds its place in the count.
        self.set_rows(rows, |_| checked);
        self.anchor = Some(index);
    }

    pub fn checked(&self) -> Vec<String> {
        self.candidates.iter().filter(|c| c.checked).map(|c| c.id.clone()).collect()
    }

    /// Screens over the limit once these are added.
    pub fn over(&self) -> Option<usize> {
        let total = self.total();
        (total > WALL_MAX).then(|| total - WALL_MAX)
    }

    fn total(&self) -> usize {
        self.checked().len() + self.existing.unwrap_or(0)
    }

    /// The filter field and the buttons that check many rows at once.
    fn tools_ui(&mut self, ui: &mut egui::Ui) {
        let edit = egui::TextEdit::singleline(&mut self.filter).hint_text(t!("wall-ask-filter"));
        components::form_field(ui, edit.desired_width(ui.available_width()), false);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = style::SPACE_2;
            let check_all = components::button(t!("wall-ask-check-all")).small();
            if ui.add(check_all).on_hover_text(t!("wall-ask-check-all-hint", max = WALL_MAX)).clicked() {
                self.check_all();
            }
            let check_up = components::button(t!("wall-ask-check-up")).small();
            if ui.add(check_up).on_hover_text(t!("wall-ask-check-up-hint")).clicked() {
                self.check_up();
            }
            let uncheck_all = components::button(t!("wall-ask-uncheck-all")).small();
            if ui.add(uncheck_all).on_hover_text(t!("wall-ask-uncheck-all-hint")).clicked() {
                self.uncheck_all();
            }
        });
    }

    /// Draws the dialog; `Some(true)` opens the checked ones, `Some(false)`
    /// cancels.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<bool> {
        let mut answer = None;
        let adding = self.existing.is_some();
        let room = WALL_MAX - self.existing.unwrap_or(0);
        let title = if adding { t!("wall-ask-add-title") } else { t!("wall-ask-title") };
        let modal = components::dialog(ctx, egui::Id::unique("wall-ask"), style::DIALOG_M, |ui| {
            if components::dialog_header(ui, Icon::Wall, &title, None, true) {
                answer = Some(false);
            }
            components::dialog_body(ui, |ui| {
                self.target_ui(ui);
                let note = if adding {
                    t!("wall-ask-note-add", room = room, max = WALL_MAX)
                } else {
                    t!("wall-ask-note", max = WALL_MAX)
                };
                components::note(ui, &note);
                let theme = theme::current(ui.ctx());
                self.tools_ui(ui);
                let list = egui::Frame::NONE
                    .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
                    .corner_radius(style::RADIUS_M)
                    .inner_margin(egui::Margin::symmetric(8, 4));
                list.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical().max_height(240.0).auto_shrink([false, true]).show(
                        ui,
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.spacing_mut().interact_size.y = style::CONTROL_HEIGHT_SMALL;
                            let visible = self.visible();
                            if visible.is_empty() {
                                ui.weak(t!("wall-ask-no-match"));
                            }
                            let mut click = None;
                            for index in visible {
                                let candidate = &mut self.candidates[index];
                                ui.horizontal(|ui| {
                                    ui.set_height(style::CONTROL_HEIGHT_SMALL);
                                    let checkbox = ui.checkbox(&mut candidate.checked, "");
                                    if checkbox.on_hover_text(t!("wall-ask-range-hint")).clicked() {
                                        click = Some(index);
                                    }
                                    ui.label(
                                        egui::RichText::new(&candidate.name)
                                            .strong()
                                            .color(theme.text_strong.color32()),
                                    );
                                    if let Some(down) = &candidate.down {
                                        ui.label(
                                            egui::RichText::new(down)
                                                .size(style::TEXT_CAPTION)
                                                .color(theme.warn.color32()),
                                        );
                                    }
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.label(
                                            egui::RichText::new(&candidate.host)
                                                .font(style::monospace(style::TEXT_CAPTION))
                                                .color(theme.text_weak.color32()),
                                        );
                                    });
                                });
                            }
                            if let Some(index) = click {
                                let shift = ui.input(|input| input.modifiers.shift);
                                self.clicked(index, shift);
                            }
                        },
                    );
                });
                if self.limited {
                    let text = egui::RichText::new(t!("wall-ask-limited", max = WALL_MAX));
                    ui.add(egui::Label::new(text.color(theme.warn.color32())).wrap());
                }
                if self.skipped > 0 {
                    components::note(ui, &t!("wall-ask-skipped", count = self.skipped));
                }
                if !adding {
                    egui::Grid::new("wall-ask-form")
                        .num_columns(2)
                        .min_col_width(LABEL_WIDTH - style::SPACE_4)
                        .spacing([style::SPACE_4, 0.0])
                        .show(ui, |ui| {
                            ui.label(t!("wall-rate-label"));
                            egui::ComboBox::from_id_salt("wall-ask-rate")
                                .width(160.0)
                                .selected_text(self.rate.label())
                                .show_ui(ui, |ui| {
                                    for choice in WallRate::ALL {
                                        ui.selectable_value(&mut self.rate, choice, choice.label());
                                    }
                                });
                            ui.end_row();
                        });
                }
                let down = self.candidates.iter().filter(|c| c.checked && c.down.is_some()).count();
                let cost = match self.over() {
                    Some(extra) => egui::RichText::new(t!(
                        "wall-ask-over",
                        total = self.total(),
                        max = WALL_MAX,
                        extra = extra
                    ))
                    .color(theme.danger.color32()),
                    None => egui::RichText::new(t!(
                        "wall-ask-cost",
                        total = self.total(),
                        rate = self.rate.number(),
                        kb = cost_kb(self.total(), self.rate)
                    )),
                };
                egui::Frame::NONE
                    .fill(theme.panel.color32())
                    .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
                    .corner_radius(style::RADIUS_M)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(egui::Label::new(cost).wrap());
                        if down > 0 && self.over().is_none() {
                            let text = egui::RichText::new(t!("wall-ask-down", count = down));
                            ui.add(egui::Label::new(text.color(theme.warn.color32())).wrap());
                        }
                    });
            });
            let count = self.checked().len();
            let ready = count > 0 && self.over().is_none();
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    if ui.add(components::button(t!("app-cancel"))).clicked() {
                        answer = Some(false);
                    }
                    let go = match (count, adding) {
                        (0, _) => t!("wall-ask-open-none"),
                        (_, true) => t!("wall-ask-add", count = count),
                        (_, false) => t!("wall-ask-open", count = count),
                    };
                    if ui.add_enabled(ready, components::primary(go)).clicked() {
                        answer = Some(true);
                    }
                },
            );
        });
        if modal.should_close() && answer.is_none() {
            answer = Some(false);
        }
        answer
    }
}

/// The label column of `.form`.
const LABEL_WIDTH: f32 = 136.0;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    /// A narrow, very tall desktop narrowed to the picture width could stay
    /// above the GPU's texture limit and make wgpu panic.
    #[test]
    fn shrink_fits_both_sides() {
        let tall = vec![200u8; 4 * 20 * 400];
        let (rgba, size) = shrink(&tall, [20, 400], [960, 100]);
        assert_eq!(size, [5, 100]);
        assert!(rgba.iter().all(|&value| value == 200));
        let (_, size) = shrink(&tall, [20, 400], [10, 1000]);
        assert_eq!(size, [10, 200]);
        let (_, size) = shrink(&tall, [20, 400], [960, 8192]);
        assert_eq!(size, [20, 400]);
    }

    /// The screen is shrunk on its own task and the UI only loads the
    /// picture: a frame with no change shrinks nothing.
    #[test]
    fn new_frames_are_shrunk_off_the_ui_into_the_tile() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let framebuffer = Arc::new(Mutex::new(Framebuffer::new(1920, 1080)));
        let state = Arc::new(Mutex::new(TileState::default()));
        let (frames, frame_rx) = mpsc::channel(1);
        let ctx = egui::Context::default();
        let shrinker =
            shrink_pictures(Arc::clone(&framebuffer), frame_rx, Arc::downgrade(&state), ctx, Duration::ZERO);
        let task = runtime.spawn(shrinker);
        frames.try_send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let picture = loop {
            if let Some(picture) = state.lock().unwrap().picture.take() {
                break picture;
            }
            assert!(Instant::now() < deadline, "no picture");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(picture.size, [PICTURE_WIDTH, 540]);
        assert!(shrink_changed(&framebuffer, 8192).is_none(), "nothing changed since");

        // The session going drops the sender and ends the task.
        drop(frames);
        runtime.block_on(task).unwrap();
    }

    #[test]
    fn grid_is_square_and_one_screen_per_320_px() {
        assert_eq!(grid_shape(1, 1440.0), (1, 1));
        assert_eq!(grid_shape(4, 1440.0), (2, 2));
        assert_eq!(grid_shape(5, 1440.0), (3, 2));
        assert_eq!(grid_shape(9, 1440.0), (3, 3));
        // Full HD holds five of 320: twelve screens make 4 x 3.
        assert_eq!(grid_shape(12, 1920.0), (4, 3));
        assert_eq!(grid_shape(12, 1300.0), (4, 3));
        assert_eq!(grid_shape(12, 1200.0), (3, 4));
        // 720 - 16 holds two of 320.
        assert_eq!(grid_shape(9, 720.0), (2, 5));
        assert_eq!(grid_shape(3, 200.0), (1, 3));
    }

    #[test]
    fn grid_cells_fill_the_wall_and_scroll_past_the_minimum_row() {
        let (cells, height) = grid_cells(4, vec2(1000.0, 800.0));
        assert_eq!(height, 800.0);
        assert_eq!(cells[0], Rect::from_min_size(pos2(8.0, 8.0), vec2(488.0, 388.0)));
        assert_eq!(cells[3].max, pos2(992.0, 792.0));
        // Five rows of 220 do not fit in 400: the wall scrolls.
        let (cells, height) = grid_cells(9, vec2(720.0, 400.0));
        assert_eq!(cells[8].height(), MIN_ROW_HEIGHT);
        assert_eq!(height, 16.0 + 5.0 * 220.0 + 4.0 * 8.0);
        // Twelve on a Full HD wall fit without scrolling.
        let (cells, height) = grid_cells(12, vec2(1920.0, 1000.0));
        assert_eq!(height, 1000.0);
        assert_eq!(cells[11].max, pos2(1912.0, 992.0));
    }

    #[test]
    fn enlarged_screen_keeps_the_others_beside_or_under_it() {
        let (main, side, narrow) = focus_split(vec2(1200.0, 700.0));
        assert!(!narrow);
        assert_eq!(side.width(), SIDE_WIDTH);
        assert_eq!(main.max.x + GAP, side.min.x);
        let (cells, reach) = side_cells(3, side.size(), narrow);
        assert_eq!(cells[1].min.y, SIDE_CELL_HEIGHT + GAP);
        assert_eq!(reach, 3.0 * SIDE_CELL_HEIGHT + 2.0 * GAP);

        let (main, side, narrow) = focus_split(vec2(700.0, 700.0));
        assert!(narrow);
        assert_eq!(side.height(), STRIP_HEIGHT);
        assert_eq!(main.max.y + GAP, side.min.y);
        let (cells, _) = side_cells(2, side.size(), narrow);
        assert_eq!(cells[1].min.x, SIDE_WIDTH + GAP);
    }

    #[test]
    fn cost_follows_the_rate() {
        assert_eq!(cost_kb(4, WallRate::One), 100);
        assert_eq!(cost_kb(9, WallRate::Half), 113);
        assert_eq!(WallRate::Five.interval(), Duration::from_millis(200));
        assert_eq!(WallRate::Half.interval(), Duration::from_secs(2));
    }

    fn candidate(index: usize, down: bool) -> Candidate {
        Candidate {
            id: format!("c{index}"),
            name: format!("Estação {index}"),
            host: format!("10.0.0.{index}"),
            tags: vec![if index.is_multiple_of(2) { "Caixa" } else { "Balcão" }.into()],
            down: down.then(|| "fora do ar".into()),
            up: !down,
            checked: false,
        }
    }

    fn ids(indexes: impl IntoIterator<Item = usize>) -> Vec<String> {
        indexes.into_iter().map(|index| format!("c{index}")).collect()
    }

    #[test]
    fn the_screens_go_to_a_new_wall_or_an_open_one_with_room() {
        let walls = vec![
            Destination { number: 1, name: "Mural 1".into(), len: WALL_MAX - 2, rate: WallRate::Two },
            Destination { number: 3, name: "Mural 3".into(), len: 4, rate: WallRate::Half },
        ];
        let candidates = (0..10).map(|index| candidate(index, false)).collect();
        let mut ask = WallAsk::new(candidates, 0, None, WallRate::Five).toward(walls, Some(1));
        assert_eq!((ask.target, ask.existing), (Some(1), Some(WALL_MAX - 2)));
        assert_eq!(ask.checked(), ids(0..2));
        // The cost line counts what the open wall runs at, not the rate
        // offered for a new one.
        assert_eq!(ask.rate, WallRate::Two);
        ask.pick(Some(3));
        assert_eq!(ask.checked().len(), 8);
        assert_eq!(ask.rate, WallRate::Half);
        ask.pick(None);
        assert_eq!((ask.target, ask.existing), (None, None));
        assert_eq!(ask.checked().len(), 10);
        assert_eq!(ask.rate, WallRate::Five);
        // A wall that is not among the destinations opens a new one.
        ask.pick(Some(2));
        assert_eq!(ask.target, None);
    }

    #[test]
    fn check_all_stops_at_the_limit_and_says_so() {
        let mut ask =
            WallAsk::new((0..15).map(|index| candidate(index, false)).collect(), 0, None, WallRate::One);
        ask.uncheck_all();
        assert!(ask.checked().is_empty());
        ask.check_all();
        assert_eq!(ask.checked(), ids(0..WALL_MAX));
        assert!(ask.limited);
        assert_eq!(ask.over(), None);

        // Adding to a wall two short of the limit: only 2 more fit.
        let mut ask = WallAsk::new(
            (0..5).map(|index| candidate(index, false)).collect(),
            0,
            Some(WALL_MAX - 2),
            WallRate::One,
        );
        ask.uncheck_all();
        assert!(!ask.limited);
        ask.check_all();
        assert_eq!(ask.checked(), ids(0..2));
    }

    #[test]
    fn the_filter_narrows_by_name_host_or_tag_and_the_buttons_act_on_what_it_shows() {
        let mut ask =
            WallAsk::new((0..6).map(|index| candidate(index, false)).collect(), 0, None, WallRate::One);
        ask.filter = "balcão".into();
        assert_eq!(ask.visible(), [1, 3, 5]);
        ask.filter = " 10.0.0.4 ".into();
        assert_eq!(ask.visible(), [4]);
        ask.filter = "ESTAÇÃO 2".into();
        assert_eq!(ask.visible(), [2]);

        ask.filter = "caixa".into();
        ask.uncheck_all();
        assert_eq!(ask.checked(), ids([1, 3, 5]));
        ask.filter.clear();
        ask.uncheck_all();
        assert!(ask.checked().is_empty());
    }

    #[test]
    fn only_the_ones_up_skips_the_down_and_the_unchecked() {
        let mut candidates: Vec<_> = (0..12).map(|index| candidate(index, index % 3 == 0)).collect();
        // Never checked: neither down nor up.
        candidates[1].up = false;
        let mut ask = WallAsk::new(candidates, 0, None, WallRate::One);
        ask.check_all();
        ask.check_up();
        assert_eq!(ask.checked(), ids([2, 4, 5, 7, 8, 10, 11]));
        assert!(!ask.limited);
    }

    #[test]
    fn shift_click_sets_the_range_since_the_last_click_within_the_limit() {
        let mut ask =
            WallAsk::new((0..15).map(|index| candidate(index, false)).collect(), 0, None, WallRate::One);
        ask.uncheck_all();
        ask.candidates[2].checked = true;
        ask.clicked(2, false);
        ask.candidates[5].checked = true;
        ask.clicked(5, true);
        assert_eq!(ask.checked(), ids(2..=5));

        // Unchecking with Shift clears the range back to the last click.
        ask.candidates[3].checked = false;
        ask.clicked(3, true);
        assert_eq!(ask.checked(), ids([2]));

        // A range past the limit checks only what fits.
        ask.candidates[14].checked = true;
        ask.clicked(14, true);
        assert_eq!(ask.checked().len(), WALL_MAX);
        assert!(ask.limited);
        assert_eq!(ask.over(), None);

        // Rows hidden by the filter stay as they were.
        ask.uncheck_all();
        ask.filter = "caixa".into();
        ask.candidates[0].checked = true;
        ask.clicked(0, false);
        ask.candidates[6].checked = true;
        ask.clicked(6, true);
        assert_eq!(ask.checked(), ids([0, 2, 4, 6]));
    }

    #[test]
    fn dialog_checks_only_what_fits_and_refuses_past_the_limit() {
        let mut ask =
            WallAsk::new((0..15).map(|index| candidate(index, index == 1)).collect(), 0, None, WallRate::One);
        // Twelve fit; the one that was down comes unchecked.
        assert_eq!(ask.checked().len(), 11);
        assert!(!ask.candidates[1].checked);
        assert_eq!(ask.over(), None);
        ask.candidates[13].checked = true;
        ask.candidates[14].checked = true;
        assert_eq!(ask.over(), Some(1));

        let ask = WallAsk::new(
            (0..5).map(|index| candidate(index, false)).collect(),
            2,
            Some(WALL_MAX - 2),
            WallRate::One,
        );
        assert_eq!(ask.checked(), ["c0", "c1"]);
        assert_eq!(ask.over(), None);
    }

    fn no_prompt() -> HostKeyPrompt {
        Arc::new(|_| Box::pin(async { false }))
    }

    fn vnc_connection(id: &str) -> Connection {
        let mut connection = Connection::new();
        connection.id = id.into();
        connection.services.vnc = true;
        connection
    }

    /// A screen whose "session" is a bare socket to `address`, held open
    /// until the task stops.
    async fn hold(address: std::net::SocketAddr) {
        let _socket = tokio::net::TcpStream::connect(address).await.expect("connect");
        std::future::pending::<()>().await;
    }

    fn closed(stream: &mut std::net::TcpStream) -> bool {
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        matches!(stream.read(&mut [0; 1]), Ok(0))
    }

    #[test]
    fn leaving_the_wall_closes_every_connection() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let mut wall = WallView::new(runtime.handle().clone(), no_prompt(), WallRate::One);
        for id in ["a", "b", "c"] {
            wall.add_task(vnc_connection(id), hold(address));
        }
        let mut peers: Vec<_> = (0..3).map(|_| listener.accept().unwrap().0).collect();
        assert_eq!(wall.room(), WALL_MAX - 3);

        // Taking one screen off closes only its connection.
        wall.remove("b");
        assert_eq!(wall.len(), 2);
        drop(wall);
        assert!(peers.iter_mut().all(closed));
    }

    /// A screen the size of `width` by 1, drawn by the server or not.
    fn screen(width: u16, painted: bool) -> LastScreen {
        LastScreen {
            framebuffer: Arc::new(Mutex::new(Framebuffer::new(width, 1))),
            painted: Arc::new(AtomicBool::new(painted)),
        }
    }

    fn give(wall: &WallView, id: &str, screen: LastScreen) {
        let tile = wall.tiles.iter().find(|tile| tile.connection.id == id).unwrap();
        tile.state.lock().unwrap().keep_screen(screen);
    }

    fn widths(pictures: &[(String, Snapshot)]) -> Vec<(&str, usize)> {
        pictures.iter().map(|(id, picture)| (id.as_str(), picture.width)).collect()
    }

    #[test]
    fn closing_the_wall_keeps_the_picture_of_every_screen_that_showed_something() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let mut wall = WallView::new(runtime.handle().clone(), no_prompt(), WallRate::One);
        for id in ["drawn", "blank", "never", "lost", "off"] {
            wall.add_task(vnc_connection(id), std::future::pending());
        }
        give(&wall, "drawn", screen(4, true));
        // Connected but the server never drew: the card keeps its picture.
        give(&wall, "blank", screen(4, false));
        // Drew, then a new try that has not drawn yet: the old screen counts.
        give(&wall, "lost", screen(6, true));
        give(&wall, "lost", screen(8, false));
        give(&wall, "off", screen(2, true));

        wall.remove("off");
        assert_eq!(widths(&wall.take_pictures()), [("off", 2)]);
        assert!(wall.take_pictures().is_empty());

        let pictures = wall.close();
        assert_eq!(widths(&pictures), [("drawn", 4), ("lost", 6)]);
    }

    #[test]
    fn a_new_try_that_draws_replaces_the_old_picture_and_only_two_are_held() {
        let mut state = TileState::default();
        state.keep_screen(screen(6, true));
        state.keep_screen(screen(8, false));
        state.keep_screen(screen(10, false));
        // The unpainted try in between is dropped; the painted one stays.
        assert_eq!(state.screens.len(), 2);
        assert_eq!(state.snapshot().unwrap().width, 6);
        state.screens.last().unwrap().painted.store(true, Ordering::Relaxed);
        assert_eq!(state.snapshot().unwrap().width, 10);
    }

    const SHORT: [Duration; 3] =
        [Duration::from_millis(5), Duration::from_millis(10), Duration::from_millis(20)];

    /// Runs `keep_trying` with `attempt` and returns how many attempts it
    /// made and the state it left.
    fn tries<Fut>(attempt: impl Fn() -> Fut) -> (usize, Option<Failed>, Option<(Instant, usize)>)
    where
        Fut: Future<Output = Result<mpsc::UnboundedReceiver<Failed>, Failed>>,
    {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let state = Arc::new(Mutex::new(TileState::default()));
        let count = std::sync::atomic::AtomicUsize::new(0);
        let ctx = egui::Context::default();
        runtime.block_on(keep_trying(&Arc::downgrade(&state), &ctx, &SHORT, || {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            attempt()
        }));
        let state = state.lock().unwrap();
        (count.into_inner(), state.failed.clone(), state.next_try)
    }

    #[test]
    fn a_screen_that_does_not_answer_is_tried_a_few_times_then_waits_for_the_button() {
        let (count, failed, next_try) =
            tries(|| async { Err(Failed::new(Reason::VncNoReply, "tempo esgotado em localhost:5900")) });
        assert_eq!(count, 1 + SHORT.len(), "the first attempt and one per delay");
        assert_eq!(failed.map(|failed| failed.reason), Some(Reason::VncNoReply));
        assert_eq!(next_try, None, "no automatic try left");
    }

    #[test]
    fn a_refused_login_is_not_tried_again_by_itself() {
        for reason in [
            Reason::PasswordMissing,
            Reason::PasswordRefused,
            Reason::GroupPasswordRefused,
            Reason::SshLogin,
            Reason::HostKey,
        ] {
            let (count, failed, next_try) = tries(|| async move { Err(Failed::new(reason, "")) });
            assert_eq!((count, next_try), (1, None), "{reason:?}");
            assert_eq!(failed.map(|failed| failed.reason), Some(reason));
        }
    }

    #[test]
    fn a_server_that_drops_every_session_uses_up_the_tries() {
        let (count, failed, _) = tries(|| async {
            let (lost, receiver) = mpsc::unbounded_channel();
            lost.send(Failed::new(Reason::Closed, "")).unwrap();
            Ok(receiver)
        });
        assert_eq!(count, 1 + SHORT.len());
        assert_eq!(failed.map(|failed| failed.reason), Some(Reason::Closed));
    }

    #[test]
    fn the_cell_names_the_reason_and_where() {
        let mut connection = vnc_connection("a");
        connection.host = "192.0.2.10".into();
        connection.vnc.port = 5900;
        let text = |reason, message: &str| failure_text(&Failed::new(reason, message), &connection);
        assert!(text(Reason::VncNoReply, "x").ends_with("\n192.0.2.10:5900"));
        assert!(text(Reason::SshLogin, "x").ends_with("\n192.0.2.10"));
        let other = text(Reason::Other, &"protocol violation ".repeat(20));
        assert!(other.lines().nth(1).is_some_and(|line| line.chars().count() == 141 && line.ends_with('…')));
        let reasons = [
            Reason::VncNoReply,
            Reason::Closed,
            Reason::PasswordMissing,
            Reason::PasswordRefused,
            Reason::GroupPasswordRefused,
            Reason::SshLogin,
            Reason::HostKey,
            Reason::NoRoute,
            Reason::Other,
        ];
        let first_lines: std::collections::HashSet<_> =
            reasons.iter().map(|&reason| text(reason, "x").lines().next().unwrap().to_string()).collect();
        assert_eq!(first_lines.len(), reasons.len(), "each reason has its own words");
    }

    #[test]
    fn the_wall_never_holds_more_than_its_limit() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let ctx = egui::Context::default();
        let mut wall = WallView::new(runtime.handle().clone(), no_prompt(), WallRate::One);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        for index in 0..WALL_MAX - 2 {
            wall.add_task(vnc_connection(&format!("held{index}")), hold(listener.local_addr().unwrap()));
        }
        let mut more: Vec<_> = (0..4).map(|index| (vnc_connection(&format!("new{index}")), None)).collect();
        more.push((vnc_connection("held0"), None));
        let mut ssh_only = vnc_connection("ssh");
        ssh_only.services.vnc = false;
        more.insert(0, (ssh_only, None));
        let added = wall.add(&ctx, more, &Preferences::default());
        assert_eq!(added, 2);
        assert_eq!(wall.len(), WALL_MAX);
        assert!(!wall.contains("ssh"));
        assert!(wall.contains("new1") && !wall.contains("new2"));
        drop(wall);
        // The vault lookup of the two real screens may still be blocking.
        runtime.shutdown_background();
    }
}
