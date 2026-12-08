//! Draws a terminal tab and turns mouse and keyboard input into selection,
//! scrolling, search and bytes for the shell.

use crate::keyboard::ReleaseTap;
use alacritty_terminal::Term;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Boundary, Column, Direction, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};
use alacritty_terminal::vte::ansi::{CursorShape, NamedColor};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, EventFilter, FontFamily, FontId, Key, Modifiers, Pos2, Rect, Sense,
    Stroke, Vec2,
};

use super::links::{self, Target};
use super::{GridSize, Proxy, Shared, keys, lock, mouse, palette};
use crate::bar;
use crate::fonts::TERMINAL_FAMILY;
use crate::i18n::t;
use crate::icons::Icon;
use crate::menu;
use crate::style;

/// `.findbar`: a 24 point field with 4 above and below, and its line.
pub const FIND_BAR: f32 = 33.0;
/// Room of "12 de 340" at the right of the field.
const FIND_COUNT: f32 = 64.0;
/// Matches counted at most for "1 de N".
const MAX_COUNT: usize = 10_000;
/// Visible matches highlighted at most, so a one-letter search on a large
/// screen stays cheap.
const MAX_HIGHLIGHTS: usize = 2000;
/// Lines a wheel notch moves, as in xterm.
const WHEEL_LINES: f32 = 3.0;

/// Something for the app to do outside the terminal.
pub enum Action {
    /// Open a quick connection to a host clicked in the terminal.
    QuickConnect(Target),
    /// A saved command that asks before it runs.
    ConfirmSaved(crate::catalog::SavedCommand),
    /// "Em várias…" in the bar, from this session.
    Multi,
    /// "Editar comandos…" in the commands menu.
    EditCommands,
    /// The log of a tab stopped and is complete in this file.
    LogSaved(std::path::PathBuf),
    /// The log of a tab stopped on a write error; the text says which and
    /// why.
    LogFailed(String),
}

pub struct TermFont {
    pub id: FontId,
    pub cell: Vec2,
}

impl TermFont {
    pub fn new(ctx: &egui::Context, size: f32) -> Self {
        let id = FontId::new(size, FontFamily::Name(TERMINAL_FAMILY.into()));
        let cell = ctx.fonts_mut(|fonts| Vec2::new(fonts.glyph_width(&id, 'M'), fonts.row_height(&id)));
        Self { id, cell: cell.max(Vec2::splat(1.0)) }
    }
}

/// The grid that fits `available`, and its size in pixels for the PTY.
pub fn grid_for(available: Vec2, font: &TermFont) -> (GridSize, (u32, u32)) {
    let height = available.y;
    let cols = ((available.x / font.cell.x).floor() as usize).max(2);
    let rows = ((height / font.cell.y).floor() as usize).max(1);
    let pixels = ((cols as f32 * font.cell.x) as u32, (rows as f32 * font.cell.y) as u32);
    (GridSize { cols, rows }, pixels)
}

#[derive(Default)]
struct Search {
    query: String,
    regex: Option<RegexSearch>,
    current: Option<Match>,
    focus_field: bool,
    /// Where the current match is among all of them, and how many there
    /// are; `None` when the query has none.
    count: Option<(usize, usize)>,
}

#[derive(Default)]
pub struct TabView {
    focus_pending: bool,
    search: Option<Search>,
    /// Ctrl+Shift+V asked for the clipboard; the next paste event carries it.
    paste_pending: bool,
    wheel: f32,
    /// The button pressed over the screen and reported to the program,
    /// whose release goes to it wherever the pointer is.
    mouse_held: Option<mouse::Button>,
    /// The cell of the last reported position, so a motion inside one cell
    /// is not sent again.
    mouse_cell: Option<(usize, usize)>,
    host_menu: Option<(Target, Pos2)>,
    /// "Gravar log" in the menu, for the column, which owns the log.
    log_requested: bool,
    release_tap: ReleaseTap,
    screen: ScreenId,
}

/// Tells the screens of terminal tabs apart, so focus and scroll stay with
/// the tab and session they belong to.
#[derive(Debug, Clone, Copy)]
struct ScreenId(u64);

impl Default for ScreenId {
    fn default() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        Self(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}

impl TabView {
    pub fn focus_next_frame(&mut self) {
        self.focus_pending = true;
    }

    pub fn search_open(&self) -> bool {
        self.search.is_some()
    }

    pub fn open_search(&mut self) {
        self.search.get_or_insert_with(Search::default).focus_field = true;
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        shared: &Shared,
        font: &TermFont,
        release_key: Key,
        send: &dyn Fn(Vec<u8>),
    ) -> Option<super::Action> {
        let mut term = lock(&shared.term);
        let (cols, rows) = (term.columns(), term.screen_lines());
        let size = Vec2::new(cols as f32 * font.cell.x, rows as f32 * font.cell.y);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let id = egui::Id::unique(("terminal-screen", self.screen.0));
        let response = ui.interact(rect, id, Sense::click_and_drag());
        if std::mem::take(&mut self.focus_pending) || response.clicked() || response.drag_started() {
            response.request_focus();
        }
        let focused = response.has_focus();
        if focused {
            // Tab, arrows and Esc belong to the shell, not to egui's focus.
            let filter =
                EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
        }

        let mut action = None;
        let reporting = self.mouse(ui, &response, rect, font, &mut term, send);
        if focused {
            self.keyboard(ui, &response, &mut term, release_key, send);
        }
        let highlights =
            self.search.as_mut().map(|search| visible_matches(&term, search)).unwrap_or_default();
        let current = self.search.as_ref().and_then(|search| search.current.clone());
        let hovered_link = response
            .hover_pos()
            .and_then(|pos| cell_at(&term, rect, font, pos))
            .and_then(|(point, _)| link_at(&term, point));
        draw(ui, rect, font, &term, focused, &highlights, current.as_ref(), hovered_link.as_ref());
        if let Some((_, target)) = &hovered_link {
            let hint = match target {
                // The URI of an OSC 8 link may differ from the text shown.
                Target::Url(url) => t!("terminal-link-hint-url", url = url.as_str()),
                Target::Host { .. } => {
                    t!("terminal-link-hint-host", host = target.host_label().unwrap_or_default())
                }
            };
            response.clone().on_hover_text_at_pointer(hint);
            if ui.input(|input| input.modifiers.ctrl) {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
        }
        drop(term);

        self.host_menu_ui(ui, &mut action);
        if !reporting {
            self.context_menu(&response, shared, send);
        }
        action
    }

    /// Sends the program the presses, releases and motions it asked for;
    /// the wheel goes with the scrolling in `mouse`.
    fn report_mouse(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        rect: Rect,
        font: &TermFont,
        mode: TermMode,
        send: &dyn Fn(Vec<u8>),
    ) {
        let events = ui.input(|input| input.events.clone());
        let cell = |pos: Pos2| screen_cell(rect, font, pos);
        for event in events {
            match event {
                egui::Event::PointerButton { pos, button, pressed, modifiers } => {
                    let button = match button {
                        egui::PointerButton::Primary => mouse::Button::Left,
                        egui::PointerButton::Middle => mouse::Button::Middle,
                        egui::PointerButton::Secondary => mouse::Button::Right,
                        _ => continue,
                    };
                    let kind = if pressed {
                        // Not through a menu or dialog over the screen.
                        if !response.hovered() || !rect.contains(pos) {
                            continue;
                        }
                        self.mouse_held = Some(button);
                        mouse::Kind::Press
                    } else if self.mouse_held == Some(button) {
                        self.mouse_held = None;
                        mouse::Kind::Release
                    } else {
                        continue;
                    };
                    let (column, line) = cell(pos);
                    self.mouse_cell = Some((column, line));
                    if let Some(bytes) = mouse::report(button, kind, column, line, mods(modifiers), mode) {
                        send(bytes);
                    }
                }
                egui::Event::PointerMoved(pos) => {
                    let held = self.mouse_held.is_some();
                    let inside = held || (response.hovered() && rect.contains(pos));
                    let at = cell(pos);
                    if !inside || !mouse::reports_motion(mode, held) || self.mouse_cell == Some(at) {
                        continue;
                    }
                    self.mouse_cell = Some(at);
                    let button = self.mouse_held.unwrap_or(mouse::Button::None);
                    let modifiers = ui.input(|input| input.modifiers);
                    if let Some(bytes) =
                        mouse::report(button, mouse::Kind::Motion, at.0, at.1, mods(modifiers), mode)
                    {
                        send(bytes);
                    }
                }
                _ => {}
            }
        }
    }

    /// `termMenu` of the mockup, on the right button.
    fn context_menu(&mut self, response: &egui::Response, shared: &Shared, send: &dyn Fn(Vec<u8>)) {
        response.context_menu(|ui| {
            let selection = lock(&shared.term).selection_to_string().filter(|text| !text.is_empty());
            let copy = menu::Item::new(Icon::Copy).shortcut("Ctrl+Shift+C").enabled(selection.is_some());
            if menu::item(ui, &t!("terminal-copy"), copy).clicked()
                && let Some(text) = selection
            {
                ui.ctx().copy_text(text);
            }
            if menu::item(
                ui,
                &t!("terminal-paste"),
                menu::Item::new(Icon::Clipboard).shortcut("Ctrl+Shift+V"),
            )
            .clicked()
            {
                self.paste_pending = true;
                self.focus_pending = true;
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
            if menu::item(ui, &t!("terminal-select-all"), menu::Item::new(Icon::All)).clicked() {
                let mut term = lock(&shared.term);
                let top = Point::new(Line(-(term.grid().history_size() as i32)), Column(0));
                let bottom = Point::new(Line(term.screen_lines() as i32 - 1), Column(term.columns() - 1));
                let mut selection = Selection::new(SelectionType::Simple, top, Side::Left);
                selection.update(bottom, Side::Right);
                term.selection = Some(selection);
            }
            menu::separator(ui);
            let search = menu::Item::new(Icon::Search).shortcut("Ctrl+Shift+F");
            if menu::item(ui, &t!("terminal-search-hint"), search).clicked() {
                self.open_search();
            }
            if menu::item(ui, &t!("terminal-clear"), menu::Item::new(Icon::Trash)).clicked() {
                lock(&shared.term).grid_mut().clear_history();
                // Ctrl+L: the shell redraws its prompt on a clean screen.
                send(vec![0x0c]);
                self.focus_pending = true;
            }
            if menu::item(ui, &t!("terminal-log-start-menu"), menu::Item::new(Icon::Log)).clicked() {
                self.log_requested = true;
            }
        });
    }

    /// "Gravar log" was picked in the menu since the last call.
    pub fn take_log_request(&mut self) -> bool {
        std::mem::take(&mut self.log_requested)
    }

    /// Selection, links and scrolling with the mouse, or reports of it to
    /// the program that asked; whether it went to the program.
    fn mouse(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        rect: Rect,
        font: &TermFont,
        term: &mut Term<Proxy>,
        send: &dyn Fn(Vec<u8>),
    ) -> bool {
        // Shift keeps selection, the menu and the scrollback local, as in
        // xterm.
        let reporting = mouse::wanted(*term.mode()) && !ui.input(|input| input.modifiers.shift);
        if reporting {
            self.report_mouse(ui, response, rect, font, *term.mode(), send);
        } else {
            self.mouse_held = None;
        }
        let (pointer, ctrl) =
            (ui.input(|input| input.pointer.interact_pos()), ui.input(|input| input.modifiers.ctrl));
        let cell = pointer.and_then(|pos| cell_at(term, rect, font, pos)).filter(|_| !reporting);
        if let Some((point, side)) = cell {
            if response.drag_started_by(egui::PointerButton::Primary) && !ctrl {
                // The drag is noticed some pixels away from where the button
                // went down; the selection starts at the press.
                let origin = ui.input(|input| input.pointer.press_origin());
                let (start, start_side) =
                    origin.and_then(|pos| cell_at(term, rect, font, pos)).unwrap_or((point, side));
                let mut selection = Selection::new(SelectionType::Simple, start, start_side);
                selection.update(point, side);
                term.selection = Some(selection);
            } else if response.dragged_by(egui::PointerButton::Primary)
                && let Some(selection) = &mut term.selection
            {
                selection.update(point, side);
            }
            if response.triple_clicked() {
                term.selection = Some(Selection::new(SelectionType::Lines, point, Side::Left));
            } else if response.double_clicked() {
                let mut selection = Selection::new(SelectionType::Semantic, point, Side::Left);
                selection.update(point, Side::Right);
                term.selection = Some(selection);
            } else if response.clicked() && ctrl {
                match link_at(term, point).map(|(_, target)| target) {
                    Some(Target::Url(url)) => ui.ctx().open_url(egui::OpenUrl::new_tab(url)),
                    Some(host @ Target::Host { .. }) => {
                        self.host_menu = Some((host, pointer.unwrap_or(rect.min)));
                    }
                    None => {}
                }
            } else if response.clicked() {
                term.selection = None;
            }
        }

        if !response.hovered() {
            self.wheel = 0.0;
            return reporting;
        }
        let lines: f32 = ui.input(|input| {
            input
                .events
                .iter()
                .map(|event| match event {
                    egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta, .. } => {
                        delta.y * WHEEL_LINES
                    }
                    egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Page, delta, .. } => {
                        delta.y * term.screen_lines() as f32
                    }
                    egui::Event::MouseWheel { delta, .. } => delta.y / font.cell.y,
                    _ => 0.0,
                })
                .sum()
        });
        self.wheel += lines;
        let whole = self.wheel.trunc() as i32;
        if whole == 0 {
            return reporting;
        }
        self.wheel -= whole as f32;
        let mode = *term.mode();
        if reporting {
            // One report per line, as the arrows below send one per line.
            let button = if whole > 0 { mouse::Button::WheelUp } else { mouse::Button::WheelDown };
            let (column, line) = pointer.map_or((0, 0), |pos| screen_cell(rect, font, pos));
            let modifiers = mods(ui.input(|input| input.modifiers));
            if let Some(bytes) = mouse::report(button, mouse::Kind::Press, column, line, modifiers, mode) {
                send(bytes.repeat(whole.unsigned_abs() as usize));
            }
        } else if mode.contains(TermMode::ALT_SCREEN) && mode.contains(TermMode::ALTERNATE_SCROLL) {
            // Full-screen programs without mouse support, such as less,
            // scroll with arrow keys.
            let key = if whole > 0 { Key::ArrowUp } else { Key::ArrowDown };
            let arrow = keys::key_bytes(key, Modifiers::NONE, mode.contains(TermMode::APP_CURSOR))
                .unwrap_or_default();
            send(arrow.repeat(whole.unsigned_abs() as usize));
        } else {
            term.scroll_display(Scroll::Delta(whole));
        }
        reporting
    }

    fn keyboard(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        term: &mut Term<Proxy>,
        release_key: Key,
        send: &dyn Fn(Vec<u8>),
    ) {
        let (events, modifiers) = ui.input(|input| (input.events.clone(), input.modifiers));
        let mode = *term.mode();
        let typed = |term: &mut Term<Proxy>, bytes: Vec<u8>| {
            term.scroll_display(Scroll::Bottom);
            send(bytes);
        };
        for event in events {
            match event {
                event if self.release_tap.fires(release_key, &event) => {
                    response.surrender_focus();
                    return;
                }
                egui::Event::Key { key, pressed: true, modifiers, .. }
                    if modifiers.ctrl && modifiers.shift =>
                {
                    match key {
                        Key::F => self.open_search(),
                        Key::C => {
                            if let Some(text) = term.selection_to_string().filter(|text| !text.is_empty()) {
                                ui.ctx().copy_text(text);
                            }
                        }
                        Key::V => {
                            self.paste_pending = true;
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                        }
                        _ => {
                            if let Some(bytes) =
                                keys::key_bytes(key, modifiers, mode.contains(TermMode::APP_CURSOR))
                            {
                                typed(term, bytes);
                            }
                        }
                    }
                }
                egui::Event::Key { key: Key::PageUp, pressed: true, modifiers, .. } if modifiers.shift => {
                    term.scroll_display(Scroll::PageUp);
                }
                egui::Event::Key { key: Key::PageDown, pressed: true, modifiers, .. } if modifiers.shift => {
                    term.scroll_display(Scroll::PageDown);
                }
                egui::Event::Key { key, pressed: true, modifiers, .. } => {
                    if let Some(bytes) = keys::key_bytes(key, modifiers, mode.contains(TermMode::APP_CURSOR))
                    {
                        typed(term, bytes);
                    }
                }
                egui::Event::Text(text) | egui::Event::Ime(egui::ImeEvent::Commit(text)) => {
                    typed(term, keys::text_bytes(&text, modifiers));
                }
                // egui turns Ctrl+C, Ctrl+X and Ctrl+V into these and drops
                // the key, so the control codes are sent from here.
                egui::Event::Copy => typed(term, vec![0x03]),
                egui::Event::Cut => typed(term, vec![0x18]),
                egui::Event::Paste(text) => {
                    if std::mem::take(&mut self.paste_pending) || modifiers.shift {
                        typed(term, keys::paste_bytes(&text, mode.contains(TermMode::BRACKETED_PASTE)));
                    } else {
                        typed(term, vec![0x16]);
                    }
                }
                _ => {}
            }
        }
    }

    /// `.findbar` of the mockup in `band`, under the column bar: the
    /// field takes the room left, then "1 de 3", the arrows and close.
    pub fn search_ui(&mut self, ui: &mut egui::Ui, shared: &Shared, band: Rect) {
        let Some(search) = &mut self.search else { return };
        let theme = crate::theme::current(ui.ctx());
        ui.painter().rect_filled(band, 0.0, theme.panel.color32());
        ui.painter().hline(
            band.x_range(),
            band.bottom() - 0.5,
            Stroke::new(style::STROKE_THIN, theme.border.color32()),
        );
        let inner = band.shrink2(Vec2::new(style::SPACE_2, style::SPACE_1));
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(layout));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.x = style::SPACE_1;
        let mut close = false;
        let mut step = None;
        let tools = FIND_COUNT + 3.0 * (bar::SQUARE + style::SPACE_1);
        let field = egui::TextEdit::singleline(&mut search.query)
            .hint_text(t!("terminal-search-placeholder"))
            .font(style::proportional(style::TEXT_CAPTION))
            .desired_width((ui.available_width() - tools).max(style::FIELD_TINY));
        let field = bar::field(ui, field);
        if std::mem::take(&mut search.focus_field) {
            field.request_focus();
        }
        if field.changed() {
            search.regex = (!search.query.is_empty())
                .then(|| RegexSearch::new(&escape_regex(&search.query)).ok())
                .flatten();
            search.current = None;
            step = Some(Direction::Left);
        }
        let (enter, shift, escape) = ui.input(|input| {
            (input.key_pressed(Key::Enter), input.modifiers.shift, input.key_pressed(Key::Escape))
        });
        if field.lost_focus() && enter {
            step = Some(if shift { Direction::Left } else { Direction::Right });
            field.request_focus();
        }
        if (field.has_focus() || field.lost_focus()) && escape {
            close = true;
        }
        let count = match (&search.count, search.query.is_empty()) {
            (_, true) => String::new(),
            (Some((index, total)), false) => t!("terminal-search-count", index = index + 1, total = *total),
            (None, false) => t!("terminal-search-not-found"),
        };
        let (rect, _) = ui.allocate_exact_size(Vec2::new(FIND_COUNT, bar::SQUARE), Sense::hover());
        ui.painter().text(
            Pos2::new(rect.right(), rect.center().y),
            Align2::RIGHT_CENTER,
            count,
            FontId::monospace(style::TEXT_CAPTION),
            theme.text_weak.color32(),
        );
        if bar::button(ui, Icon::Up, None, false, &t!("terminal-search-previous")).clicked() {
            step = Some(Direction::Left);
        }
        if bar::button(ui, Icon::ArrowDown, None, false, &t!("terminal-search-next")).clicked() {
            step = Some(Direction::Right);
        }
        if bar::button(ui, Icon::X, None, false, &t!("terminal-search-close")).clicked() {
            close = true;
        }
        if let Some(direction) = step {
            let mut term = lock(&shared.term);
            search.current = search
                .regex
                .as_mut()
                .and_then(|regex| next_match(&term, regex, search.current.as_ref(), direction));
            search.count = match (&mut search.regex, &search.current) {
                (Some(regex), Some(current)) => match_position(&term, regex, current),
                _ => None,
            };
            if let Some(found) = &search.current {
                term.scroll_to_point(*found.start());
            }
        }
        if close {
            self.search = None;
            self.focus_pending = true;
        }
    }

    fn host_menu_ui(&mut self, ui: &egui::Ui, action: &mut Option<super::Action>) {
        let Some((target, pos)) = &self.host_menu else { return };
        let label = target.host_label().unwrap_or_default();
        let mut close = false;
        let area = egui::Area::new(egui::Id::unique(("terminal-host-menu", self.screen.0)))
            .order(egui::Order::Foreground)
            .fixed_pos(*pos)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(menu::MIN_WIDTH);
                    menu::head(ui, None, &label);
                    let quick = t!("terminal-quick-connect", host = label.as_str());
                    if menu::item(ui, &quick, menu::Item::new(Icon::Zap)).clicked() {
                        *action = Some(super::Action::QuickConnect(target.clone()));
                        close = true;
                    }
                    if menu::item(ui, &t!("terminal-copy"), menu::Item::new(Icon::Copy)).clicked() {
                        ui.ctx().copy_text(label.clone());
                        close = true;
                    }
                });
            });
        let clicked_elsewhere = ui.input(|input| input.pointer.any_pressed())
            && !area.response.contains_pointer()
            && !ui.input(|input| input.modifiers.ctrl);
        if close || clicked_elsewhere || ui.input(|input| input.key_pressed(Key::Escape)) {
            self.host_menu = None;
        }
    }
}

/// The cell under `pos` and which half of it, in grid coordinates.
fn cell_at(term: &Term<Proxy>, rect: Rect, font: &TermFont, pos: Pos2) -> Option<(Point, Side)> {
    if !rect.contains(pos) {
        return None;
    }
    let x = (pos.x - rect.left()) / font.cell.x;
    let row = ((pos.y - rect.top()) / font.cell.y) as i32;
    let column = (x as usize).min(term.columns() - 1);
    let line = row.min(term.screen_lines() as i32 - 1) - term.grid().display_offset() as i32;
    let side = if x.fract() < 0.5 { Side::Left } else { Side::Right };
    Some((Point::new(Line(line), Column(column)), side))
}

/// The 0-based column and line of the screen under `pos`, held to its
/// edges for a drag that leaves it.
fn screen_cell(rect: Rect, font: &TermFont, pos: Pos2) -> (usize, usize) {
    let columns = (rect.width() / font.cell.x).round().max(1.0) as usize;
    let lines = (rect.height() / font.cell.y).round().max(1.0) as usize;
    let column = ((pos.x - rect.left()) / font.cell.x).max(0.0) as usize;
    let line = ((pos.y - rect.top()) / font.cell.y).max(0.0) as usize;
    (column.min(columns - 1), line.min(lines - 1))
}

fn mods(modifiers: Modifiers) -> mouse::Mods {
    mouse::Mods { ctrl: modifiers.ctrl, alt: modifiers.alt }
}

/// The link or host under `point`, with the cells it covers.
fn link_at(term: &Term<Proxy>, point: Point) -> Option<(std::ops::RangeInclusive<Point>, Target)> {
    let row = &term.grid()[point.line];
    let cols = term.columns();
    // An OSC 8 hyperlink covers the cells that carry the same one. One of
    // another scheme is not a link; its text may still hold one.
    if let Some(link) = row[point.column].hyperlink()
        && let Some(target) = links::hyperlink(link.uri())
    {
        let same = |column: usize| row[Column(column)].hyperlink().is_some_and(|other| other == link);
        let start = (0..=point.column.0).rev().take_while(|&column| same(column)).last()?;
        let end = (point.column.0..cols).take_while(|&column| same(column)).last()?;
        let range = Point::new(point.line, Column(start))..=Point::new(point.line, Column(end));
        return Some((range, target));
    }
    let mut text = String::new();
    let mut columns = Vec::new();
    for column in 0..cols {
        let cell = &row[Column(column)];
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        text.push(cell.c);
        columns.push(column);
    }
    let index = columns.iter().position(|&column| column >= point.column.0)?;
    let found = links::find(&text).into_iter().find(|found| found.chars.contains(&index))?;
    let start = columns[found.chars.start];
    let end = columns[found.chars.end - 1];
    Some((Point::new(point.line, Column(start))..=Point::new(point.line, Column(end)), found.target))
}

/// Matches on the visible screen.
fn visible_matches(term: &Term<Proxy>, search: &mut Search) -> Vec<Match> {
    let Some(regex) = &mut search.regex else { return Vec::new() };
    let offset = term.grid().display_offset() as i32;
    let start = Point::new(Line(-offset), Column(0));
    let end = Point::new(Line(term.screen_lines() as i32 - 1 - offset), Column(term.columns() - 1));
    RegexIter::new(start, end, Direction::Right, term, regex).take(MAX_HIGHLIGHTS).collect()
}

/// The place of `current` among the matches of the whole history, the
/// first `MAX_COUNT` of them, and how many there are.
fn match_position(term: &Term<Proxy>, regex: &mut RegexSearch, current: &Match) -> Option<(usize, usize)> {
    let top = Point::new(Line(-(term.grid().history_size() as i32)), Column(0));
    let bottom = Point::new(Line(term.screen_lines() as i32 - 1), Column(term.columns() - 1));
    let matches: Vec<Match> =
        RegexIter::new(top, bottom, Direction::Right, term, regex).take(MAX_COUNT).collect();
    let index = matches.iter().position(|found| found.start() == current.start())?;
    Some((index, matches.len()))
}

/// The match before (`Left`, older output) or after `current`; from the
/// bottom of the screen when there is none yet.
fn next_match(
    term: &Term<Proxy>,
    regex: &mut RegexSearch,
    current: Option<&Match>,
    direction: Direction,
) -> Option<Match> {
    let origin = match (current, direction) {
        (Some(found), Direction::Left) => found.start().sub(term, Boundary::None, 1),
        (Some(found), Direction::Right) => found.end().add(term, Boundary::None, 1),
        (None, _) => {
            let offset = term.grid().display_offset() as i32;
            Point::new(Line(term.screen_lines() as i32 - 1 - offset), Column(term.columns() - 1))
        }
    };
    let side = if direction == Direction::Left { Side::Right } else { Side::Left };
    term.search_next(regex, origin, direction, side, None)
}

/// Searches `query` as typed, not as a regular expression.
fn escape_regex(query: &str) -> String {
    let mut escaped = String::with_capacity(query.len());
    for c in query.chars() {
        if "\\.+*?()|[]{}^$#&-~".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

#[allow(clippy::too_many_arguments)]
fn draw(
    ui: &egui::Ui,
    rect: Rect,
    font: &TermFont,
    term: &Term<Proxy>,
    focused: bool,
    highlights: &[Match],
    current: Option<&Match>,
    hovered_link: Option<&(std::ops::RangeInclusive<Point>, Target)>,
) {
    let painter = ui.painter_at(rect);
    let content = term.renderable_content();
    let colors = content.colors;
    let theme = palette::current();
    let default_bg = palette::to_color32(theme.lookup(colors, NamedColor::Background as usize));
    painter.rect_filled(rect, 0.0, default_bg);
    let offset = content.display_offset as i32;
    let cell_rect = |point: Point, width: usize| {
        let row = point.line.0 + offset;
        let min = rect.min + Vec2::new(point.column.0 as f32 * font.cell.x, row as f32 * font.cell.y);
        Rect::from_min_size(min, Vec2::new(font.cell.x * width as f32, font.cell.y))
    };
    let selection = content.selection;
    let cursor = content.cursor;

    let mut cells = Vec::with_capacity(term.columns() * term.screen_lines());
    let mut under_cursor = None;
    for indexed in content.display_iter {
        let point = indexed.point;
        let cell = indexed.cell;
        if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let width = if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
        let mark = if current.is_some_and(|found| found.contains(&point)) {
            Mark::Current
        } else if highlights.iter().any(|found| found.contains(&point)) {
            Mark::Match
        } else if selection.is_some_and(|range| range.contains(point)) {
            Mark::Selected
        } else {
            Mark::None
        };
        let (fg, bg) = cell_colors(&theme, colors, cell, mark);
        let area = cell_rect(point, width);
        if point == cursor.point {
            under_cursor = Some((cell.c, bg, area));
        }
        cells.push(DrawnCell { area, c: cell.c, fg, bg, flags: cell.flags });
    }

    // Backgrounds first, merged into runs of one color along a row.
    let mut background: Option<(Rect, Color32)> = None;
    for cell in &cells {
        match &mut background {
            Some((run, color))
                if *color == cell.bg && run.max.x == cell.area.min.x && run.min.y == cell.area.min.y =>
            {
                run.max.x = cell.area.max.x;
            }
            _ => {
                if let Some((run, color)) = background.replace((cell.area, cell.bg))
                    && color != default_bg
                {
                    painter.rect_filled(run, 0.0, color);
                }
            }
        }
    }
    if let Some((run, color)) = background
        && color != default_bg
    {
        painter.rect_filled(run, 0.0, color);
    }

    let mut run = TextRun::default();
    for cell in &cells {
        let bold = cell.flags.contains(Flags::BOLD);
        let ascii = cell.c.is_ascii_graphic();
        if !ascii || run.style != Some((cell.fg, bold)) || run.end != cell.area.min {
            run.flush(&painter, font);
        }
        if ascii {
            if run.text.is_empty() {
                run.start = cell.area.min;
                run.style = Some((cell.fg, bold));
            }
            run.text.push(cell.c);
            run.end = cell.area.right_top();
        } else if !cell.c.is_whitespace() {
            draw_glyph(&painter, font, cell.area, cell.c, cell.fg, bold);
        }
        decorate(&painter, cell.area, cell.flags, cell.fg);
    }
    run.flush(&painter, font);

    if let Some((range, _)) = hovered_link {
        let (start, end) = (cell_rect(*range.start(), 1), cell_rect(*range.end(), 1));
        let y = start.bottom() - 1.0;
        painter.hline(start.left()..=end.right(), y, Stroke::new(1.0, palette::to_color32(theme.foreground)));
    }

    let cursor_color = palette::to_color32(theme.lookup(colors, NamedColor::Cursor as usize));
    if let Some((c, bg, area)) = under_cursor {
        let shape = if focused { cursor.shape } else { CursorShape::HollowBlock };
        match shape {
            CursorShape::Block => {
                painter.rect_filled(area, 0.0, cursor_color);
                if !c.is_whitespace() {
                    draw_glyph(&painter, font, area, c, bg, false);
                }
            }
            CursorShape::Underline => {
                painter.rect_filled(
                    Rect::from_min_max(area.left_bottom() - Vec2::new(0.0, 2.0), area.max),
                    0.0,
                    cursor_color,
                );
            }
            CursorShape::Beam => {
                painter.rect_filled(
                    Rect::from_min_size(area.min, Vec2::new(2.0, area.height())),
                    0.0,
                    cursor_color,
                );
            }
            CursorShape::HollowBlock => {
                painter.rect_stroke(
                    area.shrink(0.5),
                    0.0,
                    Stroke::new(1.0, cursor_color),
                    egui::StrokeKind::Inside,
                );
            }
            CursorShape::Hidden => {}
        }
    }
}

/// What paints over the colors a cell asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    None,
    Current,
    Match,
    Selected,
}

/// The text and background colors of `cell`, with the text pushed to a
/// readable contrast: hidden text keeps the background color.
fn cell_colors(
    theme: &palette::TerminalColors,
    colors: &Colors,
    cell: &Cell,
    mark: Mark,
) -> (Color32, Color32) {
    let mut fg = theme.resolve(colors, cell.fg, cell.flags);
    let mut bg = theme.resolve(colors, cell.bg, cell.flags - Flags::BOLD - Flags::DIM);
    if cell.flags.contains(Flags::INVERSE) {
        std::mem::swap(&mut fg, &mut bg);
    }
    if cell.flags.contains(Flags::HIDDEN) {
        fg = bg;
    }
    match mark {
        Mark::Current => (bg, fg) = (palette::CURRENT_MATCH, palette::CURRENT_MATCH_TEXT),
        Mark::Match => bg = palette::MATCH,
        Mark::Selected => bg = theme.selection,
        Mark::None => {}
    }
    if !cell.flags.contains(Flags::HIDDEN) {
        fg = palette::readable(fg, bg);
    }
    (fg, bg)
}

struct DrawnCell {
    area: Rect,
    c: char,
    fg: Color32,
    bg: Color32,
    flags: Flags,
}

/// Consecutive ASCII cells with the same style, drawn as one string: a
/// monospace font keeps them on the grid.
#[derive(Default)]
struct TextRun {
    text: String,
    start: Pos2,
    end: Pos2,
    style: Option<(Color32, bool)>,
}

impl TextRun {
    fn flush(&mut self, painter: &egui::Painter, font: &TermFont) {
        if let Some((color, bold)) = self.style.take()
            && !self.text.is_empty()
        {
            painter.text(self.start, Align2::LEFT_TOP, &self.text, font.id.clone(), color);
            if bold {
                painter.text(
                    self.start + Vec2::new(0.6, 0.0),
                    Align2::LEFT_TOP,
                    &self.text,
                    font.id.clone(),
                    color,
                );
            }
        }
        self.text.clear();
    }
}

/// A character outside ASCII, centered in its cells so a glyph of another
/// width does not push the rest of the line.
fn draw_glyph(painter: &egui::Painter, font: &TermFont, area: Rect, c: char, color: Color32, bold: bool) {
    let mut buffer = [0u8; 4];
    let text: &str = c.encode_utf8(&mut buffer);
    painter.text(area.center_top(), Align2::CENTER_TOP, text, font.id.clone(), color);
    if bold {
        painter.text(
            area.center_top() + Vec2::new(0.6, 0.0),
            Align2::CENTER_TOP,
            text,
            font.id.clone(),
            color,
        );
    }
}

fn decorate(painter: &egui::Painter, area: Rect, flags: Flags, color: Color32) {
    let stroke = Stroke::new(1.0, color);
    if flags.intersects(Flags::ALL_UNDERLINES) {
        painter.hline(area.x_range(), area.bottom() - 1.5, stroke);
    }
    if flags.contains(Flags::DOUBLE_UNDERLINE) {
        painter.hline(area.x_range(), area.bottom() - 3.5, stroke);
    }
    if flags.contains(Flags::STRIKEOUT) {
        painter.hline(area.x_range(), area.center().y, stroke);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen of 40 by 3 that has been sent `output`.
    fn screen(output: &[u8]) -> Term<Proxy> {
        use alacritty_terminal::vte::ansi::Processor;
        let (commands, _) = tokio::sync::mpsc::unbounded_channel();
        let proxy = Proxy { commands: commands.downgrade(), title: Default::default() };
        let size = GridSize { cols: 40, rows: 3 };
        let mut term = Term::new(alacritty_terminal::term::Config::default(), &size, proxy);
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new().advance(&mut term, output);
        term
    }

    #[test]
    fn osc8_links_open_only_web_schemes() {
        let at = |column| Point::new(Line(0), Column(column));
        let term = screen(b"\x1b]8;;https://example.com/a\x1b\\site\x1b]8;;\x1b\\");
        let (range, target) = link_at(&term, at(1)).expect("an https hyperlink");
        assert_eq!((range, target), (at(0)..=at(3), Target::Url("https://example.com/a".into())));
        // The text says one thing, the hidden URI opens a local file.
        let term = screen(b"\x1b]8;;file:///etc/passwd\x1b\\notes\x1b]8;;\x1b\\");
        assert_eq!(link_at(&term, at(1)), None);
    }

    #[test]
    fn unreadable_cells_are_drawn_with_contrast() {
        use alacritty_terminal::vte::ansi::{Color, Rgb};
        let theme = crate::theme::TerminalTheme::builtin()[0].colors();
        let colors = Colors::default();
        // `ls` on a folder open to all: blue on green.
        let mut cell = Cell {
            fg: Color::Spec(Rgb { r: 0x00, g: 0x37, b: 0xda }),
            bg: Color::Spec(Rgb { r: 0x13, g: 0xa1, b: 0x0e }),
            ..Cell::default()
        };
        let (blue, green) = (Color32::from_rgb(0x00, 0x37, 0xda), Color32::from_rgb(0x13, 0xa1, 0x0e));
        assert_eq!(cell_colors(&theme, &colors, &cell, Mark::None), (palette::readable(blue, green), green));
        assert_ne!(palette::readable(blue, green), blue);
        // Hidden text stays invisible.
        cell.flags = Flags::HIDDEN;
        assert_eq!(cell_colors(&theme, &colors, &cell, Mark::None), (green, green));
    }

    #[test]
    fn mouse_reports_name_the_cell_and_stay_on_the_screen() {
        let font = TermFont { id: FontId::monospace(10.0), cell: Vec2::new(8.0, 16.0) };
        let rect = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(80.0, 48.0));
        assert_eq!(screen_cell(rect, &font, Pos2::new(100.0, 50.0)), (0, 0));
        assert_eq!(screen_cell(rect, &font, Pos2::new(125.0, 83.0)), (3, 2));
        // A drag that leaves the screen reports its edges.
        assert_eq!(screen_cell(rect, &font, Pos2::new(20.0, 10.0)), (0, 0));
        assert_eq!(screen_cell(rect, &font, Pos2::new(400.0, 400.0)), (9, 2));
    }

    #[test]
    fn mouse_mode_turns_off_local_selection_and_the_screen_scroll() {
        // htop asks for 1000 and 1006; less asks for neither.
        let htop = screen(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h");
        assert!(mouse::wanted(*htop.mode()));
        assert!(!mouse::wanted(*screen(b"\x1b[?1049h").mode()));
        let report = mouse::report(
            mouse::Button::WheelUp,
            mouse::Kind::Press,
            0,
            0,
            mods(Modifiers::NONE),
            *htop.mode(),
        );
        assert_eq!(report.as_deref(), Some(b"\x1b[<64;1;1M".as_slice()));
    }

    #[test]
    fn search_text_is_literal() {
        assert_eq!(escape_regex("192.0.2.10"), r"192\.0\.2\.10");
        assert_eq!(escape_regex("a+b (c)"), r"a\+b \(c\)");
    }
}
