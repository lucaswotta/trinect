//! Start screen: groups on the left (a rail of icons with `Ctrl+B`), one
//! field that searches and connects, and the connections in sections per
//! group as a Grid of their last screens or as a List. Returns what the user asked for; the app does it.

use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, vec2,
};

use crate::catalog::{Catalog, Connection, FOLDER_SEPARATOR};
use crate::catalog_list::{self, Filter, QuickTarget, Sort, SortKey};
use crate::components;
use crate::i18n::t;
use crate::icons::{self, Icon};
use crate::port_check::{self, CheckState, CheckView};
use crate::shortcuts::{self, Action};
use crate::snapshot::Gallery;
use crate::style;
use crate::theme::{self, AppTheme};

mod brand;
pub mod controls;
mod dialogs;
mod grid;

use controls::{Mark, btn, icon_btn, menu_head, menu_hint, menu_item, menu_separator, menu_start};

pub enum CatalogAction {
    Open(String),
    /// "Abrir só a tela" and "Abrir só o terminal": the session shows only
    /// these services of the connection.
    OpenOnly(String, crate::catalog::Services),
    OpenMany(Vec<String>),
    QuickConnect(QuickTarget),
    New,
    Edit(String),
    Duplicate(String),
    /// Asks first; undoable.
    Delete(Vec<String>),
    Move(Vec<String>, String),
    MoveGroup(String, String),
    RenameGroup(String, String),
    NewFolder(String),
    /// Deletes the group; its connections go to the second group, empty
    /// for none.
    DeleteFolder(String, String),
    Favorite(Vec<String>, bool),
    GroupColor(String, Option<[u8; 3]>),
    /// "Abrir em Só ver" of this group, on or off.
    GroupViewOnly(String, bool),
    /// "Credenciais padrão do grupo…" of this group.
    GroupCredential(String),
    /// "Publicar para a equipe" of a group of this person.
    Publish(String),
    /// "Usar credenciais do grupo" of the picked connections.
    InheritCredentials(Vec<String>),
    Undo,
    Import,
    ImportFrom(crate::import::Source),
    /// The window that lists the hosts of `~/.ssh/config`.
    ImportSsh,
    Bulk,
    Export,
    Settings,
    /// Tests the ports of every connection.
    CheckAll,
    /// Tests the ports of the connections in this group and its subgroups.
    CheckGroup(String),
    /// Tests the ports and takes a picture of each VNC screen that
    /// answers: of the group, or of every connection with `None`.
    CheckScreens(Option<String>),
    /// The same for one connection.
    CheckScreen(String),
    /// Open the picked connections in the wall.
    Wall(Vec<String>),
    /// "Executar em várias" with the SSH connections of a group.
    /// "Executar em várias" on a group, or on the whole catalog.
    Multi(Option<String>),
    CancelCheck,
    /// Sync the team catalog with this id now.
    SyncTeam(String),
    /// A drop a team catalog refused, with the reason to show.
    Denied(String),
    /// "Copiar para o meu catálogo" of a team connection.
    CopyToMine(String),
    /// Puts the host on the clipboard and says so.
    CopyHost(String),
    /// Says where the catalog file is kept.
    CatalogLocation,
    /// Adds the second list of tags to the connections and takes the
    /// third from them.
    Tags(Vec<String>, Vec<String>, Vec<String>),
}

/// What the State column says of a connection: the state of its open
/// tab, or else the one of the port check. `Closed` is not checked yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RowState {
    #[default]
    Closed,
    Connected,
    Connecting,
    Failed,
    Checking,
    Up,
    SshOnly,
    Down,
}

impl RowState {
    /// Order of the State column: open sessions first, then up, SSH only
    /// and down, as `sortRank` of the mockup.
    pub fn rank(self) -> u8 {
        match self {
            RowState::Connected => 0,
            RowState::Connecting => 1,
            RowState::Failed => 2,
            RowState::Up => 3,
            RowState::SshOnly => 4,
            RowState::Down => 5,
            RowState::Checking | RowState::Closed => 9,
        }
    }

    pub fn is_session(self) -> bool {
        matches!(self, RowState::Connected | RowState::Connecting | RowState::Failed)
    }

    fn of_check(state: Option<CheckState>) -> Self {
        match state {
            Some(CheckState::Up) => RowState::Up,
            Some(CheckState::SshOnly) => RowState::SshOnly,
            Some(CheckState::Down) => RowState::Down,
            None => RowState::Closed,
        }
    }
}

/// The state filter of the toolbar; it reads the last check, so a check
/// in progress changes neither the filter nor the order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StateFilter {
    #[default]
    All,
    Up,
    SshOnly,
    Down,
    Unchecked,
}

impl StateFilter {
    const ALL: [StateFilter; 5] =
        [StateFilter::All, StateFilter::Up, StateFilter::SshOnly, StateFilter::Down, StateFilter::Unchecked];

    fn admits(self, state: Option<CheckState>) -> bool {
        match self {
            StateFilter::All => true,
            StateFilter::Up => state == Some(CheckState::Up),
            StateFilter::SshOnly => state == Some(CheckState::SshOnly),
            StateFilter::Down => state == Some(CheckState::Down),
            StateFilter::Unchecked => state.is_none(),
        }
    }

    fn row_state(self) -> RowState {
        match self {
            StateFilter::All => RowState::Closed,
            StateFilter::Up => RowState::Up,
            StateFilter::SshOnly => RowState::SshOnly,
            StateFilter::Down => RowState::Down,
            StateFilter::Unchecked => RowState::Closed,
        }
    }

    fn short(self) -> String {
        match self {
            StateFilter::All => t!("catalog-state-all-short"),
            StateFilter::Up => t!("catalog-state-up-short"),
            StateFilter::SshOnly => t!("catalog-state-ssh-short"),
            StateFilter::Down => t!("catalog-state-down-short"),
            StateFilter::Unchecked => t!("catalog-state-unchecked-short"),
        }
    }
}

/// What is being dragged: connections or a group.
#[derive(Debug, Clone)]
enum Payload {
    Connections(Vec<String>),
    Group(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Column {
    Pick,
    Star,
    Name,
    Host,
    Group,
    State,
    Tags,
    Services,
    LastUsed,
    /// The "Abrir" button of the row.
    Open,
}

/// How the catalog shows the connections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Home {
    #[default]
    Grid,
    List,
}

#[derive(Default)]
pub struct CatalogView {
    pub home: Home,
    /// The port check of this frame, set by the app before `show`.
    pub checks: CheckView,
    /// The search shortcut was pressed in a session window: the search
    /// takes the focus once the catalog shows.
    pub find_next: bool,
    /// Opening more connections at once asks first, from the preferences;
    /// 0 never asks.
    pub open_many_ask_above: usize,
    pub state_filter: StateFilter,
    /// Where each tile was drawn last frame, in the order the keys walk.
    tile_rects: Vec<(String, Rect)>,
    pub query: String,
    pub filter: Filter,
    sort: Option<Sort>,
    /// The row with the keyboard cursor.
    pub selected: Option<String>,
    /// The rows picked; one click picks one, `Ctrl` and `Shift` add.
    picked: BTreeSet<String>,
    /// What is typed in the search of the open "Move to group" list.
    move_query: String,
    anchor: Option<String>,
    /// The "Connect to …" row has the cursor.
    quick_selected: bool,
    /// The groups sidebar is a rail of icons.
    pub rail: bool,
    /// The group being renamed in the sidebar, with the text typed and
    /// whether the field already took the focus with its text selected.
    renaming: Option<(String, String, bool)>,
    /// The parent of the new group being typed, its text and whether the
    /// field already took the focus.
    new_folder: Option<(String, String, bool)>,
    collapsed: BTreeSet<String>,
    /// Groups closed in the sidebar tree, which hides their subgroups.
    tree_closed: BTreeSet<String>,
    /// The groups the tree shows this frame, in order, for the arrow keys.
    tree_visible: Vec<String>,
    /// The group row the arrow keys moved to, focused when drawn.
    tree_focus: Option<String>,
    scroll_to_cursor: bool,
    last_query: String,
    /// A menu was open when the frame began: its Esc is not the catalog's.
    menu_was_open: bool,
    /// The team being synced, set by the app before `show`.
    pub team_syncing: Option<String>,
    /// The window open over the catalog, and for how many frames it still
    /// asks for the focus: a modal is laid out unseen before it is drawn.
    dialog: Option<dialogs::Dialog>,
    dialog_focus: u8,
}

/// `.collapsed` sidebar of the mockup.
const RAIL: f32 = 52.0;
/// `.brand`, level with the tab bar.
const BRAND_HEIGHT: f32 = 36.0;
/// `.toolbar` and the least height of `.subbar`.
const TOOLBAR_HEIGHT: f32 = 44.0;
const SUBBAR_HEIGHT: f32 = 40.0;
/// Below this the search gives its room to the buttons, which lose their labels.
const SEARCH_COMPACT: f32 = 240.0;
/// `.batchbar`.
const BATCH_HEIGHT: f32 = 44.0;
/// The file "Importar do ~/.ssh/config…" reads, as the empty catalog names it.
const SSH_CONFIG: &str = "~/.ssh/config";
/// Space between two rows of the list.
const ROW_GAP: f32 = 1.0;
const SECTION_HEIGHT: f32 = 32.0;
/// Size of the "GROUPS" title over the groups.
const SECTION_TITLE: f32 = 11.0;
const SWATCH: f32 = 10.0;
/// `.state-filter` of the mockup, and its width in a compact toolbar.
const STATE_FILTER_WIDTH: f32 = 176.0;
const STATE_FILTER_COMPACT: f32 = 128.0;
/// Each tree level steps in by this, as `.folder-row` of the mockup.
const TREE_STEP: f32 = 16.0;
/// Room of the open and close arrow before a group's color square.
const CHEVRON_SLOT: f32 = 20.0;
/// Space between the parts of a tree row, the `gap` of `.folder-row`.
const TREE_GAP: f32 = 6.0;

impl CatalogView {
    /// The group a new connection goes to.
    pub fn current_folder(&self) -> String {
        match &self.filter {
            Filter::Group(folder) => folder.clone(),
            _ => String::new(),
        }
    }

    pub fn shown<'a>(&self, catalog: &'a Catalog) -> Vec<&'a Connection> {
        let mut shown = catalog_list::visible(catalog, &self.filter, &self.query, self.sort, |_| 0);
        shown.retain(|connection| self.state_filter.admits(self.checks.state(&connection.id)));
        shown
    }

    /// `ids` in the order the list shows them: the rows on screen first,
    /// then the rest as the full catalog would list them with the same
    /// column sort, so a group picked from another filter keeps its sections.
    pub fn list_order(&self, catalog: &Catalog, ids: &[String]) -> Vec<String> {
        let everything = catalog_list::visible(catalog, &Filter::All, "", self.sort, |_| 0);
        let mut ordered: Vec<String> = Vec::with_capacity(ids.len());
        for connection in self.shown(catalog).into_iter().chain(everything) {
            if ids.contains(&connection.id) && !ordered.contains(&connection.id) {
                ordered.push(connection.id.clone());
            }
        }
        ordered
    }

    /// Picks only `id`, as after saving or duplicating it.
    pub fn select(&mut self, id: String) {
        self.picked = BTreeSet::from([id.clone()]);
        self.anchor = Some(id.clone());
        self.selected = Some(id);
        self.scroll_to_cursor = true;
    }

    /// Keys that work here, for the right of the status bar, as
    /// `updateStatus` of the mockup.
    pub fn hint(&self, keys: &shortcuts::Shortcuts) -> String {
        if self.quick_selected {
            return t!("catalog-hint-quick");
        }
        let one = self.picked.len() == 1;
        let mut hints = Vec::new();
        if self.picked.len() > 1 {
            hints.push(t!("catalog-hint-many"));
        } else if !self.query.trim().is_empty() {
            if one {
                hints.push(t!("catalog-hint-open"));
            }
            hints.push(t!("catalog-hint-search"));
        } else {
            if one {
                hints.push(t!("catalog-hint-open"));
                hints.push(t!("catalog-hint-edit", key = keys.text(Action::Edit)));
            }
            hints.push(t!("catalog-hint-find", key = keys.text(Action::Search)));
        }
        hints.push(t!("catalog-hint-help", key = crate::shortcuts_view::KEY.name()));
        hints.join(" \u{b7} ")
    }

    /// The left of the status bar when the catalog has something to say
    /// about the selection or the search; `None` leaves the totals.
    pub fn status(&self, catalog: &Catalog) -> Option<String> {
        if self.picked.len() > 1 {
            return Some(t!("catalog-status-picked", count = self.picked.len()));
        }
        if self.picked.len() == 1
            && let Some(connection) = catalog.connections.iter().find(|c| self.picked.contains(&c.id))
        {
            return Some(t!(
                "catalog-status-one",
                name = connection.name.as_str(),
                host = user_host(connection),
                last = last_used(connection.last_used)
            ));
        }
        let query = self.query.trim();
        (!query.is_empty()).then(|| {
            t!(
                "catalog-status-found",
                shown = self.shown(catalog).len(),
                total = catalog.connections.len(),
                query = query
            )
        })
    }

    /// `keyboard` is false while a dialog is open over the screen;
    /// `tab_bar` draws the tabs over the toolbar, right of the groups.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        gallery: &mut Gallery,
        state: &dyn Fn(&str) -> RowState,
        keyboard: bool,
        tab_bar: impl FnOnce(&mut egui::Ui),
    ) -> Option<CatalogAction> {
        let theme = theme::current(ui.ctx());
        let color_of = group_colors(ui, catalog);
        let mut action = None;
        self.menu_was_open = egui::Popup::is_any_open(ui.ctx());
        if let Filter::Group(folder) = &self.filter
            && !catalog.folders.contains(folder)
        {
            self.filter = Filter::All;
        }

        // Fixed, as the sidebar of the mockup: 232 open and 52 as a rail.
        egui::Panel::left("catalog-groups")
            .frame(egui::Frame::NONE.fill(theme.panel.color32()))
            .resizable(false)
            .exact_size(if self.rail { RAIL } else { style::FOLDERS_PANEL })
            .show(ui, |ui| {
                if self.rail {
                    self.rail_ui(ui, &mut action);
                } else {
                    self.sidebar_ui(ui, catalog, &color_of, &mut action);
                }
            });

        egui::Panel::top("tab-bar")
            .exact_size(style::TAB_BAR_HEIGHT)
            .resizable(false)
            .frame(egui::Frame::NONE.fill(theme.panel.color32()))
            .show(ui, tab_bar);

        let checks = self.checks.clone();
        let session = state;
        // The session of an open tab wins; without one, the check running
        // now, or else the last result.
        let state = |id: &str| match session(id) {
            open if open.is_session() => open,
            _ if checks.running.contains(id) => RowState::Checking,
            _ => RowState::of_check(checks.state(id)),
        };
        let state_rank = |connection: &Connection| match session(&connection.id) {
            open if open.is_session() => open.rank(),
            _ => RowState::of_check(checks.state(&connection.id)).rank(),
        };
        let mut visible = catalog_list::visible(catalog, &self.filter, &self.query, self.sort, state_rank);
        visible.retain(|connection| self.state_filter.admits(checks.state(&connection.id)));
        let quick = catalog_list::quick_target(&self.query, catalog, visible.len());
        if self.query != self.last_query {
            self.last_query = self.query.clone();
            self.quick_selected = quick.is_some();
        }
        if quick.is_none() {
            self.quick_selected = false;
        }
        self.picked.retain(|id| visible.iter().any(|connection| connection.id == *id));
        if !self.quick_selected
            && !visible.iter().any(|connection| Some(&connection.id) == self.selected.as_ref())
        {
            self.selected = visible.first().map(|connection| connection.id.clone());
        }

        let mut search_id = None;
        let side_margin = egui::Margin::symmetric(style::SPACE_4 as i8, 0);
        egui::Panel::top("catalog-toolbar")
            .exact_size(TOOLBAR_HEIGHT)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(theme.background.color32()).inner_margin(side_margin))
            .show(ui, |ui| {
                let line = ui.max_rect().bottom() - style::STROKE_THIN / 2.0;
                let across = ui.max_rect().expand2(vec2(style::SPACE_4, 0.0)).x_range();
                ui.painter().hline(across, line, Stroke::new(style::STROKE_THIN, theme.border.color32()));
                search_id = Some(self.toolbar_ui(ui, catalog, &mut action));
            });
        egui::Panel::top("catalog-subbar")
            .exact_size(SUBBAR_HEIGHT)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(theme.background.color32()).inner_margin(egui::Margin {
                left: style::SPACE_4 as i8,
                right: style::SPACE_4 as i8,
                top: style::SPACE_3 as i8,
                bottom: style::SPACE_1 as i8,
            }))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    self.crumb_ui(ui, catalog, &theme, &color_of, visible.len());
                    self.terms_ui(ui, &theme);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        check_progress_ui(ui, &theme, &checks, &mut action);
                    });
                });
            });

        let mut order = Vec::new();
        let mut body = Rect::NOTHING;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme.background.color32()).inner_margin(side_margin))
            .show(ui, |ui| {
                body = ui.max_rect();
                if let Some(target) = &quick {
                    self.quick_row_ui(ui, &theme, target, &mut action);
                }
                if visible.is_empty() {
                    self.empty_ui(ui, catalog, quick.is_some(), &mut action);
                    return;
                }
                if self.home == Home::Grid {
                    order =
                        self.grid_ui(ui, catalog, gallery, &theme, &visible, &state, &color_of, &mut action);
                    return;
                }
                let flat = self.filter.is_flat();
                let columns = columns(ui.available_width(), flat);
                self.header_ui(ui, &theme, &columns, &visible);
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if flat {
                        ui.add_space(style::SPACE_1);
                    }
                    let mut section: Option<&str> = None;
                    for connection in &visible {
                        if !flat && section != Some(connection.folder.as_str()) {
                            section = Some(&connection.folder);
                            let count = visible.iter().filter(|c| c.folder == connection.folder).count();
                            self.section_ui(
                                ui,
                                catalog,
                                &theme,
                                &connection.folder,
                                count,
                                &color_of,
                                &mut action,
                            );
                            // `.rows { padding-top: 4px }`
                            ui.add_space(style::SPACE_1);
                        }
                        if !flat && self.collapsed.contains(&connection.folder) {
                            continue;
                        }
                        self.row_ui(
                            ui,
                            catalog,
                            &theme,
                            &columns,
                            connection,
                            state(&connection.id),
                            &visible,
                            &color_of,
                            &mut action,
                        );
                    }
                });
            });

        if self.picked.len() > 1 {
            self.batch_ui(ui, catalog, &theme, body, &mut action);
        }
        if keyboard && action.is_none() && self.dialog.is_none() {
            let walk = if self.home == Home::Grid { &order } else { &visible };
            action = self.keys(ui.ctx(), walk, quick, search_id);
        }
        self.finish(ui.ctx(), catalog, action)
    }

    /// The last step of a frame: opening asks first when the last check
    /// found the connection down, and the catalog's own windows are drawn.
    fn finish(
        &mut self,
        ctx: &egui::Context,
        catalog: &Catalog,
        action: Option<CatalogAction>,
    ) -> Option<CatalogAction> {
        let action = match action {
            Some(CatalogAction::Open(id)) => self.open_or_ask(vec![id]),
            Some(CatalogAction::OpenMany(ids)) => self.open_or_ask(ids),
            Some(CatalogAction::CheckAll) => self.check_all_or_ask(catalog.connections.len(), false),
            Some(CatalogAction::CheckScreens(None)) => self.check_all_or_ask(catalog.connections.len(), true),
            other => other,
        };
        let mut answered = None;
        self.dialogs_ui(ctx, catalog, &mut answered);
        action.or(answered)
    }

    /// `.crumb`: the title of what is listed in 16 points, the levels of a
    /// group apart by a weak bar, and the count beside it.
    fn crumb_ui(
        &self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        theme: &AppTheme,
        color_of: &dyn Fn(&str) -> Color32,
        shown: usize,
    ) {
        let title = style::strong(style::TEXT_SECTION);
        let strong = egui::TextFormat::simple(title.clone(), theme.text_strong.color32());
        let weak = egui::TextFormat::simple(title, theme.text_weak.color32());
        let mut job = egui::text::LayoutJob::default();
        match &self.filter {
            Filter::All if self.state_filter == StateFilter::Down => {
                job.append(&t!("catalog-state-down"), 0.0, strong);
            }
            Filter::All => job.append(&t!("catalog-all-connections"), 0.0, strong),
            Filter::Favorites => job.append(&t!("catalog-favorites"), 0.0, strong),
            Filter::Recent => job.append(&t!("catalog-recent"), 0.0, strong),
            Filter::Ungrouped => job.append(&t!("catalog-ungrouped"), 0.0, strong),
            Filter::Group(folder) => {
                swatch(ui, color_of(folder));
                let label = catalog.folder_label(folder);
                for (index, level) in label.split(" / ").enumerate() {
                    if index > 0 {
                        job.append(" / ", 0.0, weak.clone());
                    }
                    job.append(level, 0.0, strong.clone());
                }
            }
        }
        ui.add(egui::Label::new(job).truncate());
        let total = catalog.connections.len();
        let count = if shown == total {
            t!("catalog-count", count = total)
        } else {
            t!("catalog-shown-of-total", shown = shown, total = total)
        };
        ui.label(egui::RichText::new(count).size(style::TEXT_CAPTION).color(theme.text_weak.color32()));
    }

    /// `.terms`: one chip per search term, with the button that takes it
    /// out, when there are several terms or a `#tag`.
    fn terms_ui(&mut self, ui: &mut egui::Ui, theme: &AppTheme) {
        let terms: Vec<String> = self.query.split_whitespace().map(str::to_string).collect();
        if terms.len() < 2 && !terms.first().is_some_and(|term| term.starts_with('#')) {
            return;
        }
        let mut dropped = None;
        ui.spacing_mut().item_spacing.x = style::SPACE_1;
        ui.add_space(style::SPACE_1);
        let mono = style::monospace(style::TEXT_CAPTION);
        for (index, term) in terms.iter().enumerate() {
            let tag = term.strip_prefix('#');
            let lead = tag.map(|_| {
                ui.painter().layout_no_wrap(t!("catalog-term-tag"), mono.clone(), theme.text_weak.color32())
            });
            let text = ui.painter().layout_no_wrap(
                tag.unwrap_or(term).to_string(),
                mono.clone(),
                theme.text_strong.color32(),
            );
            let lead_width = lead.as_ref().map_or(0.0, |lead| lead.size().x + style::SPACE_1);
            let close = 22.0;
            let width = style::SPACE_2 + lead_width + text.size().x + 2.0 + close + style::STROKE_THIN;
            let (rect, response) =
                ui.allocate_exact_size(vec2(width, style::CONTROL_HEIGHT_SMALL), Sense::hover());
            let hint = if tag.is_some() { t!("catalog-term-tag-hint") } else { t!("catalog-term-hint") };
            response.on_hover_text(hint);
            let painter = ui.painter();
            painter.rect(
                rect,
                CornerRadius::same(style::RADIUS_M),
                theme.selection.color32(),
                Stroke::new(style::STROKE_THIN, theme.accent.color32()),
                StrokeKind::Inside,
            );
            let mut x = rect.left() + style::SPACE_2;
            let y = rect.center().y;
            if let Some(lead) = lead {
                let top = y - lead.size().y / 2.0;
                painter.galley(Pos2::new(x, top), lead, theme.text_weak.color32());
                x += lead_width;
            }
            let top = y - text.size().y / 2.0;
            let text_width = text.size().x;
            painter.galley(Pos2::new(x, top), text, theme.text_strong.color32());
            let button =
                Rect::from_center_size(Pos2::new(x + text_width + 2.0 + close / 2.0, y), vec2(close, close));
            let drop = ui.interact(button, ui.scope_id().with(("term", index)), Sense::click());
            let drop = drop.on_hover_text(t!("catalog-term-drop"));
            drop.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t!("catalog-term-drop")));
            let color = if drop.hovered() {
                ui.painter().rect_filled(button, CornerRadius::same(style::RADIUS_M), theme.hover.color32());
                theme.text_strong
            } else {
                theme.text
            };
            let cross =
                Rect::from_center_size(button.center(), vec2(style::ICON_SIZE_SMALL, style::ICON_SIZE_SMALL));
            icons::paint(ui.painter(), cross, Icon::X, color.color32());
            components::focus_ring(ui, &drop, -style::STROKE_FOCUS);
            if drop.clicked() {
                dropped = Some(index);
            }
        }
        if let Some(index) = dropped {
            self.query = terms
                .iter()
                .enumerate()
                .filter(|(at, _)| *at != index)
                .map(|(_, term)| term.as_str())
                .collect::<Vec<_>>()
                .join(" ");
        }
    }

    /// `.toolbar`: the search that also connects, the state filter, Grade or
    /// Lista, the split "Nova conexão", "Verificar tudo" and "…". When the
    /// search would be left with less than 240 points the buttons lose their
    /// labels, as `fitToolbar` of the mockup. "Verificar tudo" is an icon
    /// at the same distance from the right edge at any width: the buttons
    /// before it shrinking used to move it under the pointer.
    fn toolbar_ui(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        action: &mut Option<CatalogAction>,
    ) -> egui::Id {
        let keys = shortcuts::current(ui.ctx());
        let new_label = t!("catalog-new-connection");
        let new_hint = t!("catalog-new-hint", key = keys.text(Action::New));
        let check_label = t!("catalog-check-all");
        let view_labels = [t!("catalog-view-grid"), t!("catalog-view-list")];
        let chosen = usize::from(self.home == Home::List);
        let gap = style::SPACE_2;
        let caret = style::CONTROL_HEIGHT_SMALL;
        let new_button = || btn(new_label.clone()).icon(Icon::Plus).large_icon().primary().split_left();
        let full = STATE_FILTER_WIDTH
            + style::CONTROL_HEIGHT
            + controls::view_switch_width(ui, &view_labels, chosen, false)
            + new_button().natural_width(ui)
            + caret
            + style::CONTROL_HEIGHT
            + 5.0 * gap;
        let available = ui.available_width();
        let compact = available - full < SEARCH_COMPACT;
        let buttons = if compact {
            STATE_FILTER_COMPACT
                + style::CONTROL_HEIGHT
                + controls::view_switch_width(ui, &view_labels, chosen, true)
                + style::CONTROL_HEIGHT
                + caret
                + style::CONTROL_HEIGHT
                + 5.0 * gap
        } else {
            full
        };
        let has_query = !self.query.is_empty();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            // As `.toolbar .search`: grows up to 560 points and leaves the
            // rest of the line to the left of the buttons.
            let width = (available - buttons).clamp(120.0, 560.0);
            let (search, cleared) = components::search_field(
                ui,
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text(t!("catalog-search-hint"))
                    .desired_width(width),
                &keys.text(Action::Search),
                &t!("catalog-clear-search"),
                has_query,
            );
            let search = search.on_hover_text(t!("catalog-search-tooltip"));
            if cleared {
                self.query.clear();
                search.request_focus();
            }
            ui.add_space((available - buttons - search.rect.width()).max(0.0));
            self.state_filter_ui(ui, catalog, compact);
            let running = self.checks.progress.is_some();
            // Switching only swaps the body: nothing on this bar moves.
            if let Some(index) = controls::view_switch(ui, &view_labels, chosen, compact, &t!("catalog-view"))
            {
                self.home = [Home::Grid, Home::List][index];
            }
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let new = if compact {
                    ui.add(icon_btn(Icon::Plus, new_hint).large_icon().primary().split_left())
                } else {
                    ui.add(new_button()).on_hover_text(new_hint)
                };
                if new.clicked() {
                    *action = Some(CatalogAction::New);
                }
                let other =
                    icon_btn(Icon::Down, t!("catalog-new-other")).primary().split_right().width(caret);
                let other = ui.add(other);
                egui::Popup::menu(&other).show(|ui| {
                    menu_start(ui);
                    let one = menu_item(t!("catalog-new-one")).icon(Icon::Plus).key(keys.text(Action::New));
                    if ui.add(one).clicked() {
                        *action = Some(CatalogAction::New);
                    }
                    if ui.add(menu_item(t!("catalog-bulk")).icon(Icon::Many)).clicked() {
                        *action = Some(CatalogAction::Bulk);
                    }
                    menu_separator(ui);
                    if ui.add(menu_item(t!("catalog-import-other")).icon(Icon::Import)).clicked() {
                        *action = Some(CatalogAction::ImportFrom(crate::import::Source::Remmina));
                    }
                    if ui.add(menu_item(t!("catalog-import-ssh")).icon(Icon::Import)).clicked() {
                        *action = Some(CatalogAction::ImportSsh);
                    }
                });
            });
            let check_hint =
                format!("{check_label}: {}", t!("catalog-check-all-hint", max = port_check::MAX_PARALLEL));
            if ui.add_enabled(!running, icon_btn(Icon::Refresh, check_hint)).clicked() {
                *action = Some(CatalogAction::CheckAll);
            }
            let more = ui.add(icon_btn(Icon::More, t!("catalog-more")).large_icon());
            egui::Popup::menu(&more).show(|ui| {
                menu_start(ui);
                let check = menu_item(check_label.clone()).icon(Icon::Refresh);
                if ui.add_enabled(!running, check).clicked() {
                    *action = Some(CatalogAction::CheckAll);
                }
                let screens = menu_item(t!("catalog-check-screens")).icon(Icon::Refresh);
                let has_vnc = catalog.connections.iter().any(|c| c.services.vnc);
                if ui.add_enabled(!running && has_vnc, screens).clicked() {
                    *action = Some(CatalogAction::CheckScreens(None));
                }
                let multi = menu_item(t!("multi-group-menu")).icon(Icon::Many);
                if ui.add_enabled(catalog.connections.iter().any(|c| c.services.ssh), multi).clicked() {
                    *action = Some(CatalogAction::Multi(None));
                }
                let cancel = menu_item(t!("catalog-check-cancel-menu")).icon(Icon::X);
                if ui.add_enabled(running, cancel).clicked() {
                    *action = Some(CatalogAction::CancelCheck);
                }
                menu_separator(ui);
                if ui.add(menu_item(t!("catalog-import-other")).icon(Icon::Import)).clicked() {
                    *action = Some(CatalogAction::ImportFrom(crate::import::Source::Remmina));
                }
                if ui.add(menu_item(t!("catalog-import")).icon(Icon::Import)).clicked() {
                    *action = Some(CatalogAction::Import);
                }
                if ui.add(menu_item(t!("catalog-import-ssh")).icon(Icon::Import)).clicked() {
                    *action = Some(CatalogAction::ImportSsh);
                }
                if ui.add(menu_item(t!("catalog-export")).icon(Icon::Export)).clicked() {
                    *action = Some(CatalogAction::Export);
                }
                menu_separator(ui);
                if ui.add(menu_item(t!("catalog-where")).icon(Icon::FolderOpen)).clicked() {
                    *action = Some(CatalogAction::CatalogLocation);
                }
            });
            search.id
        })
        .inner
    }

    /// The groups sidebar beside a session (`sessionSide` of the mockup),
    /// always open. Returns what was asked and whether a group was picked,
    /// which shows the catalog.
    pub fn session_sidebar(&mut self, ui: &mut egui::Ui, catalog: &Catalog) -> (Option<CatalogAction>, bool) {
        let theme = theme::current(ui.ctx());
        let color_of = group_colors(ui, catalog);
        let mut action = None;
        let rail = std::mem::replace(&mut self.rail, false);
        let filter = self.filter.clone();
        egui::Panel::left("catalog-groups")
            .resizable(false)
            .exact_size(style::FOLDERS_PANEL)
            .frame(egui::Frame::NONE.fill(theme.panel.color32()))
            .show(ui, |ui| self.sidebar_ui(ui, catalog, &color_of, &mut action));
        self.rail = rail;
        let picked = self.filter != filter;
        (self.finish(ui.ctx(), catalog, action), picked)
    }

    fn sidebar_ui(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        color_of: &dyn Fn(&str) -> Color32,
        action: &mut Option<CatalogAction>,
    ) {
        let theme = theme::current(ui.ctx());
        let border = Stroke::new(style::STROKE_THIN, theme.border.color32());
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let width = ui.available_width();
        let (head, _) = ui.allocate_exact_size(vec2(width, BRAND_HEIGHT), Sense::hover());
        ui.painter().hline(head.x_range(), head.bottom() - style::STROKE_THIN / 2.0, border);
        let origin = Pos2::new(head.left() + style::SPACE_3, head.center().y - brand::HEIGHT / 2.0);
        brand::mark(ui.painter(), origin, theme.text_strong.color32(), theme.panel.color32());
        brand::word(ui.painter(), origin + vec2(brand::WORD_OFFSET, 0.0), theme.text_strong.color32());
        head_info(ui, head, t!("catalog-wordmark"));

        let count = |filter: Filter| catalog.connections.iter().filter(|c| filter.admits(c)).count();
        let side = egui::Margin { left: 8, right: 8, top: 0, bottom: 0 };
        ui.add_space(style::SPACE_2);
        egui::Frame::NONE.inner_margin(side).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            for (filter, icon, label) in [
                (Filter::All, Icon::All, t!("catalog-all-connections")),
                (Filter::Favorites, Icon::Star, t!("catalog-favorites")),
                (Filter::Recent, Icon::Clock, t!("catalog-recent")),
            ] {
                let shown = match filter {
                    Filter::Recent => count(filter.clone()).min(catalog_list::RECENT_MAX),
                    _ => count(filter.clone()),
                };
                let on =
                    self.filter == filter && (filter != Filter::All || self.state_filter == StateFilter::All);
                let response = side_row(ui, &theme, Lead::Icon(icon), &label, Some(shown), false, on, 0.0);
                if response.clicked() {
                    if filter == Filter::All {
                        self.state_filter = StateFilter::All;
                    }
                    self.filter = filter;
                }
            }
            // The shortcut of the sidebar for the state filter, as "Fora do ar"
            // of the mockup: every connection, only those that did not answer.
            let down = catalog
                .connections
                .iter()
                .filter(|c| self.checks.state(&c.id) == Some(CheckState::Down))
                .count();
            let on = self.filter == Filter::All && self.state_filter == StateFilter::Down;
            let label = t!("catalog-state-down");
            if side_row(ui, &theme, Lead::Icon(Icon::Alert), &label, Some(down), false, on, 0.0).clicked() {
                self.filter = Filter::All;
                self.state_filter = StateFilter::Down;
            }
        });
        ui.add_space(2.0 * style::SPACE_2);
        // `.section-title`: dropping on it takes the connections out of their group.
        let (title, title_response) = ui.allocate_exact_size(vec2(width, style::ROW_HEIGHT), Sense::hover());
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &t!("catalog-groups").to_uppercase(),
            0.0,
            egui::TextFormat {
                font_id: style::strong(SECTION_TITLE),
                color: theme.text_weak.color32(),
                extra_letter_spacing: SECTION_TITLE * 0.04,
                ..Default::default()
            },
        );
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(
            Pos2::new(title.left() + style::SPACE_4, title.center().y - galley.size().y / 2.0),
            galley,
            theme.text_weak.color32(),
        );
        self.drop_target(
            ui,
            &title_response.on_hover_text(t!("catalog-groups-drop-hint")),
            catalog,
            "",
            action,
        );
        let add = Rect::from_center_size(
            Pos2::new(title.right() - 8.0 - style::CONTROL_HEIGHT_SMALL / 2.0, title.center().y),
            egui::Vec2::splat(style::CONTROL_HEIGHT_SMALL),
        );
        let new_group = icon_btn(Icon::Plus, t!("catalog-new-folder")).ghost().small().large_icon();
        if controls::place(ui, add, new_group).clicked() {
            self.new_folder = Some((String::new(), String::new(), false));
        }

        let foot = style::STROKE_THIN + 2.0 * style::SPACE_2 + style::CONTROL_HEIGHT;
        egui::ScrollArea::vertical().auto_shrink(false).max_height(ui.available_height() - foot).show(
            ui,
            |ui| {
                egui::Frame::NONE.inner_margin(egui::Margin { bottom: style::SPACE_2 as i8, ..side }).show(
                    ui,
                    |ui| {
                        ui.spacing_mut().item_spacing.y = ROW_GAP;
                        self.tree_ui(ui, catalog, &theme, color_of, action);
                    },
                );
            },
        );
        let (line, _) = ui.allocate_exact_size(vec2(width, style::STROKE_THIN), Sense::hover());
        ui.painter().hline(line.x_range(), line.center().y, border);
        ui.add_space(style::SPACE_2);
        egui::Frame::NONE.inner_margin(side).show(ui, |ui| {
            let key = shortcuts::current(ui.ctx()).text(Action::Settings);
            let hint = t!("catalog-settings-hint", key = key.as_str());
            let settings = btn(t!("catalog-settings"))
                .ghost()
                .icon(Icon::Settings)
                .large_icon()
                .key(key, ui.available_width());
            if ui.add(settings).on_hover_text(hint).clicked() {
                *action = Some(CatalogAction::Settings);
            }
        });
    }

    /// `renderTree`: the user's groups, the field of a new one under its
    /// parent, "Sem grupo" and then the team catalogs.
    fn tree_ui(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        theme: &AppTheme,
        color_of: &dyn Fn(&str) -> Color32,
        action: &mut Option<CatalogAction>,
    ) {
        let hidden = |folder: &String, closed: &BTreeSet<String>| {
            closed.iter().any(|closed| {
                folder.strip_prefix(closed.as_str()).is_some_and(|rest| rest.starts_with(FOLDER_SEPARATOR))
            })
        };
        self.tree_visible = catalog
            .folders
            .iter()
            .filter(|folder| crate::team::team_id(folder).is_none())
            .filter(|folder| !hidden(folder, &self.tree_closed))
            .cloned()
            .collect();
        for folder in &self.tree_visible.clone() {
            self.group_row_ui(ui, catalog, theme, folder, color_of, action);
            if self.new_folder.as_ref().is_some_and(|(parent, ..)| parent == folder) {
                let depth = folder.matches(FOLDER_SEPARATOR).count() as f32 + 1.0;
                self.new_folder_ui(ui, catalog, theme, depth, color_of(folder), action);
            }
        }
        if self.new_folder.as_ref().is_some_and(|(parent, ..)| parent.is_empty()) {
            let first = theme.groups[0].color32();
            self.new_folder_ui(ui, catalog, theme, 0.0, first, action);
        }
        let loose = catalog.connections.iter().filter(|c| c.folder.is_empty()).count();
        if loose > 0 {
            let label = t!("catalog-ungrouped");
            let current = self.filter == Filter::Ungrouped;
            let response =
                side_row(ui, theme, Lead::NoGroup, &label, Some(loose), false, current, tree_indent(0.0))
                    .on_hover_text(t!("catalog-ungrouped-hint"));
            if response.clicked() {
                self.filter = Filter::Ungrouped;
            }
            self.drop_target(ui, &response, catalog, "", action);
        }
        for source in &catalog.teams {
            self.team_ui(ui, catalog, theme, source, color_of, action);
        }
    }

    /// `teamTree` of the mockup: the head with the last sync and its
    /// button, then the team groups one level in.
    fn team_ui(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        theme: &AppTheme,
        source: &crate::team::Source,
        color_of: &dyn Fn(&str) -> Color32,
        action: &mut Option<CatalogAction>,
    ) {
        let syncing = self.team_syncing.as_deref() == Some(source.id.as_str());
        ui.add_space(style::SPACE_2 - ROW_GAP);
        let head = ui.horizontal(|ui| {
            ui.set_height(style::ROW_HEIGHT);
            ui.spacing_mut().item_spacing.x = TREE_GAP;
            ui.add_space(style::SPACE_2);
            let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            crate::icons::paint(ui.painter(), rect, Icon::Lock, theme.text_weak.color32());
            let name = ui.add(
                egui::Label::new(
                    egui::RichText::new(t!("team-head", team = source.name.as_str()))
                        .font(style::strong(style::TEXT_CAPTION))
                        .color(theme.text.color32()),
                )
                .truncate()
                .sense(Sense::click()),
            );
            // The credential of the whole team, as the root of the file.
            name.context_menu(|ui| {
                menu_start(ui);
                menu_head(ui, Some(Icon::Lock), &source.name);
                if ui.add(menu_item(t!("group-credential-menu")).icon(Icon::Key)).clicked() {
                    *action = Some(CatalogAction::GroupCredential(source.root()));
                }
                let sync = menu_item(t!("team-sync-now", team = source.name.as_str())).icon(Icon::Refresh);
                if ui.add_enabled(self.team_syncing.is_none(), sync).clicked() {
                    *action = Some(CatalogAction::SyncTeam(source.id.clone()));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let button = ui.add_enabled_ui(self.team_syncing.is_none(), |ui| {
                    components::icon_button(
                        ui,
                        Icon::Refresh,
                        t!("team-sync-now", team = source.name.as_str()),
                    )
                });
                if button.inner.clicked() {
                    *action = Some(CatalogAction::SyncTeam(source.id.clone()));
                }
                let when = if syncing { t!("team-syncing-short") } else { clock(source.synced) };
                ui.label(
                    egui::RichText::new(when)
                        .font(style::monospace(style::TEXT_CAPTION))
                        .color(theme.text_weak.color32()),
                )
                .on_hover_text(t!("team-last-sync"));
            });
        });
        head.response.on_hover_text(source.source.as_str());
        let root = source.root();
        let groups: Vec<String> = catalog
            .folders
            .iter()
            .filter(|folder| crate::team::team_id(folder) == Some(source.id.as_str()))
            .filter(|folder| {
                !self.tree_closed.iter().any(|closed| {
                    folder
                        .strip_prefix(closed.as_str())
                        .is_some_and(|rest| rest.starts_with(FOLDER_SEPARATOR))
                })
            })
            .cloned()
            .collect();
        debug_assert!(groups.iter().all(|group| group.starts_with(&root)));
        for folder in &groups {
            self.group_row_ui(ui, catalog, theme, folder, color_of, action);
        }
    }

    fn group_row_ui(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        theme: &AppTheme,
        folder: &str,
        color_of: &dyn Fn(&str) -> Color32,
        action: &mut Option<CatalogAction>,
    ) {
        let depth = folder.matches(FOLDER_SEPARATOR).count() as f32;
        let name = folder.rsplit(FOLDER_SEPARATOR).next().unwrap_or(folder);
        let count = catalog.connections.iter().filter(|connection| connection.in_folder(folder)).count();
        if self.renaming.as_ref().is_some_and(|(path, ..)| path == folder) {
            let (row, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), style::ROW_HEIGHT), Sense::hover());
            let Some((path, text, focused)) = &mut self.renaming else { return };
            let finished = inline_field(ui, theme, row, depth, color_of(folder), text, focused);
            let (path, text) = (path.clone(), text.trim().to_string());
            match finished {
                Some(Typed::Cancel) => self.renaming = None,
                Some(Typed::Enter | Typed::Blur) if text.is_empty() => self.renaming = None,
                Some(typed) => {
                    let parent = catalog_list::parent_of(&path);
                    let renamed = if parent.is_empty() {
                        text.clone()
                    } else {
                        format!("{parent}{FOLDER_SEPARATOR}{text}")
                    };
                    match group_name_problem(catalog, &text, &renamed) {
                        _ if renamed == path => self.renaming = None,
                        None => {
                            *action = Some(CatalogAction::RenameGroup(path, renamed));
                            self.renaming = None;
                        }
                        // As `commitGroupEdit`: Enter keeps the field open on a bad name.
                        Some(problem) => {
                            *action = Some(CatalogAction::Denied(problem));
                            if typed == Typed::Blur {
                                self.renaming = None;
                            }
                        }
                    }
                }
                None => {}
            }
            return;
        }
        let current = self.filter == Filter::Group(folder.to_string());
        let team = catalog.team_of(folder);
        let response = side_row(
            ui,
            theme,
            Lead::Swatch(color_of(folder)),
            name,
            Some(count),
            team.is_some(),
            current,
            tree_indent(depth),
        );
        let prefix = format!("{folder}{FOLDER_SEPARATOR}");
        let has_children = catalog.folders.iter().any(|other| other.starts_with(&prefix));
        let closed = self.tree_closed.contains(folder);
        let slot = Rect::from_min_size(
            response.rect.left_top() + vec2(TREE_STEP * depth, 0.0),
            vec2(CHEVRON_SLOT, response.rect.height()),
        );
        if has_children {
            let chevron = Rect::from_center_size(slot.center(), egui::Vec2::splat(style::ICON_SIZE_SMALL));
            let icon = if closed { Icon::Right } else { Icon::Down };
            icons::paint(ui.painter(), chevron, icon, theme.text_weak.color32());
        }
        // A click focuses the row, as in the mockup, so the arrows go on from it.
        if self.tree_focus.as_deref() == Some(folder) || response.clicked() {
            self.tree_focus = None;
            response.request_focus();
        }
        let mut rename = response.double_clicked() && team.is_none();
        if response.has_focus() {
            // The arrows belong to the tree, not to the move by direction of egui.
            let filter =
                egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
            let pressed =
                [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight, Key::Home, Key::End]
                    .into_iter()
                    .find(|key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, *key)));
            match pressed.and_then(|key| {
                tree_move(&self.tree_visible, &catalog.folders, &self.tree_closed, folder, key)
            }) {
                Some(TreeMove::Focus(path)) => self.tree_focus = Some(path),
                Some(TreeMove::Open(path)) => {
                    self.tree_closed.remove(&path);
                }
                Some(TreeMove::Close(path)) => {
                    self.tree_closed.insert(path);
                }
                None => {}
            }
            // F2 on the focused row renames, as `treeKey`.
            let keys = shortcuts::current(ui.ctx());
            if team.is_none() && ui.input_mut(|input| keys.pressed(input, Action::Edit)) {
                rename = true;
            }
        }
        if rename {
            self.renaming = Some((folder.to_string(), name.to_string(), false));
        }
        let on_chevron = response.interact_pointer_pos().is_some_and(|pos| slot.contains(pos));
        if response.clicked() && has_children && on_chevron {
            if closed {
                self.tree_closed.remove(folder);
            } else {
                self.tree_closed.insert(folder.to_string());
            }
        } else if response.clicked() {
            self.filter = Filter::Group(folder.to_string());
        }
        if let Some(team) = team {
            let response = response.on_hover_text(t!("team-group-ro-hint"));
            self.drop_target(ui, &response, catalog, folder, action);
            response.context_menu(|ui| team_group_menu(ui, catalog, team, folder, action));
            return;
        }
        let response = response.on_hover_text(t!("catalog-group-rename-hint"));
        response.dnd_set_drag_payload(Payload::Group(folder.to_string()));
        self.drop_target(ui, &response, catalog, folder, action);
        let color = color_of(folder);
        response.context_menu(|ui| self.group_menu(ui, catalog, folder, color, action));
    }

    /// `folderMenu` of the mockup, for a group row of the sidebar and for
    /// the header of its section.
    fn group_menu(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        folder: &str,
        color: Color32,
        action: &mut Option<CatalogAction>,
    ) {
        let inside: Vec<&Connection> = catalog.connections.iter().filter(|c| c.in_folder(folder)).collect();
        let name = folder.rsplit(FOLDER_SEPARATOR).next().unwrap_or(folder);
        menu_start(ui);
        menu_head(ui, None, &catalog.folder_label(folder));
        let open_all = menu_item(t!("team-open-all", count = inside.len())).icon(Icon::Open);
        if ui.add_enabled(!inside.is_empty(), open_all).clicked() {
            *action = Some(CatalogAction::OpenMany(inside.iter().map(|c| c.id.clone()).collect()));
        }
        let multi = menu_item(t!("multi-group-menu")).icon(Icon::Many);
        if ui.add_enabled(inside.iter().any(|c| c.services.ssh), multi).clicked() {
            *action = Some(CatalogAction::Multi(Some(folder.to_string())));
        }
        let wall = menu_item(t!("team-wall-group")).icon(Icon::Wall);
        if ui.add_enabled(inside.iter().any(|c| c.services.vnc), wall).clicked() {
            let ids = inside.iter().filter(|c| c.services.vnc).map(|c| c.id.clone()).collect();
            *action = Some(CatalogAction::Wall(ids));
        }
        let idle = self.checks.progress.is_none();
        let check = menu_item(t!("team-check-group", count = inside.len())).icon(Icon::Refresh);
        if ui.add_enabled(!inside.is_empty() && idle, check).clicked() {
            *action = Some(CatalogAction::CheckGroup(folder.to_string()));
        }
        let screens = inside.iter().filter(|c| c.services.vnc).count();
        let refresh = menu_item(t!("catalog-check-group-screens", count = screens)).icon(Icon::Refresh);
        if ui.add_enabled(screens > 0 && idle, refresh).clicked() {
            *action = Some(CatalogAction::CheckScreens(Some(folder.to_string())));
        }
        if ui.add(menu_item(t!("group-credential-menu")).icon(Icon::Key)).clicked() {
            *action = Some(CatalogAction::GroupCredential(folder.to_string()));
        }
        view_only_item(ui, catalog, folder, action);
        if ui.add(menu_item(t!("publish-menu")).icon(Icon::Export)).clicked() {
            *action = Some(CatalogAction::Publish(folder.to_string()));
        }
        menu_separator(ui);
        if ui.add(menu_item(t!("catalog-new-subfolder")).icon(Icon::Plus)).clicked() {
            self.tree_closed.remove(folder);
            self.rail = false;
            self.new_folder = Some((folder.to_string(), String::new(), false));
        }
        let key = shortcuts::current(ui.ctx()).text(Action::Edit);
        if ui.add(menu_item(t!("catalog-rename")).icon(Icon::Edit).key(key)).clicked() {
            self.rail = false;
            self.renaming = Some((folder.to_string(), name.to_string(), false));
        }
        if ui.add(menu_item(t!("catalog-group-color")).mark(Mark::Swatch(color))).clicked() {
            self.ask_group_color(ui.ctx(), catalog, folder);
        }
        menu_separator(ui);
        let delete = ui.add(menu_item(t!("catalog-delete-folder")).icon(Icon::Trash).danger());
        let delete = if inside.is_empty() {
            delete
        } else {
            delete.on_hover_text(t!("catalog-delete-folder-hint", count = inside.len()))
        };
        if delete.clicked() {
            self.ask_delete_group(folder);
        }
    }

    /// The row of a group being created under `depth` levels, as `newRow`
    /// of the mockup: the color it will take and the field for its name.
    fn new_folder_ui(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        theme: &AppTheme,
        depth: f32,
        color: Color32,
        action: &mut Option<CatalogAction>,
    ) {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), style::ROW_HEIGHT), Sense::hover());
        let Some((parent, text, focused)) = &mut self.new_folder else { return };
        let finished = inline_field(ui, theme, row, depth, color, text, focused);
        let name = text.trim().to_string();
        let path = if parent.is_empty() { name.clone() } else { format!("{parent}{FOLDER_SEPARATOR}{name}") };
        match finished {
            Some(Typed::Cancel) => self.new_folder = None,
            Some(_) if name.is_empty() => self.new_folder = None,
            Some(typed) => match group_name_problem(catalog, &name, &path) {
                None => {
                    *action = Some(CatalogAction::NewFolder(path));
                    self.new_folder = None;
                }
                Some(problem) => {
                    *action = Some(CatalogAction::Denied(problem));
                    if typed == Typed::Blur {
                        self.new_folder = None;
                    }
                }
            },
            None => {}
        }
    }

    /// `.collapsed`: the symbol, the four lists as icons and the settings.
    fn rail_ui(&mut self, ui: &mut egui::Ui, action: &mut Option<CatalogAction>) {
        let theme = theme::current(ui.ctx());
        let border = Stroke::new(style::STROKE_THIN, theme.border.color32());
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let width = ui.available_width();
        let (head, _) = ui.allocate_exact_size(vec2(width, BRAND_HEIGHT), Sense::hover());
        ui.painter().hline(head.x_range(), head.bottom() - style::STROKE_THIN / 2.0, border);
        let center = head.left() + (width - style::STROKE_THIN) / 2.0;
        let origin = Pos2::new(center - brand::HEIGHT / 2.0, head.center().y - brand::HEIGHT / 2.0);
        brand::mark(ui.painter(), origin, theme.text_strong.color32(), theme.panel.color32());
        head_info(ui, head, t!("catalog-wordmark"));
        let side = egui::Margin { left: 8, right: 8, top: 8, bottom: 8 };
        egui::Frame::NONE.inner_margin(side).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            for (filter, icon, label) in [
                (Filter::All, Icon::All, t!("catalog-all-connections")),
                (Filter::Favorites, Icon::Star, t!("catalog-favorites")),
                (Filter::Recent, Icon::Clock, t!("catalog-recent")),
            ] {
                let on =
                    self.filter == filter && (filter != Filter::All || self.state_filter == StateFilter::All);
                let response =
                    side_row(ui, &theme, Lead::Icon(icon), "", None, false, on, 0.0).on_hover_text(label);
                if response.clicked() {
                    if filter == Filter::All {
                        self.state_filter = StateFilter::All;
                    }
                    self.filter = filter;
                }
            }
            let on = self.filter == Filter::All && self.state_filter == StateFilter::Down;
            let response = side_row(ui, &theme, Lead::Icon(Icon::Alert), "", None, false, on, 0.0)
                .on_hover_text(t!("catalog-state-down"));
            if response.clicked() {
                self.filter = Filter::All;
                self.state_filter = StateFilter::Down;
            }
        });
        let (line, _) = ui.allocate_exact_size(vec2(width, style::STROKE_THIN), Sense::hover());
        ui.painter().hline(line.x_range(), line.center().y, border);
        ui.add_space(style::SPACE_2);
        egui::Frame::NONE.inner_margin(egui::Margin { top: 0, bottom: 0, ..side }).show(ui, |ui| {
            let hint = t!("catalog-settings-hint", key = shortcuts::current(ui.ctx()).text(Action::Settings));
            let settings = icon_btn(Icon::Settings, hint).ghost().large_icon().width(ui.available_width());
            if ui.add(settings).clicked() {
                *action = Some(CatalogAction::Settings);
            }
        });
    }

    /// Outlines `response` when what is dragged may drop on `folder`, and
    /// moves it there on release.
    fn drop_target(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        catalog: &Catalog,
        folder: &str,
        action: &mut Option<CatalogAction>,
    ) {
        if let Some(payload) = response.dnd_hover_payload::<Payload>()
            && drop_allowed(catalog, &payload, folder)
        {
            let accent = theme::current(ui.ctx()).accent.color32();
            ui.painter().rect_stroke(
                response.rect,
                CornerRadius::same(style::RADIUS_M),
                Stroke::new(style::STROKE_FOCUS, accent),
                StrokeKind::Inside,
            );
        }
        // One read: `dnd_release_payload` takes the payload away.
        if let Some(payload) = response.dnd_release_payload::<Payload>()
            && let Some(dropped) = drop_action(catalog, &payload, folder)
        {
            *action = Some(dropped);
        }
    }

    /// `.quick-row`: "Conectar a … sem salvar", first in the body.
    fn quick_row_ui(
        &mut self,
        ui: &mut egui::Ui,
        theme: &AppTheme,
        target: &QuickTarget,
        action: &mut Option<CatalogAction>,
    ) {
        ui.add_space(style::SPACE_2);
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
        let painter = ui.painter_at(rect);
        let (fill, border) = if self.quick_selected {
            (theme.selection.color32(), theme.accent)
        } else if response.hovered() {
            (theme.hover.color32(), theme.border_strong)
        } else {
            (Color32::TRANSPARENT, theme.border_strong)
        };
        painter.rect(
            rect,
            CornerRadius::same(style::RADIUS_M),
            fill,
            Stroke::new(style::STROKE_THIN, border.color32()),
            StrokeKind::Inside,
        );
        let y = rect.center().y;
        let strong = theme.text_strong.color32();
        let icon = Rect::from_min_size(
            Pos2::new(rect.left() + style::STROKE_THIN + style::SPACE_2, y - style::ICON_SIZE / 2.0),
            vec2(style::ICON_SIZE, style::ICON_SIZE),
        );
        icons::paint(&painter, icon, Icon::Zap, strong);
        let key = t!("catalog-connect-key");
        let right = rect.right() - style::STROKE_THIN - style::SPACE_2;
        let cap = controls::key_cap(ui, Pos2::new(right, y), &key);
        let note = painter.text(
            Pos2::new(cap.left() - style::SPACE_2, y),
            Align2::RIGHT_CENTER,
            t!("catalog-connect-to-note"),
            style::proportional(style::TEXT_CAPTION),
            theme.text_weak.color32(),
        );
        let mut job = egui::text::LayoutJob::default();
        let body = egui::TextFormat::simple(style::proportional(style::TEXT_BODY), strong);
        job.append(&t!("catalog-connect-before"), 0.0, body.clone());
        job.append(
            self.query.trim(),
            0.0,
            egui::TextFormat {
                valign: egui::Align::Center,
                ..egui::TextFormat::simple(style::monospace(style::TEXT_MONO), strong)
            },
        );
        job.append(&t!("catalog-connect-after"), 0.0, body);
        let left = icon.right() + style::SPACE_2;
        job.wrap =
            egui::text::TextWrapping::truncate_at_width((note.left() - style::SPACE_2 - left).max(0.0));
        let galley = painter.layout_job(job);
        painter.galley(Pos2::new(left, y - galley.size().y / 2.0), galley, strong);
        let label = t!("catalog-connect-to", address = self.query.trim());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        components::focus_ring(ui, &response, -style::STROKE_FOCUS);
        if response.clicked() {
            *action = Some(CatalogAction::QuickConnect(target.clone()));
        }
    }

    /// Keeps the search and drops the group and state filters, so what
    /// it found in other groups is listed.
    fn see_whole_catalog(&mut self) {
        self.filter = Filter::All;
        self.state_filter = StateFilter::All;
    }

    /// `.empty`: a title, a line of text wrapped at 440 points and, where
    /// they help, the two ways to bring connections in.
    fn empty_ui(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        quick: bool,
        action: &mut Option<CatalogAction>,
    ) {
        let theme = theme::current(ui.ctx());
        let query = self.query.trim().to_string();
        let first = !quick
            && query.is_empty()
            && self.filter == Filter::All
            && self.state_filter == StateFilter::All
            && catalog.connections.is_empty();
        // The search covers only the group picked on the side, so a
        // connection kept in another one would look missing.
        let narrowed = self.filter != Filter::All || self.state_filter != StateFilter::All;
        let elsewhere =
            if !query.is_empty() && narrowed { catalog_list::count_matching(catalog, &query) } else { 0 };
        let (title, text) = if elsewhere > 0 {
            (
                Some(t!("catalog-nothing-found", query = query.as_str())),
                t!("catalog-found-elsewhere", count = elsewhere),
            )
        } else if quick {
            (None, t!("catalog-quick-no-match", query = query.as_str()))
        } else if !query.is_empty() {
            (Some(t!("catalog-nothing-found", query = query.as_str())), t!("catalog-nothing-found-hint"))
        } else {
            let text = match &self.filter {
                Filter::Favorites => t!("catalog-empty-favorites"),
                Filter::Recent => t!("catalog-empty-recent"),
                Filter::All if catalog.connections.is_empty() => t!("catalog-empty-first"),
                Filter::All => t!("catalog-empty-filter"),
                _ => t!("catalog-empty-group"),
            };
            (Some(t!("catalog-empty-title")), text)
        };
        ui.add_space(style::SPACE_EMPTY);
        let width = ui.available_width().min(440.0);
        let column = Rect::from_min_size(
            Pos2::new(ui.max_rect().center().x - width / 2.0, ui.cursor().top()),
            vec2(width, ui.available_height()),
        );
        let layout = egui::Layout::top_down(egui::Align::Center);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(column).layout(layout));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing = vec2(style::SPACE_2, style::SPACE_2);
        let centered = |mut job: egui::text::LayoutJob| {
            job.wrap.max_width = width;
            job.halign = egui::Align::Center;
            egui::Label::new(job).wrap_mode(egui::TextWrapMode::Wrap)
        };
        if let Some(title) = title {
            let title = egui::text::LayoutJob::simple_format(
                title,
                egui::TextFormat::simple(style::strong(style::TEXT_SECTION), theme.text_strong.color32()),
            );
            ui.add(centered(title));
        }
        let body = egui::TextFormat::simple(style::proportional(style::TEXT_BODY), theme.text.color32());
        let mut job = egui::text::LayoutJob::simple_format(text, body.clone());
        if first {
            // The file the second button reads, in mono as in the mockup.
            let path = egui::TextFormat {
                valign: egui::Align::Center,
                ..egui::TextFormat::simple(style::monospace(style::TEXT_MONO), theme.text.color32())
            };
            job.append(SSH_CONFIG, 0.0, path);
            job.append(&t!("catalog-empty-first-end"), 0.0, body);
        }
        ui.add(centered(job));
        let buttons: Vec<(controls::Btn, u8)> = if elsewhere > 0 {
            vec![(btn(t!("catalog-see-elsewhere", count = elsewhere)).primary(), 1)]
        } else if quick {
            Vec::new()
        } else if !query.is_empty() {
            vec![(btn(t!("catalog-clear-search")), 0)]
        } else if matches!(self.filter, Filter::Favorites | Filter::Recent) {
            Vec::new()
        } else {
            vec![
                (btn(t!("catalog-new-connection")).icon(Icon::Plus).large_icon(), 2),
                (btn(t!("catalog-import-ssh")).icon(Icon::Import).large_icon(), 3),
            ]
        };
        if buttons.is_empty() {
            return;
        }
        ui.add_space(style::SPACE_2);
        let total: f32 = buttons.iter().map(|(button, _)| button.natural_width(ui)).sum::<f32>()
            + style::SPACE_2 * (buttons.len() - 1) as f32;
        ui.horizontal(|ui| {
            ui.add_space(((width - total) / 2.0).max(0.0));
            for (button, what) in buttons {
                if !ui.add(button).clicked() {
                    continue;
                }
                match what {
                    0 => self.query.clear(),
                    1 => self.see_whole_catalog(),
                    2 => *action = Some(CatalogAction::New),
                    _ => *action = Some(CatalogAction::ImportSsh),
                }
            }
        });
    }

    /// `.rows-head`: the names of the columns in 12 points, those that sort
    /// as buttons and "Serviços" with the legend of the three bars.
    fn header_ui(
        &mut self,
        ui: &mut egui::Ui,
        theme: &AppTheme,
        columns: &[(Column, f32, f32)],
        visible: &[&Connection],
    ) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), style::ROW_HEIGHT), Sense::hover());
        let y = rect.center().y;
        let medium = egui::FontId::new(style::TEXT_CAPTION, style::medium());
        for &(column, left, width) in columns {
            let cell =
                Rect::from_min_size(Pos2::new(rect.left() + left, rect.top()), vec2(width, rect.height()));
            let (label, key) = match column {
                Column::Pick => {
                    let all = visible.iter().all(|connection| self.picked.contains(&connection.id));
                    let response = ui.interact(cell, ui.scope_id().with("pick-all"), Sense::click());
                    let response = response.on_hover_text(t!("catalog-pick-all"));
                    checkbox(ui, theme, cell, all, true);
                    if response.clicked() {
                        self.picked = if all {
                            BTreeSet::new()
                        } else {
                            visible.iter().map(|connection| connection.id.clone()).collect()
                        };
                    }
                    continue;
                }
                Column::Star | Column::Open => continue,
                Column::Name => (t!("catalog-column-name"), Some(SortKey::Name)),
                Column::Host => (t!("catalog-column-host"), Some(SortKey::Host)),
                Column::Group => (t!("catalog-column-group"), Some(SortKey::Group)),
                Column::State => (t!("catalog-column-state"), Some(SortKey::State)),
                Column::Tags => {
                    ui.painter().with_clip_rect(cell).text(
                        cell.left_center(),
                        Align2::LEFT_CENTER,
                        t!("catalog-column-tags"),
                        medium.clone(),
                        theme.text_weak.color32(),
                    );
                    continue;
                }
                Column::Services => (t!("catalog-column-services"), None),
                Column::LastUsed => (t!("catalog-column-last-used"), Some(SortKey::LastUsed)),
            };
            let on = key.is_some() && self.sort.map(|sort| sort.key) == key;
            let font = if on { style::strong(style::TEXT_CAPTION) } else { medium.clone() };
            let galley = ui.painter().layout_no_wrap(label.clone(), font, Color32::PLACEHOLDER);
            // `.sort-h`: 4 points each side of the label, an icon of 12 after it.
            let icon = match (column, self.sort) {
                (Column::Services, _) => Some(Icon::Info),
                (_, Some(sort)) if on => Some(if sort.ascending { Icon::Up } else { Icon::ArrowDown }),
                _ => None,
            };
            let content = galley.size().x + if icon.is_some() { 4.0 + 12.0 } else { 0.0 };
            let button_width = (content + 8.0).min(cell.width() + 8.0);
            let button_left = if column == Column::LastUsed {
                cell.right() + 4.0 - button_width
            } else {
                cell.left() - 4.0
            };
            let button = Rect::from_min_size(
                Pos2::new(button_left, y - style::CONTROL_HEIGHT_SMALL / 2.0),
                vec2(button_width, style::CONTROL_HEIGHT_SMALL),
            );
            let response =
                ui.interact(button, ui.scope_id().with(("column", label.as_str())), Sense::click());
            let hint = match key {
                Some(_) => t!("catalog-sort-by", column = label.to_lowercase()),
                None => t!("catalog-services-hint"),
            };
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            let response = response.on_hover_text(hint);
            let painter = ui.painter();
            if response.hovered() {
                painter.rect_filled(button, CornerRadius::same(style::RADIUS_M), theme.hover.color32());
            }
            components::high_contrast_outline(ui, theme, button, false);
            let color = if on || response.hovered() { theme.text_strong } else { theme.text_weak }.color32();
            let text_left = button.left() + 4.0;
            let text_width = galley.size().x;
            painter.galley(Pos2::new(text_left, y - galley.size().y / 2.0), galley, color);
            if let Some(icon) = icon {
                let area =
                    Rect::from_min_size(Pos2::new(text_left + text_width + 4.0, y - 6.0), vec2(12.0, 12.0));
                icons::paint(painter, area, icon, color);
            }
            components::focus_ring(ui, &response, -style::STROKE_FOCUS);
            match key {
                Some(key) if response.clicked() => self.sort = Some(Sort::clicked(self.sort, key)),
                Some(_) => {}
                None => {
                    egui::Popup::menu(&response).show(|ui| {
                        menu_start(ui);
                        menu_head(ui, None, &label);
                        egui::Frame::NONE
                            .inner_margin(egui::Margin { left: 8, right: 8, top: 4, bottom: 8 })
                            .show(ui, |ui| services_legend(ui, 304.0));
                    });
                }
            }
        }
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - style::STROKE_THIN / 2.0,
            Stroke::new(style::STROKE_THIN, theme.border.color32()),
        );
    }

    /// The "Estado: todos" button and its menu, with the count of each; a
    /// compact toolbar leaves only the value.
    fn state_filter_ui(&mut self, ui: &mut egui::Ui, catalog: &Catalog, compact: bool) {
        let theme = theme::current(ui.ctx());
        let width = if compact { STATE_FILTER_COMPACT } else { STATE_FILTER_WIDTH };
        let (rect, response) = ui.allocate_exact_size(vec2(width, style::CONTROL_HEIGHT), Sense::click());
        let short = self.state_filter.short();
        let hint = t!("catalog-state-filter-hint", state = short.as_str());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &hint));
        let response = response.on_hover_text(hint.clone());
        let painter = ui.painter();
        let fill = if response.hovered() { theme.hover } else { theme.raised };
        let radius = CornerRadius::same(style::RADIUS_M);
        painter.rect_filled(rect, radius, fill.color32());
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(style::STROKE_THIN, theme.border.color32()),
            StrokeKind::Inside,
        );
        let y = rect.center().y;
        let icon = style::ICON_SIZE_SMALL;
        let text = theme.text_strong.color32();
        let mut left = rect.left() + style::BUTTON_PADDING;
        if self.state_filter == StateFilter::All {
            let lead = Rect::from_min_size(Pos2::new(left, y - icon / 2.0), vec2(icon, icon));
            icons::paint(painter, lead, Icon::Activity, text);
            left += icon + style::BUTTON_GAP;
        } else {
            let dot = Pos2::new(left + style::STATE_DOT / 2.0, y);
            state_dot(painter, &theme, dot, self.state_filter.row_state());
            left += style::STATE_DOT + style::BUTTON_GAP;
        }
        let chevron = Rect::from_center_size(
            Pos2::new(rect.right() - style::BUTTON_PADDING - icon / 2.0, y),
            vec2(icon, icon),
        );
        icons::paint(painter, chevron, Icon::Down, text);
        let font = egui::FontId::new(style::TEXT_BODY, style::medium());
        if !compact {
            let label = painter.layout_no_wrap(t!("catalog-state-filter"), font.clone(), text);
            let width = label.size().x;
            painter.galley(Pos2::new(left, y - label.size().y / 2.0), label, text);
            left += width + style::BUTTON_GAP;
        }
        let galley = elided(painter, short, font, text, chevron.left() - style::BUTTON_GAP - left);
        painter.galley(Pos2::new(left, y - galley.size().y / 2.0), galley, text);
        components::focus_ring(ui, &response, style::FOCUS_OFFSET);
        let checks = &self.checks;
        let mut chosen = None;
        egui::Popup::menu(&response).show(|ui| {
            menu_start(ui);
            menu_head(ui, None, &t!("catalog-state-show"));
            for filter in StateFilter::ALL {
                let count = catalog.connections.iter().filter(|c| filter.admits(checks.state(&c.id))).count();
                let mark = if self.state_filter == filter { Icon::Check } else { Icon::Square };
                let item = match filter {
                    StateFilter::All => menu_item(t!("catalog-state-all")),
                    other => menu_item(state_text(other.row_state())).dot(other.row_state()),
                };
                if ui.add(item.icon(mark).count(count)).clicked() {
                    chosen = Some(filter);
                }
            }
        });
        if let Some(filter) = chosen {
            self.state_filter = filter;
        }
    }

    /// "2 ligadas, 1 fora do ar" and "Verificar estado" at the right of a
    /// named group header; the counts cover the connections right in it.
    #[allow(clippy::too_many_arguments)]
    fn group_check_ui(
        &self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        theme: &AppTheme,
        rect: Rect,
        min_left: f32,
        folder: &str,
        action: &mut Option<CatalogAction>,
    ) {
        let check = btn(t!("catalog-check-group")).ghost().small().icon(Icon::Refresh);
        let width = check.natural_width(ui);
        let button = Rect::from_min_size(
            Pos2::new(rect.right() - width, rect.center().y - style::CONTROL_HEIGHT_SMALL / 2.0),
            vec2(width, style::CONTROL_HEIGHT_SMALL),
        );
        let running = self.checks.progress.is_some();
        let hint = t!("catalog-check-group-hint", max = port_check::MAX_PARALLEL);
        if controls::place_enabled(ui, button, !running, check).on_hover_text(hint).clicked() {
            *action = Some(CatalogAction::CheckGroup(folder.to_string()));
        }
        let ids = catalog.connections.iter().filter(|c| c.folder == folder).map(|c| c.id.as_str());
        let summary = self
            .checks
            .summary(ids)
            .into_iter()
            .map(|(state, count)| match state {
                CheckState::Up => t!("catalog-sum-up", count = count),
                CheckState::SshOnly => t!("catalog-sum-ssh", count = count),
                CheckState::Down => t!("catalog-sum-down", count = count),
            })
            .collect::<Vec<_>>()
            .join(", ");
        let right = button.left() - style::SPACE_2;
        if summary.is_empty() || right <= min_left {
            return;
        }
        let painter = ui.painter_at(rect);
        let font = style::proportional(style::TEXT_CAPTION);
        let galley = elided(&painter, summary, font, theme.text_weak.color32(), right - min_left);
        let top = rect.center().y - galley.size().y / 2.0;
        painter.galley(Pos2::new(right - galley.size().x, top), galley, theme.text_weak.color32());
    }

    #[allow(clippy::too_many_arguments)]
    fn section_ui(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        theme: &AppTheme,
        folder: &str,
        count: usize,
        color_of: &dyn Fn(&str) -> Color32,
        action: &mut Option<CatalogAction>,
    ) {
        ui.add_space(style::SPACE_2);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), SECTION_HEIGHT), Sense::click());
        let closed = self.collapsed.contains(folder);
        let painter = ui.painter_at(rect.expand2(vec2(style::SPACE_1, 0.0)));
        painter.hline(
            rect.x_range(),
            rect.bottom() - style::STROKE_THIN / 2.0,
            Stroke::new(style::STROKE_THIN, theme.border.color32()),
        );
        // `.gt`: arrow, color, name and count, 8 apart, in a button 24 high.
        let y = rect.center().y;
        let icon = style::ICON_SIZE_SMALL;
        let chevron = Rect::from_min_size(Pos2::new(rect.left(), y - icon / 2.0), vec2(icon, icon));
        let dot = Rect::from_min_size(
            Pos2::new(chevron.right() + style::SPACE_2, y - SWATCH / 2.0),
            vec2(SWATCH, SWATCH),
        );
        let label = if folder.is_empty() { t!("catalog-ungrouped") } else { catalog.folder_label(folder) };
        let name =
            painter.layout_no_wrap(label, style::strong(style::TEXT_BODY), theme.text_strong.color32());
        let count = painter.layout_no_wrap(
            count.to_string(),
            style::monospace(style::TEXT_CAPTION),
            theme.text_weak.color32(),
        );
        let name_left = dot.right() + style::SPACE_2;
        let count_left = name_left + name.size().x + style::SPACE_2;
        let count_rect = Rect::from_min_size(Pos2::new(count_left, y - count.size().y / 2.0), count.size());
        if response.hovered() {
            let band = Rect::from_min_max(
                Pos2::new(rect.left() - style::SPACE_1, y - style::CONTROL_HEIGHT_SMALL / 2.0),
                Pos2::new(count_rect.right() + style::SPACE_1, y + style::CONTROL_HEIGHT_SMALL / 2.0),
            );
            painter.rect_filled(band, CornerRadius::same(style::RADIUS_M), theme.hover.color32());
        }
        icons::paint(
            &painter,
            chevron,
            if closed { Icon::Right } else { Icon::Down },
            theme.text_weak.color32(),
        );
        if folder.is_empty() {
            components::dashed_swatch(&painter, dot, theme.border_strong.color32());
        } else {
            painter.rect_filled(dot, CornerRadius::same(style::RADIUS_S), color_of(folder));
        }
        painter.galley(Pos2::new(name_left, y - name.size().y / 2.0), name, theme.text_strong.color32());
        painter.galley(count_rect.min, count, theme.text_weak.color32());
        if !folder.is_empty() {
            self.group_check_ui(
                ui,
                catalog,
                theme,
                rect,
                count_rect.right() + style::SPACE_6,
                folder,
                action,
            );
        }
        components::focus_ring(ui, &response, -style::STROKE_FOCUS);
        if response.clicked() {
            if closed {
                self.collapsed.remove(folder);
            } else {
                self.collapsed.insert(folder.to_string());
            }
        }
        self.drop_target(ui, &response, catalog, folder, action);
        if folder.is_empty() {
            return;
        }
        match catalog.team_of(folder) {
            Some(team) => {
                response.context_menu(|ui| team_group_menu(ui, catalog, team, folder, action));
            }
            None => {
                let color = color_of(folder);
                response.context_menu(|ui| self.group_menu(ui, catalog, folder, color, action));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn row_ui(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        theme: &AppTheme,
        columns: &[(Column, f32, f32)],
        connection: &Connection,
        state: RowState,
        visible: &[&Connection],
        color_of: &dyn Fn(&str) -> Color32,
        action: &mut Option<CatalogAction>,
    ) {
        let id = &connection.id;
        // The gap under the row is part of what it takes, so nothing else spaces the list.
        let (slot, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), style::ROW_HEIGHT + ROW_GAP),
            Sense::click_and_drag(),
        );
        let rect = Rect::from_min_size(slot.min, vec2(slot.width(), style::ROW_HEIGHT));
        let picked = self.picked.contains(id);
        let cursor = !self.quick_selected && self.selected.as_ref() == Some(id);
        if cursor && self.scroll_to_cursor {
            ui.scroll_to_rect(rect, None);
            self.scroll_to_cursor = false;
        }
        let over = response.contains_pointer();
        let painter = ui.painter_at(rect);
        let fill = if picked {
            theme.selection.color32()
        } else if over {
            theme.hover.color32()
        } else {
            Color32::TRANSPARENT
        };
        painter.rect_filled(rect, CornerRadius::same(style::RADIUS_M), fill);
        if cursor && ui.memory(|memory| memory.focused().is_none()) && self.picked.len() > 1 {
            painter.rect_stroke(
                rect,
                CornerRadius::same(style::RADIUS_M),
                Stroke::new(1.0, theme.accent.color32()),
                StrokeKind::Inside,
            );
        }
        let y = rect.center().y;
        let mut star_cell = Rect::NOTHING;
        let mut pick_cell = Rect::NOTHING;
        let mut open_clicked = false;
        let mut hint = (!connection.notes.is_empty()).then(|| connection.notes.clone());
        let pointer = ui.ctx().pointer_hover_pos().filter(|_| over);
        let text_color = theme.text.color32();
        let weak = theme.text_weak.color32();
        let caption = style::proportional(style::TEXT_CAPTION);
        for &(column, left, width) in columns {
            let cell =
                Rect::from_min_size(Pos2::new(rect.left() + left, rect.top()), vec2(width, rect.height()));
            let clip = painter.with_clip_rect(cell.intersect(rect));
            let at = Pos2::new(cell.left(), y);
            match column {
                Column::Pick => {
                    pick_cell = cell;
                    // As `.pickbox`: under the pointer, or while several are picked.
                    checkbox(ui, theme, cell, picked, over || self.picked.len() > 1);
                }
                Column::Star => {
                    star_cell = cell;
                    star(ui, theme, &painter, cell.center(), connection.favorite, pointer);
                }
                Column::Name => {
                    let noted = !connection.notes.is_empty();
                    let room = cell.width() - if noted { style::ICON_SIZE_SMALL + 6.0 } else { 0.0 };
                    let name = elided(
                        &clip,
                        connection.name.clone(),
                        style::strong(style::TEXT_BODY),
                        theme.text_strong.color32(),
                        room,
                    );
                    let name_width = name.size().x;
                    clip.galley(
                        Pos2::new(cell.left(), y - name.size().y / 2.0),
                        name,
                        theme.text_strong.color32(),
                    );
                    if noted {
                        let icon = Rect::from_min_size(
                            Pos2::new(cell.left() + name_width + 6.0, y - style::ICON_SIZE_SMALL / 2.0),
                            vec2(style::ICON_SIZE_SMALL, style::ICON_SIZE_SMALL),
                        );
                        icons::paint(&clip, icon, Icon::Info, weak);
                        if pointer.is_some_and(|pointer| icon.contains(pointer)) {
                            hint = Some(t!("catalog-has-notes"));
                        }
                    }
                }
                Column::Host => {
                    let jump = crate::target::Jump::resolve(&connection.ssh.jump, &catalog.connections);
                    let room = cell.width();
                    let host = elided(
                        &clip,
                        user_host(connection),
                        style::monospace(style::TEXT_CAPTION),
                        text_color,
                        if jump.is_some() { room * 0.6 } else { room },
                    );
                    let host_width = host.size().x;
                    clip.galley(Pos2::new(cell.left(), y - host.size().y / 2.0), host, text_color);
                    if let Some(jump) = jump {
                        let x = cell.left() + host_width + 6.0;
                        let badge = via_badge(&clip, theme, Pos2::new(x, y), &jump.label, cell.right() - x);
                        if pointer.is_some_and(|pointer| badge.contains(pointer)) {
                            hint = Some(t!(
                                "catalog-via-hint",
                                label = jump.label.clone(),
                                host = jump.host.clone(),
                                port = jump.port
                            ));
                        }
                    }
                }
                Column::Group => {
                    let swatch = Rect::from_min_size(at - vec2(0.0, SWATCH / 2.0), vec2(SWATCH, SWATCH));
                    let label = if connection.folder.is_empty() {
                        components::dashed_swatch(&clip, swatch, theme.border_strong.color32());
                        t!("catalog-ungrouped")
                    } else {
                        let color = color_of(&connection.folder);
                        clip.rect_filled(swatch, CornerRadius::same(style::RADIUS_S), color);
                        catalog.folder_label(&connection.folder)
                    };
                    let text = elided(&clip, label, caption.clone(), text_color, cell.width() - SWATCH - 6.0);
                    clip.galley(Pos2::new(swatch.right() + 6.0, y - text.size().y / 2.0), text, text_color);
                }
                Column::State => state_cell(&clip, theme, at, state, text_color),
                Column::Tags => {
                    let mut x = cell.left();
                    for tag in &connection.tags {
                        let tag = clip.layout_no_wrap(format!("#{tag}"), caption.clone(), weak);
                        let width = tag.size().x;
                        clip.galley(Pos2::new(x, y - tag.size().y / 2.0), tag, weak);
                        x += width + 6.0;
                    }
                }
                Column::Services => {
                    let glyph = services_glyph(&clip, theme, at, connection.services);
                    if pointer.is_some_and(|pointer| glyph.contains(pointer)) {
                        hint = Some(services_text(connection.services));
                    }
                }
                Column::LastUsed => {
                    let galley =
                        elided(&clip, last_used(connection.last_used), caption.clone(), weak, cell.width());
                    let corner = Pos2::new(cell.right() - galley.size().x, y - galley.size().y / 2.0);
                    clip.galley(corner, galley, weak);
                }
                Column::Open => {
                    // As `.open-btn`: on the row under the pointer and on the
                    // picked ones; with a session open, a double click goes
                    // to its tab instead.
                    if !(over || picked) || state.is_session() {
                        continue;
                    }
                    let open = btn(t!("catalog-tile-open")).small();
                    let width = open.natural_width(ui);
                    let button = Rect::from_min_size(
                        Pos2::new(cell.right() - width, y - style::CONTROL_HEIGHT_SMALL / 2.0),
                        vec2(width, style::CONTROL_HEIGHT_SMALL),
                    );
                    open_clicked = controls::place(ui, button, open).clicked();
                }
            }
        }
        components::focus_ring(ui, &response, -style::STROKE_FOCUS);
        let response = match hint {
            Some(hint) => response.on_hover_text(hint),
            None => response,
        };
        if open_clicked {
            *action = Some(CatalogAction::Open(id.clone()));
        }
        self.item_interaction(
            ui, catalog, connection, &response, picked, star_cell, pick_cell, visible, action,
        );
    }

    /// Click, drag and menu of a row or tile, the same in the List and the Grid.
    #[allow(clippy::too_many_arguments)]
    fn item_interaction(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        connection: &Connection,
        response: &egui::Response,
        picked: bool,
        star_cell: Rect,
        pick_cell: Rect,
        visible: &[&Connection],
        action: &mut Option<CatalogAction>,
    ) {
        let id = &connection.id;
        // A read-only team connection stays where it is, as in the mockup.
        if response.drag_started() && !catalog.read_only(&connection.folder) {
            let ids = if picked { self.picked.iter().cloned().collect() } else { vec![id.clone()] };
            response.dnd_set_drag_payload(Payload::Connections(ids));
        }
        if response.clicked() {
            let pointer = response.interact_pointer_pos().unwrap_or_default();
            let modifiers = ui.input(|input| input.modifiers);
            if star_cell.contains(pointer) {
                *action = Some(CatalogAction::Favorite(vec![id.clone()], !connection.favorite));
            } else if pick_cell.contains(pointer) || modifiers.command {
                if !self.picked.remove(id) {
                    self.picked.insert(id.clone());
                }
                self.anchor = Some(id.clone());
            } else if modifiers.shift {
                self.pick_range(visible, id);
            } else {
                self.picked = BTreeSet::from([id.clone()]);
                self.anchor = Some(id.clone());
            }
            self.selected = Some(id.clone());
            self.quick_selected = false;
        }
        if response.double_clicked()
            && !star_cell.contains(response.interact_pointer_pos().unwrap_or_default())
        {
            *action = Some(CatalogAction::Open(id.clone()));
        }
        if response.secondary_clicked() {
            self.move_query.clear();
            if !picked {
                self.picked = BTreeSet::from([id.clone()]);
                self.selected = Some(id.clone());
            }
        }
        // The search of the move list takes clicks, so only a click outside
        // closes the multiple selection's menu, which is that list alone.
        let close = if self.picked.len() > 1 {
            egui::PopupCloseBehavior::CloseOnClickOutside
        } else {
            egui::PopupCloseBehavior::CloseOnClick
        };
        egui::Popup::context_menu(response).close_behavior(close).show(|ui| {
            // As `rowMenu`: on a multiple selection, the menu that moves it.
            if self.picked.len() > 1 {
                if let Some(folder) = move_menu(ui, catalog, self.picked.len(), &mut self.move_query) {
                    *action = Some(self.batch_action(BatchAction::Move(folder)));
                    ui.close();
                }
            } else {
                self.connection_menu(ui, catalog, connection, action);
            }
        });
    }

    /// `rowMenu` of the mockup for one connection.
    fn connection_menu(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        connection: &Connection,
        action: &mut Option<CatalogAction>,
    ) {
        let id = &connection.id;
        if let Some(team) = catalog.team_of(&connection.folder) {
            read_only_menu(ui, team, connection, action);
            return;
        }
        let keys = shortcuts::current(ui.ctx());
        menu_start(ui);
        if ui.add(menu_item(t!("catalog-open")).icon(Icon::Open).key(t!("catalog-key-enter"))).clicked() {
            *action = Some(CatalogAction::Open(id.clone()));
        }
        let services = connection.services;
        let none = crate::catalog::Services { sftp: false, vnc: false, ssh: false };
        if services.vnc
            && services.uses_ssh_login()
            && ui.add(menu_item(t!("catalog-open-screen")).icon(Icon::Monitor)).clicked()
        {
            *action =
                Some(CatalogAction::OpenOnly(id.clone(), crate::catalog::Services { vnc: true, ..none }));
        }
        if services.ssh
            && (services.vnc || services.sftp)
            && ui.add(menu_item(t!("catalog-open-terminal")).icon(Icon::Terminal)).clicked()
        {
            *action =
                Some(CatalogAction::OpenOnly(id.clone(), crate::catalog::Services { ssh: true, ..none }));
        }
        if services.sftp
            && (services.vnc || services.ssh)
            && ui.add(menu_item(t!("catalog-open-files")).icon(Icon::Folder)).clicked()
        {
            *action =
                Some(CatalogAction::OpenOnly(id.clone(), crate::catalog::Services { sftp: true, ..none }));
        }
        if ui.add(menu_item(t!("team-copy-host")).icon(Icon::Copy)).clicked() {
            *action = Some(CatalogAction::CopyHost(connection.host.clone()));
        }
        let screen = menu_item(t!("catalog-check-screen")).icon(Icon::Refresh);
        if services.vnc && ui.add_enabled(self.checks.progress.is_none(), screen).clicked() {
            *action = Some(CatalogAction::CheckScreen(id.clone()));
        }
        menu_separator(ui);
        if ui.add(menu_item(t!("catalog-edit")).icon(Icon::Edit).key(keys.text(Action::Edit))).clicked() {
            *action = Some(CatalogAction::Edit(id.clone()));
        }
        if ui.add(menu_item(t!("catalog-duplicate")).icon(Icon::Copy)).clicked() {
            *action = Some(CatalogAction::Duplicate(id.clone()));
        }
        let favorite = if connection.favorite { t!("catalog-unfavorite") } else { t!("catalog-favorite") };
        if ui.add(menu_item(favorite).icon(Icon::Star)).clicked() {
            *action = Some(CatalogAction::Favorite(vec![id.clone()], !connection.favorite));
        }
        menu_separator(ui);
        // A submenu, so that Delete stays in reach with dozens of groups.
        let moving = ui.add(menu_item(t!("catalog-move-to-group")).icon(Icon::Folder).submenu());
        let config = egui::containers::menu::MenuConfig::new()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        egui::containers::menu::SubMenu::new().config(config).show(ui, &moving, |ui| {
            menu_start(ui);
            if let Some(folder) = group_picker(ui, catalog, &connection.folder, &mut self.move_query) {
                *action = Some(CatalogAction::Move(vec![id.clone()], folder));
                ui.close();
            }
        });
        menu_separator(ui);
        let delete = menu_item(t!("catalog-delete")).icon(Icon::Trash).danger().key(t!("catalog-key-delete"));
        if ui.add(delete).clicked() {
            *action = Some(CatalogAction::Delete(vec![id.clone()]));
        }
    }

    fn batch_action(&mut self, batch: BatchAction) -> CatalogAction {
        let ids: Vec<String> = self.picked.iter().cloned().collect();
        match batch {
            BatchAction::Open => CatalogAction::OpenMany(ids),
            BatchAction::Wall => CatalogAction::Wall(ids),
            BatchAction::Check(folder) => CatalogAction::CheckGroup(folder),
            BatchAction::Move(folder) => CatalogAction::Move(ids, folder),
            BatchAction::Favorite(on) => CatalogAction::Favorite(ids, on),
            BatchAction::Delete => CatalogAction::Delete(ids),
            BatchAction::Inherit => CatalogAction::InheritCredentials(ids),
        }
    }

    /// `.batchbar`: the actions on several picked connections, afloat at
    /// the middle of the foot of `body`.
    fn batch_ui(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        theme: &AppTheme,
        body: Rect,
        action: &mut Option<CatalogAction>,
    ) {
        let count = self.picked.len();
        let picked: Vec<&Connection> = self.picked.iter().filter_map(|id| catalog.get(id)).collect();
        let has_vnc = self.picked_have_vnc(catalog);
        // "Verificar estado" checks the whole group, when all are in the same one.
        let group = picked
            .first()
            .map(|first| first.folder.as_str())
            .filter(|folder| !folder.is_empty() && picked.iter().all(|c| c.folder == *folder));
        let all_favorite = picked.iter().all(|c| c.favorite);
        let own_login = picked.iter().any(|c| !c.inherit && !c.folder.is_empty());
        let small = |text: String, icon: Icon| btn(text).small().icon(icon);
        let open = || small(t!("catalog-open-many", count = count), Icon::Open);
        let wall = || small(t!("wall-batch"), Icon::Wall);
        let check = || small(t!("catalog-check-group"), Icon::Refresh);
        let moving = || small(t!("catalog-move-to-folder"), Icon::Move);
        let delete = || small(t!("catalog-delete"), Icon::Trash).danger();
        let label = ui.painter().layout_no_wrap(
            t!("catalog-picked", count = count),
            style::strong(style::TEXT_BODY),
            theme.text_strong.color32(),
        );
        let gap = 6.0;
        let mut width = style::SPACE_3 + label.size().x + style::SPACE_1 + gap;
        width += open().natural_width(ui) + gap;
        if has_vnc {
            width += wall().natural_width(ui) + gap;
        }
        if group.is_some() {
            width += check().natural_width(ui) + gap;
        }
        width += moving().natural_width(ui) + gap + delete().natural_width(ui) + gap;
        width += 2.0 * style::CONTROL_HEIGHT_SMALL + gap + style::SPACE_2 + 2.0 * style::STROKE_THIN;
        let width = width.min(body.width());
        let bar = Rect::from_min_size(
            Pos2::new(body.center().x - width / 2.0, body.bottom() - style::SPACE_4 - BATCH_HEIGHT),
            vec2(width, BATCH_HEIGHT),
        );
        // What is under the bar takes no click through its gaps.
        ui.interact(bar, ui.scope_id().with("batch-bar"), Sense::click());
        ui.painter().rect(
            bar,
            CornerRadius::same(style::RADIUS_L),
            theme.surface.color32(),
            Stroke::new(style::STROKE_THIN, theme.border_strong.color32()),
            StrokeKind::Inside,
        );
        let inner = Rect::from_min_max(
            Pos2::new(bar.left() + style::STROKE_THIN + style::SPACE_3, bar.top()),
            Pos2::new(bar.right() - style::STROKE_THIN - style::SPACE_2, bar.bottom()),
        );
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(layout));
        let ui = &mut ui;
        ui.set_clip_rect(bar.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing.x = gap;
        let mut chosen = None;
        let (label_rect, _) =
            ui.allocate_exact_size(vec2(label.size().x + style::SPACE_1, BATCH_HEIGHT), Sense::hover());
        ui.painter().galley(
            Pos2::new(label_rect.left(), label_rect.center().y - label.size().y / 2.0),
            label,
            theme.text_strong.color32(),
        );
        if ui.add(open()).clicked() {
            chosen = Some(BatchAction::Open);
        }
        if has_vnc
            && ui.add(wall()).on_hover_text(t!("wall-batch-hint", max = crate::wall::WALL_MAX)).clicked()
        {
            chosen = Some(BatchAction::Wall);
        }
        if let Some(group) = group {
            let hint = t!("catalog-check-picked-hint", group = catalog.folder_label(group));
            let running = self.checks.progress.is_some();
            if ui.add_enabled(!running, check()).on_hover_text(hint).clicked() {
                chosen = Some(BatchAction::Check(group.to_string()));
            }
        }
        let moved = ui.add(moving());
        if moved.clicked() {
            self.move_query.clear();
        }
        egui::Popup::menu(&moved).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            if let Some(folder) = move_menu(ui, catalog, count, &mut self.move_query) {
                chosen = Some(BatchAction::Move(folder));
                ui.close();
            }
        });
        if ui.add(delete()).clicked() {
            chosen = Some(BatchAction::Delete);
        }
        let more = ui.add(icon_btn(Icon::More, t!("catalog-batch-more")).small());
        egui::Popup::menu(&more).show(|ui| {
            menu_start(ui);
            if ui.add(menu_item(t!("catalog-tags")).icon(Icon::Edit)).clicked() {
                self.ask_tags(self.picked.iter().cloned().collect());
            }
            let favorite = if all_favorite { t!("catalog-unfavorite") } else { t!("catalog-favorite") };
            if ui.add(menu_item(favorite).icon(Icon::Star)).clicked() {
                chosen = Some(BatchAction::Favorite(!all_favorite));
            }
            if own_login
                && ui
                    .add(menu_item(t!("catalog-inherit-credentials")).icon(Icon::Key))
                    .on_hover_text(t!("catalog-inherit-credentials-hint"))
                    .clicked()
            {
                chosen = Some(BatchAction::Inherit);
            }
        });
        if ui.add(icon_btn(Icon::X, t!("catalog-clear-picked")).ghost().small()).clicked() {
            self.clear_picked();
        }
        if let Some(chosen) = chosen {
            *action = Some(self.batch_action(chosen));
        }
    }

    fn picked_have_vnc(&self, catalog: &Catalog) -> bool {
        self.picked.iter().filter_map(|id| catalog.get(id)).any(|connection| connection.services.vnc)
    }

    /// Shows the group an import went to, `""` for the whole catalog.
    pub fn show_imported(&mut self, folder: String) {
        self.filter = if folder.is_empty() { Filter::All } else { Filter::Group(folder) };
        self.imported();
    }

    /// Drops the rows picked before an import: they would keep the batch
    /// bar offering actions on connections that have nothing to do with it.
    pub fn imported(&mut self) {
        self.clear_selection();
        self.anchor = None;
    }

    #[cfg(test)]
    pub fn picked(&self) -> &BTreeSet<String> {
        &self.picked
    }

    /// Drops the picked set after a batch action that leaves the catalog.
    pub fn clear_selection(&mut self) {
        self.picked.clear();
        self.selected = None;
    }

    fn clear_picked(&mut self) {
        self.picked = self.selected.iter().cloned().collect();
    }

    fn pick_range(&mut self, visible: &[&Connection], id: &str) {
        let position = |id: &str| visible.iter().position(|connection| connection.id == id);
        let (Some(to), Some(from)) =
            (position(id), self.anchor.as_deref().and_then(position).or(position(id)))
        else {
            return;
        };
        let (start, end) = (from.min(to), from.max(to));
        self.picked = visible[start..=end].iter().map(|connection| connection.id.clone()).collect();
    }

    fn keys(
        &mut self,
        ctx: &egui::Context,
        visible: &[&Connection],
        quick: Option<QuickTarget>,
        search_id: Option<egui::Id>,
    ) -> Option<CatalogAction> {
        let focused = ctx.memory(|memory| memory.focused());
        let in_search = focused.is_some() && focused == search_id;
        // Another text field (rename, new group) has the keys.
        if self.renaming.is_some() || self.new_folder.is_some() {
            return None;
        }
        if std::mem::take(&mut self.find_next)
            && let Some(id) = search_id
        {
            ctx.memory_mut(|memory| memory.request_focus(id));
        }
        // Ctrl+N edits no text, so it works from any focused widget.
        let keys = shortcuts::current(ctx);
        if ctx.input_mut(|input| keys.pressed(input, Action::New)) {
            return Some(CatalogAction::New);
        }
        if focused.is_some() && !in_search && ctx.egui_wants_keyboard_input() {
            return None;
        }
        let shift = Modifiers::SHIFT;
        let (find, rail) = ctx.input_mut(|input| {
            (
                input.consume_key(Modifiers::COMMAND, Key::F) || keys.pressed(input, Action::Search),
                keys.pressed(input, Action::Sidebar),
            )
        });
        if find && let Some(id) = search_id {
            ctx.memory_mut(|memory| memory.request_focus(id));
            // The search takes the focus only on the next frame; what was
            // typed in this one would reach no field.
            if !in_search {
                ctx.input(|input| {
                    for event in &input.events {
                        if let egui::Event::Text(text) = event {
                            self.query.push_str(text);
                        }
                    }
                });
            }
        }
        if rail {
            self.rail = !self.rail;
        }
        let grid = self.home == Home::Grid;
        let (left, right) = ctx.input_mut(|input| {
            if !grid || in_search {
                return (false, false);
            }
            (
                input.consume_key(Modifiers::NONE, Key::ArrowLeft),
                input.consume_key(Modifiers::NONE, Key::ArrowRight),
            )
        });
        // In the search, Home and End move the text cursor.
        let (first, last) = ctx.input_mut(|input| {
            if in_search {
                return (false, false);
            }
            (input.consume_key(Modifiers::NONE, Key::Home), input.consume_key(Modifiers::NONE, Key::End))
        });
        let (enter, up, down, up_extend, down_extend, escape) = ctx.input_mut(|input| {
            (
                input.consume_key(Modifiers::NONE, Key::Enter),
                input.consume_key(Modifiers::NONE, Key::ArrowUp),
                input.consume_key(Modifiers::NONE, Key::ArrowDown),
                input.consume_key(shift, Key::ArrowUp),
                input.consume_key(shift, Key::ArrowDown),
                // The first Esc only closes an open menu, as in the mockup.
                !self.menu_was_open && input.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        let index = visible.iter().position(|connection| Some(&connection.id) == self.selected.as_ref());
        let step = |index: usize| visible.get(index).map(|connection| connection.id.clone());
        let mut horizontal = None;
        if first || last {
            horizontal = (!visible.is_empty()).then(|| if first { 0 } else { visible.len() - 1 });
        } else if let (false, Some(index)) = (self.quick_selected, index) {
            if right {
                horizontal = Some((index + 1).min(visible.len().saturating_sub(1)));
            } else if left {
                horizontal = Some(index.saturating_sub(1));
            }
        }
        let vertical_grid = |down: bool| {
            let from = self.selected.as_deref()?;
            let id = self.grid_vertical(from, down)?;
            visible.iter().position(|connection| connection.id == id)
        };
        if up || down || up_extend || down_extend || horizontal.is_some() {
            let going_down = down || down_extend;
            let was_quick = self.quick_selected;
            let next = match (self.quick_selected, index) {
                _ if horizontal.is_some() => horizontal,
                // Leaving the search lands on the cursor, as `searchKey` in the mockup.
                (true, _) if down && in_search => None,
                (false, index) if down && in_search => Some(index.unwrap_or(0)),
                (true, _) if down || down_extend => Some(0),
                (true, _) => None,
                (false, Some(index)) if grid && !in_search && vertical_grid(going_down).is_some() => {
                    let _ = index;
                    vertical_grid(going_down)
                }
                (false, Some(_)) if grid && going_down => None,
                (false, Some(_)) if grid && quick.is_some() => {
                    self.quick_selected = true;
                    None
                }
                (false, Some(_)) if grid => None,
                (false, Some(0)) if (up || up_extend) && quick.is_some() => {
                    self.quick_selected = true;
                    None
                }
                (false, Some(index)) if down || down_extend => {
                    Some((index + 1).min(visible.len().saturating_sub(1)))
                }
                (false, Some(0)) if up => None,
                (false, Some(index)) => Some(index.saturating_sub(1)),
                (false, None) => Some(0),
            };
            // Up past the first item goes back to the search, as `moveSel`.
            if up
                && !in_search
                && next.is_none()
                && (was_quick || !self.quick_selected)
                && let Some(id) = search_id
            {
                ctx.memory_mut(|memory| memory.request_focus(id));
            }
            if (down || down_extend) && in_search {
                ctx.memory_mut(|memory| memory.surrender_focus(search_id.unwrap_or(egui::Id::NULL)));
            }
            if let Some(next) = next.and_then(step) {
                self.quick_selected = false;
                self.selected = Some(next.clone());
                if up_extend || down_extend {
                    self.pick_range(visible, &next);
                } else {
                    self.picked = BTreeSet::from([next.clone()]);
                    self.anchor = Some(next);
                }
                self.scroll_to_cursor = true;
            }
        }
        if escape {
            if self.picked.len() > 1 {
                self.clear_picked();
            } else if !self.query.is_empty() {
                self.query.clear();
            } else if in_search {
                ctx.memory_mut(|memory| memory.surrender_focus(search_id.unwrap_or(egui::Id::NULL)));
            }
        }
        if enter {
            if self.quick_selected {
                return quick.map(CatalogAction::QuickConnect);
            }
            if self.picked.len() > 1 {
                return Some(CatalogAction::OpenMany(self.picked.iter().cloned().collect()));
            }
            return self.selected.clone().map(CatalogAction::Open);
        }
        if in_search {
            return None;
        }
        let (all, edit, delete, undo, space) = ctx.input_mut(|input| {
            (
                keys.pressed(input, Action::SelectAll),
                keys.pressed(input, Action::Edit),
                input.consume_key(Modifiers::NONE, Key::Delete),
                keys.pressed(input, Action::Undo),
                input.consume_key(Modifiers::NONE, Key::Space),
            )
        });
        if all {
            self.picked = visible.iter().map(|connection| connection.id.clone()).collect();
        }
        if space
            && let Some(id) = &self.selected
            && !self.picked.remove(id)
        {
            self.picked.insert(id.clone());
        }
        if edit
            && self.picked.len() <= 1
            && let Some(connection) = visible.iter().find(|c| Some(&c.id) == self.selected.as_ref())
        {
            return Some(CatalogAction::Edit(connection.id.clone()));
        }
        if delete && !self.picked.is_empty() {
            return Some(CatalogAction::Delete(self.picked.iter().cloned().collect()));
        }
        if undo {
            return Some(CatalogAction::Undo);
        }
        None
    }
}

enum BatchAction {
    Open,
    Wall,
    /// "Verificar estado" of the group all the picked ones are in.
    Check(String),
    Move(String),
    Favorite(bool),
    Delete,
    /// The picked connections follow the credentials of their groups.
    Inherit,
}

fn drop_allowed(catalog: &Catalog, payload: &Payload, folder: &str) -> bool {
    match payload {
        Payload::Connections(ids) => catalog_list::can_drop_connections(catalog, ids, folder),
        Payload::Group(path) => catalog_list::can_drop_group(catalog, path, folder),
    }
}

/// What dropping `payload` on `folder` does: the move, the reason a team
/// catalog refuses it, or nothing.
fn drop_action(catalog: &Catalog, payload: &Payload, folder: &str) -> Option<CatalogAction> {
    if !drop_allowed(catalog, payload, folder) {
        return catalog_list::drop_denied(catalog, matches!(payload, Payload::Group(_)), folder)
            .map(CatalogAction::Denied);
    }
    Some(match payload {
        Payload::Connections(ids) => CatalogAction::Move(ids.clone(), folder.to_string()),
        Payload::Group(path) => CatalogAction::MoveGroup(path.clone(), folder.to_string()),
    })
}

/// The menu of a read-only team connection (`connMenu` of the mockup):
/// what reads it, and the copy that makes it the user's own.
fn read_only_menu(
    ui: &mut egui::Ui,
    team: &crate::team::Source,
    connection: &Connection,
    action: &mut Option<CatalogAction>,
) {
    let id = &connection.id;
    menu_start(ui);
    menu_head(ui, Some(Icon::Lock), &t!("team-menu-head", team = team.name.as_str()));
    if ui.add(menu_item(t!("catalog-open")).icon(Icon::Open).key(t!("catalog-key-enter"))).clicked() {
        *action = Some(CatalogAction::Open(id.clone()));
    }
    if ui.add(menu_item(t!("team-copy-host")).icon(Icon::Copy)).clicked() {
        *action = Some(CatalogAction::CopyHost(connection.host.clone()));
    }
    if ui.add(menu_item(t!("team-view-data")).icon(Icon::Edit)).clicked() {
        *action = Some(CatalogAction::Edit(id.clone()));
    }
    let favorite = if connection.favorite { t!("catalog-unfavorite") } else { t!("catalog-favorite") };
    if ui.add(menu_item(favorite).icon(Icon::Star)).clicked() {
        *action = Some(CatalogAction::Favorite(vec![id.clone()], !connection.favorite));
    }
    menu_separator(ui);
    if ui.add(menu_item(t!("team-copy-to-mine")).icon(Icon::Copy)).clicked() {
        *action = Some(CatalogAction::CopyToMine(id.clone()));
    }
    menu_hint(ui, &t!("team-ro-menu-hint"));
}

/// `teamFolderMenu` of the mockup: what reads the group, the sync of its
/// team and the permission; renaming, moving and deleting stay out.
fn team_group_menu(
    ui: &mut egui::Ui,
    catalog: &Catalog,
    team: &crate::team::Source,
    folder: &str,
    action: &mut Option<CatalogAction>,
) {
    let inside: Vec<&Connection> = catalog.connections.iter().filter(|c| c.in_folder(folder)).collect();
    menu_start(ui);
    menu_head(ui, None, &catalog.folder_label(folder));
    let open_all = menu_item(t!("team-open-all", count = inside.len())).icon(Icon::Open);
    if ui.add_enabled(!inside.is_empty(), open_all).clicked() {
        *action = Some(CatalogAction::OpenMany(inside.iter().map(|c| c.id.clone()).collect()));
    }
    let check = menu_item(t!("team-check-group", count = inside.len())).icon(Icon::Refresh);
    if ui.add_enabled(!inside.is_empty(), check).clicked() {
        *action = Some(CatalogAction::CheckGroup(folder.to_string()));
    }
    let multi = menu_item(t!("multi-group-menu")).icon(Icon::Many);
    if ui.add_enabled(inside.iter().any(|c| c.services.ssh), multi).clicked() {
        *action = Some(CatalogAction::Multi(Some(folder.to_string())));
    }
    let wall = menu_item(t!("team-wall-group")).icon(Icon::Wall);
    if ui.add_enabled(inside.iter().any(|c| c.services.vnc), wall).clicked() {
        let ids = inside.iter().filter(|c| c.services.vnc).map(|c| c.id.clone()).collect();
        *action = Some(CatalogAction::Wall(ids));
    }
    if ui.add(menu_item(t!("group-credential-menu")).icon(Icon::Key)).clicked() {
        *action = Some(CatalogAction::GroupCredential(folder.to_string()));
    }
    view_only_item(ui, catalog, folder, action);
    menu_separator(ui);
    let sync = menu_item(t!("team-sync-now", team = team.name.as_str())).icon(Icon::Refresh);
    if ui.add(sync).clicked() {
        *action = Some(CatalogAction::SyncTeam(team.id.clone()));
    }
    egui::Frame::NONE.inner_margin(egui::Margin { left: 30, right: 8, top: 0, bottom: 6 }).show(ui, |ui| {
        ui.label(egui::RichText::new(t!("team-ro-short")).size(style::TEXT_CAPTION).weak())
            .on_hover_text(t!("team-ro-group-hint"))
    });
}

/// "Abrir em Só ver" of a group. Marked on a parent group, it shows marked
/// and fixed here, as the subgroups take it. On a team group it stays in
/// this catalog alone: it protects this person's sessions, not the team's.
fn view_only_item(ui: &mut egui::Ui, catalog: &Catalog, folder: &str, action: &mut Option<CatalogAction>) {
    let own = catalog.view_only_folders.contains(folder);
    let from_parent = !own && catalog.folder_view_only(folder);
    let on = own || from_parent;
    let item = menu_item(t!("catalog-group-view-only")).icon(if on { Icon::Check } else { Icon::Square });
    let response = ui.add_enabled(!from_parent, item);
    if response.clicked() {
        *action = Some(CatalogAction::GroupViewOnly(folder.to_string(), !own));
    }
    if from_parent {
        menu_hint(ui, &t!("catalog-group-view-only-parent"));
    }
}

/// `batchMoveMenu`: the user's groups with their colors and, after a line,
/// "Sem grupo". Returns the group picked.
fn move_menu(ui: &mut egui::Ui, catalog: &Catalog, count: usize, query: &mut String) -> Option<String> {
    menu_start(ui);
    menu_head(ui, None, &t!("catalog-move-many", count = count));
    group_picker(ui, catalog, "", query)
}

/// Height of the list of groups to move to: about ten rows, so the menu
/// fits a laptop screen with any number of groups.
const MOVE_LIST_HEIGHT: f32 = 10.0 * style::ROW_HEIGHT;

/// The groups to move to, except `current` and team groups: a search that
/// filters them by label and a list that scrolls past ten rows. Enter picks
/// the first one found. Returns the group picked, `""` for no group.
fn group_picker(ui: &mut egui::Ui, catalog: &Catalog, current: &str, query: &mut String) -> Option<String> {
    let color_of = group_colors(ui, catalog);
    let mut found: Vec<(String, String)> = catalog
        .folders
        .iter()
        .filter(|folder| *folder != current && catalog.team_of(folder).is_none())
        .map(|folder| (folder.clone(), catalog.folder_label(folder)))
        .filter(|(_, label)| label_matches(label, query))
        .collect();
    if !current.is_empty() && label_matches(&t!("catalog-ungrouped"), query) {
        found.push((String::new(), t!("catalog-ungrouped")));
    }
    let mut chosen = None;
    egui::Frame::NONE.inner_margin(egui::Margin::same(style::SPACE_1 as i8)).show(ui, |ui| {
        let edit = egui::TextEdit::singleline(query).hint_text(t!("catalog-move-search"));
        let enter = ui.input(|input| input.key_pressed(Key::Enter));
        let field = components::small_field(ui, edit, MENU_SEARCH_WIDTH);
        if enter && (field.has_focus() || field.lost_focus()) {
            chosen = found.first().map(|(folder, _)| folder.clone());
        } else if ui.memory(|memory| memory.focused().is_none()) {
            field.request_focus();
        }
    });
    if found.is_empty() {
        menu_hint(ui, &t!("catalog-move-none"));
        return chosen;
    }
    egui::ScrollArea::vertical().max_height(MOVE_LIST_HEIGHT).show(ui, |ui| {
        for (folder, label) in &found {
            let mark = if folder.is_empty() { Mark::NoGroup } else { Mark::Swatch(color_of(folder)) };
            if ui.add(menu_item(label.as_str()).mark(mark)).clicked() {
                chosen = Some(folder.clone());
            }
        }
    });
    if chosen.is_some() {
        query.clear();
    }
    chosen
}

/// Width of the search field atop the move list, the menu less its margins.
const MENU_SEARCH_WIDTH: f32 = controls::MENU_WIDTH - 2.0 * style::SPACE_1;

/// Whether `label` holds every word of `query`, ignoring case.
fn label_matches(label: &str, query: &str) -> bool {
    let label = label.to_lowercase();
    query.split_whitespace().all(|word| label.contains(&word.to_lowercase()))
}

/// Space between two columns of the List and at the ends of a row, as
/// `.row { gap: 8px; padding: 0 4px }`.
const LIST_GAP: f32 = 8.0;
const LIST_PADDING: f32 = 4.0;

/// The columns of the List with where each starts in the row and how wide
/// it is, as the grid of the mockup: `24 24 1.2fr 1.6fr 1fr 80 92 88`, plus
/// Grupo (`1fr`) in a flat list and Tags (`.7fr`) from 900 points of body.
/// The shared ones keep their least widths; Last use leaves below 640.
fn columns(width: f32, flat: bool) -> Vec<(Column, f32, f32)> {
    // (column, fixed width or share, least width)
    let mut tracks = vec![
        (Column::Pick, 24.0, None),
        (Column::Star, 24.0, None),
        (Column::Name, 1.2, Some(120.0)),
        (Column::Host, 1.6, Some(150.0)),
    ];
    if flat {
        tracks.push((Column::Group, 1.0, Some(100.0)));
    }
    tracks.push((Column::State, 1.0, Some(128.0)));
    if width + 2.0 * style::SPACE_4 >= 900.0 {
        tracks.push((Column::Tags, 0.7, Some(80.0)));
    }
    tracks.push((Column::Services, 80.0, None));
    if width >= 640.0 {
        tracks.push((Column::LastUsed, 92.0, None));
    }
    tracks.push((Column::Open, 88.0, None));
    let fixed: f32 = tracks.iter().filter(|(_, _, least)| least.is_none()).map(|(_, width, _)| width).sum();
    let gaps = LIST_GAP * (tracks.len() - 1) as f32;
    let mut free = (width - 2.0 * LIST_PADDING - gaps - fixed).max(0.0);
    // A share below its least width takes the least and leaves the rest to the others.
    let mut widths: Vec<Option<f32>> =
        tracks.iter().map(|(_, width, least)| least.is_none().then_some(*width)).collect();
    loop {
        let shares: f32 = tracks
            .iter()
            .zip(&widths)
            .filter(|(_, width)| width.is_none())
            .map(|((_, share, _), _)| share)
            .sum();
        let unit = if shares > 0.0 { free / shares } else { 0.0 };
        let short = tracks.iter().zip(&widths).position(|((_, share, least), width)| {
            width.is_none() && least.is_some_and(|least| share * unit < least)
        });
        match short {
            Some(index) => {
                let least = tracks[index].2.unwrap_or_default();
                widths[index] = Some(least);
                free = (free - least).max(0.0);
            }
            None => {
                for ((_, share, _), width) in tracks.iter().zip(&mut widths) {
                    width.get_or_insert(share * unit);
                }
                break;
            }
        }
    }
    let mut left = LIST_PADDING;
    tracks
        .iter()
        .zip(widths)
        .map(|((column, _, _), width)| {
            let width = width.unwrap_or_default();
            let placed = (*column, left, width);
            left += width + LIST_GAP;
            placed
        })
        .collect()
}

pub(crate) fn checkbox(ui: &egui::Ui, theme: &AppTheme, cell: Rect, on: bool, shown: bool) {
    if !shown {
        return;
    }
    let rect = Rect::from_center_size(cell.center(), vec2(14.0, 14.0));
    let painter = ui.painter();
    if on {
        painter.rect_filled(rect, CornerRadius::same(style::RADIUS_S), theme.accent_fill.color32());
        icons::paint(painter, rect.shrink(1.0), Icon::Check, theme.on_accent.color32());
    } else {
        painter.rect_stroke(
            rect,
            CornerRadius::same(style::RADIUS_S),
            Stroke::new(style::STROKE_THIN, theme.border_strong.color32()),
            StrokeKind::Inside,
        );
    }
}

/// "via X" after the host: the `route` icon and the jump, weak, as `.via`.
fn via_badge(painter: &egui::Painter, theme: &AppTheme, left_center: Pos2, label: &str, room: f32) -> Rect {
    let color = theme.text_weak.color32();
    let icon = Rect::from_min_size(left_center - vec2(0.0, 6.0), vec2(12.0, 12.0));
    icons::paint(painter, icon, Icon::Route, color);
    let text =
        elided(painter, format!("via {label}"), style::proportional(style::TEXT_CAPTION), color, room - 15.0);
    let corner = Pos2::new(icon.right() + 3.0, left_center.y - text.size().y / 2.0);
    let rect = Rect::from_min_size(corner, text.size()).union(icon);
    painter.galley(corner, text, color);
    rect
}

fn elided(
    painter: &egui::Painter,
    text: String,
    font: egui::FontId,
    color: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    painter.layout_job(job)
}

/// `.state`: the dot and the state in words; `color` is `text` in the
/// List and `text_weak` on a tile.
fn state_cell(painter: &egui::Painter, theme: &AppTheme, left: Pos2, state: RowState, color: Color32) {
    let center = Pos2::new(left.x + style::STATE_DOT / 2.0, left.y);
    state_dot(painter, theme, center, state);
    painter.text(
        Pos2::new(left.x + style::STATE_DOT + 6.0, left.y),
        Align2::LEFT_CENTER,
        state_text(state),
        style::proportional(style::TEXT_CAPTION),
        color,
    );
}

/// `.star`: a button of 24 with the star of 14, full in `warn` on a
/// favorite; `pointer` over it lights it.
fn star(
    ui: &egui::Ui,
    theme: &AppTheme,
    painter: &egui::Painter,
    center: Pos2,
    on: bool,
    pointer: Option<Pos2>,
) {
    let button = Rect::from_center_size(center, egui::Vec2::splat(style::CONTROL_HEIGHT_SMALL));
    let icon = Rect::from_center_size(center, egui::Vec2::splat(style::ICON_SIZE_SMALL));
    let lit = pointer.is_some_and(|pointer| button.contains(pointer));
    if lit {
        painter.rect_filled(button, CornerRadius::same(style::RADIUS_M), theme.hover.color32());
    }
    if on {
        icons::paint_filled(painter, icon, Icon::Star, theme.warn.color32());
    } else {
        let color = if lit { theme.text_strong } else { theme.text_weak };
        icons::paint(painter, icon, Icon::Star, color.color32());
    }
    components::high_contrast_outline(ui, theme, button, false);
}

/// `.dot` of the mockup: filled in the color of the state, an outline in
/// `border_strong` when not checked, the alert sign for a failed tab.
fn state_dot(painter: &egui::Painter, theme: &AppTheme, center: Pos2, state: RowState) {
    let color = match state {
        RowState::Closed => {
            let stroke = Stroke::new(style::STROKE_THIN, theme.border_strong.color32());
            painter.circle_stroke(center, style::STATE_DOT / 2.0 - style::STROKE_THIN / 2.0, stroke);
            return;
        }
        RowState::Connected | RowState::Up => theme.ok,
        RowState::Connecting | RowState::Checking | RowState::SshOnly => theme.warn,
        RowState::Failed => {
            let rect = Rect::from_center_size(center, vec2(12.0, 12.0));
            icons::paint(painter, rect, Icon::Alert, theme.danger.color32());
            return;
        }
        RowState::Down => theme.danger,
    };
    painter.circle_filled(center, style::STATE_DOT / 2.0, color.color32());
}

fn state_text(state: RowState) -> String {
    match state {
        RowState::Connected => t!("catalog-state-connected"),
        RowState::Connecting => t!("catalog-state-connecting"),
        RowState::Failed => t!("catalog-state-failed"),
        RowState::Checking => t!("catalog-state-checking"),
        RowState::Up => t!("catalog-state-up"),
        RowState::SshOnly => t!("catalog-state-ssh-only"),
        RowState::Down => t!("catalog-state-down"),
        RowState::Closed => t!("catalog-state-unchecked"),
    }
}

/// Right of the line under the toolbar, as `#check-prog` of the mockup:
/// the round in progress with Cancel, or the time of the last one.
fn check_progress_ui(
    ui: &mut egui::Ui,
    theme: &AppTheme,
    checks: &CheckView,
    action: &mut Option<CatalogAction>,
) {
    let weak =
        |text: String| egui::RichText::new(text).size(style::TEXT_CAPTION).color(theme.text_weak.color32());
    if let Some((done, total)) = checks.progress {
        if ui.add(components::ghost(t!("catalog-check-cancel")).small()).clicked() {
            *action = Some(CatalogAction::CancelCheck);
        }
        ui.label(weak(t!(
            "catalog-check-progress",
            done = done,
            total = total,
            max = port_check::MAX_PARALLEL
        )));
        let (rect, _) = ui.allocate_exact_size(vec2(style::STATE_DOT, style::STATE_DOT), Sense::hover());
        state_dot(ui.painter(), theme, rect.center(), RowState::Checking);
    } else if let Some(at) = checks.last_at {
        let time = chrono::TimeZone::timestamp_opt(&chrono::Local, at as i64, 0)
            .single()
            .map(|time| time.format("%H:%M").to_string())
            .unwrap_or_default();
        let text = t!("catalog-checked-at", time = time);
        // Cut with an ellipsis where the title and its count leave no room.
        ui.add(egui::Label::new(weak(text)).truncate());
    }
}

/// Width of the services symbol: bars of 3, 9 and 6 with 2 between.
pub(crate) const SERVICES_WIDTH: f32 = 22.0;

/// `.svc`, the symbol of the brand: three bars, SFTP, VNC and SSH, full
/// when the connection has the service and an outline when it has not.
/// Returns where it was painted.
fn services_glyph(
    painter: &egui::Painter,
    theme: &AppTheme,
    left: Pos2,
    services: crate::catalog::Services,
) -> Rect {
    let mut x = left.x;
    for (on, width) in [(services.sftp, 3.0), (services.vnc, 9.0), (services.ssh, 6.0)] {
        let bar = Rect::from_min_size(Pos2::new(x, left.y - 6.0), vec2(width, 12.0));
        if on {
            painter.rect_filled(bar, CornerRadius::ZERO, theme.text.color32());
        } else {
            painter.rect_stroke(
                bar,
                CornerRadius::ZERO,
                Stroke::new(style::STROKE_THIN, theme.border_strong.color32()),
                StrokeKind::Inside,
            );
        }
        x += width + 2.0;
    }
    Rect::from_min_size(Pos2::new(left.x, left.y - 6.0), vec2(SERVICES_WIDTH, 12.0))
}

/// "Serviços, na ordem das barras: SFTP sim, VNC não, SSH sim".
fn services_text(services: crate::catalog::Services) -> String {
    let has = |on: bool| if on { t!("catalog-service-yes") } else { t!("catalog-service-no") };
    t!("catalog-services-text", sftp = has(services.sftp), vnc = has(services.vnc), ssh = has(services.ssh))
}

/// `svcLegend`: what the three bars mean, with three examples; the text
/// wraps at `width`.
pub fn services_legend(ui: &mut egui::Ui, width: f32) {
    use crate::catalog::Services;
    let theme = theme::current(ui.ctx());
    let caption = style::proportional(style::TEXT_CAPTION);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(style::SPACE_3, 6.0);
        if width.is_finite() {
            ui.set_max_width(width);
        }
        ui.add(
            egui::Label::new(
                egui::RichText::new(t!("catalog-services-legend"))
                    .font(caption.clone())
                    .color(theme.text_weak.color32()),
            )
            .wrap_mode(egui::TextWrapMode::Wrap),
        );
        let examples = [
            (Services::ALL, t!("catalog-services-all")),
            (Services { sftp: true, vnc: false, ssh: true }, t!("catalog-services-no-screen")),
            (Services { sftp: false, vnc: true, ssh: false }, t!("catalog-services-screen")),
        ];
        for (services, text) in examples {
            let galley = ui.painter().layout_no_wrap(text, caption.clone(), theme.text.color32());
            let size = vec2(SERVICES_WIDTH + style::SPACE_3 + galley.size().x, galley.size().y.max(12.0));
            let (row, _) = ui.allocate_exact_size(size, Sense::hover());
            services_glyph(ui.painter(), &theme, row.left_center(), services);
            ui.painter().galley(
                Pos2::new(
                    row.left() + SERVICES_WIDTH + style::SPACE_3,
                    row.center().y - galley.size().y / 2.0,
                ),
                galley,
                theme.text.color32(),
            );
        }
    });
}

/// `user@host` as the mockup's Host column, the SSH user when SSH is on.
fn user_host(connection: &Connection) -> String {
    if connection.services.ssh && !connection.ssh.user.is_empty() {
        format!("{}@{}", connection.ssh.user, connection.host)
    } else {
        connection.host.clone()
    }
}

/// `ago` of the mockup: minutes, hours and days, each rounded.
fn last_used(last: Option<u64>) -> String {
    let Some(last) = last else { return t!("catalog-last-never") };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|time| time.as_secs()).unwrap_or(last);
    ago_text(now.saturating_sub(last))
}

fn ago_text(seconds: u64) -> String {
    let minutes = (seconds + 30) / 60;
    let hours = (minutes + 30) / 60;
    match minutes {
        0 => t!("catalog-last-now"),
        1..60 => t!("catalog-last-minutes", count = minutes),
        _ if hours < 24 => t!("catalog-last-hours", count = hours),
        _ => t!("catalog-last-days", count = (hours + 12) / 24),
    }
}

/// How the field of a group name ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Typed {
    Enter,
    Blur,
    Cancel,
}

/// The row of the tree while a group name is typed (`groupInput` of the
/// mockup): the color square in its place and a field of 24 after it, with
/// the text selected when it opens. Returns how the typing ended.
fn inline_field(
    ui: &mut egui::Ui,
    theme: &AppTheme,
    row: Rect,
    depth: f32,
    color: Color32,
    text: &mut String,
    focused: &mut bool,
) -> Option<Typed> {
    let y = row.center().y;
    let swatch = Rect::from_min_size(
        Pos2::new(row.left() + TREE_STEP * depth + CHEVRON_SLOT + TREE_GAP, y - SWATCH / 2.0),
        vec2(SWATCH, SWATCH),
    );
    ui.painter().rect_filled(swatch, CornerRadius::same(style::RADIUS_S), color);
    let field = Rect::from_min_max(
        Pos2::new(swatch.right() + TREE_GAP, y - style::CONTROL_HEIGHT_SMALL / 2.0),
        Pos2::new(row.right() - style::SPACE_2, y + style::CONTROL_HEIGHT_SMALL / 2.0),
    );
    let radius = CornerRadius::same(style::RADIUS_M);
    ui.painter().rect_filled(field, radius, theme.background.color32());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(field));
    let response = child.add(
        egui::TextEdit::singleline(text)
            .font(style::proportional(style::TEXT_CAPTION))
            .hint_text(t!("catalog-group-name-hint"))
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(6, 0)))
            .desired_width(field.width() - 12.0)
            .min_size(vec2(0.0, style::CONTROL_HEIGHT_SMALL))
            .align(Align2::LEFT_CENTER)
            .text_color(theme.text_strong.color32()),
    );
    let ring = Stroke::new(style::STROKE_FOCUS, theme.accent.color32());
    ui.painter().rect_stroke(field.expand(1.0), radius, ring, StrokeKind::Inside);
    if !*focused {
        *focused = true;
        response.request_focus();
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), response.id) {
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(text.chars().count()),
            );
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), response.id);
        } else {
            // The field has no state before its first frame with the focus.
            *focused = false;
            ui.ctx().request_repaint();
        }
        return None;
    }
    if ui.input(|input| input.key_pressed(Key::Escape)) {
        return Some(Typed::Cancel);
    }
    if response.lost_focus() {
        let enter = ui.input(|input| input.key_pressed(Key::Enter));
        return Some(if enter { Typed::Enter } else { Typed::Blur });
    }
    None
}

/// Why a group cannot be called `name` at `path`, in the words of
/// `commitGroupEdit`.
fn group_name_problem(catalog: &Catalog, name: &str, path: &str) -> Option<String> {
    if name.contains(FOLDER_SEPARATOR) {
        return Some(t!("catalog-group-name-slash"));
    }
    catalog
        .folders
        .iter()
        .any(|folder| folder == path)
        .then(|| t!("catalog-group-exists", name = catalog.folder_label(path)))
}

/// Names the brand for a screen reader.
fn head_info(ui: &egui::Ui, rect: Rect, label: String) {
    let response = ui.interact(rect, ui.scope_id().with("brand"), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
}

fn swatch(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(SWATCH, SWATCH), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(style::RADIUS_S), color);
}

enum Lead {
    Icon(Icon),
    Swatch(Color32),
    /// The dashed square of "no group".
    NoGroup,
}

/// The `side_row` indent that puts a group's color square after the arrow
/// slot of its tree level, `depth` levels in.
/// What an arrow key does on a group row of the sidebar tree, as the
/// tree of the mockup: up and down walk the shown rows, Home and End jump
/// to the ends, right opens a closed group, left closes an open one or
/// goes to the parent.
#[derive(Debug, PartialEq, Eq)]
enum TreeMove {
    Focus(String),
    Open(String),
    Close(String),
}

fn tree_move(
    visible: &[String],
    folders: &[String],
    closed: &BTreeSet<String>,
    current: &str,
    key: Key,
) -> Option<TreeMove> {
    let index = visible.iter().position(|folder| folder == current)?;
    let prefix = format!("{current}{FOLDER_SEPARATOR}");
    let has_children = folders.iter().any(|folder| folder.starts_with(&prefix));
    let is_closed = closed.contains(current);
    let focus = |folder: Option<&String>| folder.map(|folder| TreeMove::Focus(folder.clone()));
    match key {
        Key::ArrowDown => focus(visible.get(index + 1)),
        Key::ArrowUp => focus(index.checked_sub(1).and_then(|index| visible.get(index))),
        Key::Home => focus(visible.first()),
        Key::End => focus(visible.last()),
        Key::ArrowRight if has_children && is_closed => Some(TreeMove::Open(current.to_string())),
        Key::ArrowLeft if has_children && !is_closed => Some(TreeMove::Close(current.to_string())),
        Key::ArrowLeft => {
            current.rsplit_once(FOLDER_SEPARATOR).map(|(parent, _)| TreeMove::Focus(parent.to_string()))
        }
        _ => None,
    }
}

fn tree_indent(depth: f32) -> f32 {
    TREE_STEP * depth + CHEVRON_SLOT + TREE_GAP + SWATCH / 2.0 - style::SPACE_2 - style::ICON_SIZE / 2.0
}

/// `hm` of the mockup: the hour of a sync, or a dash before the first.
pub fn clock(at: Option<u64>) -> String {
    at.and_then(|at| chrono::DateTime::from_timestamp(at as i64, 0))
        .map(|at| at.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_else(|| "—".to_string())
}

/// Where the end of a sidebar row goes, from the right edge of the row and
/// the width of its count: the count `SPACE_2` from the edge, the lock of a
/// read-only team `SPACE_1` before it, and the name cut `SPACE_2` before
/// both.
#[derive(Debug, PartialEq)]
struct Trail {
    name_right: f32,
    count_left: f32,
    lock_center: Option<f32>,
}

fn side_trail(right: f32, count_width: f32, locked: bool) -> Trail {
    let count_left = right - style::SPACE_2 - count_width;
    let lock_center = locked.then(|| count_left - style::SPACE_1 - style::ICON_SIZE_SMALL / 2.0);
    let trail_left = lock_center.map_or(count_left, |center| center - style::ICON_SIZE_SMALL / 2.0);
    Trail { name_right: trail_left - style::SPACE_2, count_left, lock_center }
}

/// A sidebar row: icon or color square, name, count and, for a read-only
/// team, a lock, `indent` from the left. An empty `text` draws only the
/// lead, centered, for the rail.
#[allow(clippy::too_many_arguments)]
fn side_row(
    ui: &mut egui::Ui,
    theme: &AppTheme,
    lead: Lead,
    text: &str,
    count: Option<usize>,
    locked: bool,
    current: bool,
    indent: f32,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), style::ROW_HEIGHT), Sense::click_and_drag());
    let fill = if current {
        theme.selection.color32()
    } else if response.hovered() {
        theme.hover.color32()
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(style::RADIUS_M), fill);
    if theme.is_high_contrast() {
        let stroke = if current {
            Stroke::new(style::STROKE_FOCUS, theme.accent.color32())
        } else {
            Stroke::new(style::STROKE_THIN, theme.border.color32())
        };
        painter.rect_stroke(rect, CornerRadius::same(style::RADIUS_M), stroke, StrokeKind::Inside);
    }
    let y = rect.center().y;
    let lead_x = if text.is_empty() {
        rect.center().x
    } else {
        rect.left() + style::SPACE_2 + indent + style::ICON_SIZE / 2.0
    };
    let color = if current { theme.text_strong } else { theme.text };
    let text_x = match lead {
        Lead::Icon(_) => lead_x + style::ICON_SIZE / 2.0 + style::SPACE_2,
        Lead::Swatch(_) | Lead::NoGroup => lead_x + SWATCH / 2.0 + TREE_GAP,
    };
    match lead {
        Lead::Icon(icon) => {
            let area = Rect::from_center_size(Pos2::new(lead_x, y), vec2(style::ICON_SIZE, style::ICON_SIZE));
            icons::paint(&painter, area, icon, color.color32());
        }
        Lead::Swatch(swatch) => {
            let area = Rect::from_center_size(Pos2::new(lead_x, y), vec2(SWATCH, SWATCH));
            painter.rect_filled(area, CornerRadius::same(style::RADIUS_S), swatch);
        }
        Lead::NoGroup => {
            let area = Rect::from_center_size(Pos2::new(lead_x, y), vec2(SWATCH, SWATCH));
            components::dashed_swatch(&painter, area, theme.border_strong.color32());
        }
    }
    if !text.is_empty() {
        let font =
            if current { style::strong(style::TEXT_BODY) } else { style::proportional(style::TEXT_BODY) };
        let weak = theme.text_weak.color32();
        let count = count.map(|count| {
            painter.layout_no_wrap(count.to_string(), style::monospace(style::TEXT_CAPTION), weak)
        });
        let trail = side_trail(rect.right(), count.as_ref().map_or(0.0, |galley| galley.size().x), locked);
        let clip =
            painter.with_clip_rect(Rect::from_x_y_ranges(rect.left()..=trail.name_right, rect.y_range()));
        clip.text(Pos2::new(text_x, y), Align2::LEFT_CENTER, text, font, color.color32());
        if let Some(galley) = count {
            painter.galley(Pos2::new(trail.count_left, y - galley.size().y / 2.0), galley, weak);
        }
        if let Some(center) = trail.lock_center {
            let lock = Rect::from_center_size(
                Pos2::new(center, y),
                vec2(style::ICON_SIZE_SMALL, style::ICON_SIZE_SMALL),
            );
            icons::paint(&painter, lock, Icon::Lock, weak);
        }
    }
    let label = text.to_string();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, current, &label));
    components::focus_ring(ui, &response, -style::STROKE_FOCUS);
    response
}

/// The color of each group, from the theme's group palette.
fn group_colors<'a>(ui: &egui::Ui, catalog: &'a Catalog) -> impl Fn(&str) -> Color32 + 'a {
    let palette = theme::current(ui.ctx()).groups.map(|hex| {
        let color = hex.color32();
        [color.r(), color.g(), color.b()]
    });
    move |folder: &str| {
        let [r, g, b] = catalog_list::group_color(catalog, folder, &palette);
        Color32::from_rgb(r, g, b)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn move_search_matches_every_word_in_any_case() {
        use super::label_matches;
        assert!(label_matches("Filiais / Filial 117", ""));
        assert!(label_matches("Filiais / Filial 117", "117"));
        assert!(label_matches("Filiais / Filial 117", "filial 117"));
        assert!(label_matches("Filiais / Filial 117", "117 FILIAIS"));
        assert!(!label_matches("Filiais / Filial 117", "118"));
        assert!(!label_matches("Servidores", "filial"));
    }

    #[test]
    fn arrow_keys_walk_and_fold_the_sidebar_tree() {
        use super::{Key, TreeMove, tree_move};
        let folders: Vec<String> =
            ["Filiais", "Filiais/117", "Filiais/118", "Servidores"].map(String::from).into();
        let open = std::collections::BTreeSet::new();
        let walk = |current, key| tree_move(&folders, &folders, &open, current, key);
        assert_eq!(walk("Filiais", Key::ArrowDown), Some(TreeMove::Focus("Filiais/117".into())));
        assert_eq!(walk("Filiais", Key::ArrowUp), None);
        assert_eq!(walk("Filiais/118", Key::End), Some(TreeMove::Focus("Servidores".into())));
        assert_eq!(walk("Servidores", Key::Home), Some(TreeMove::Focus("Filiais".into())));
        assert_eq!(walk("Filiais", Key::ArrowLeft), Some(TreeMove::Close("Filiais".into())));
        assert_eq!(walk("Filiais", Key::ArrowRight), None);
        assert_eq!(walk("Filiais/118", Key::ArrowLeft), Some(TreeMove::Focus("Filiais".into())));
        assert_eq!(walk("Servidores", Key::ArrowLeft), None);
        let closed = std::collections::BTreeSet::from(["Filiais".to_string()]);
        let shown: Vec<String> = ["Filiais", "Servidores"].map(String::from).into();
        assert_eq!(
            tree_move(&shown, &folders, &closed, "Filiais", Key::ArrowRight),
            Some(TreeMove::Open("Filiais".into()))
        );
        assert_eq!(
            tree_move(&shown, &folders, &closed, "Filiais", Key::ArrowDown),
            Some(TreeMove::Focus("Servidores".into()))
        );
    }

    use super::*;

    #[test]
    fn showing_an_import_drops_the_rows_picked_before() {
        let mut view = CatalogView::default();
        view.select("a".into());
        view.picked.insert("b".into());
        view.show_imported(String::new());
        assert!(view.picked.is_empty());
        assert_eq!(view.selected, None);
        assert_eq!(view.filter, Filter::All);
        view.select("a".into());
        view.show_imported("Planilha".into());
        assert!(view.picked.is_empty());
        assert_eq!(view.filter, Filter::Group("Planilha".into()));
    }

    #[test]
    fn cut_text_ends_in_an_ellipsis() {
        let ctx = egui::Context::default();
        let mut texts = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let font = style::proportional(style::TEXT_CAPTION);
            for width in [40.0, 1000.0] {
                let galley = elided(
                    ui.painter(),
                    "web-301.filial-12.interno".into(),
                    font.clone(),
                    Color32::WHITE,
                    width,
                );
                let last = galley.rows.last().and_then(|row| row.glyphs.last()).map(|glyph| glyph.chr);
                texts.push((galley.elided, last, galley.size().x <= width));
            }
        });
        output.textures_delta.clear();
        assert_eq!(texts, [(true, Some('…'), true), (false, Some('o'), true)]);
    }

    #[test]
    fn wall_picks_follow_the_list_order() {
        let at = |name: &str, folder: &str| Connection {
            name: name.into(),
            folder: folder.into(),
            ..Connection::new()
        };
        let mut catalog = Catalog {
            connections: vec![at("B2", "B"), at("B1", "B"), at("A1", "A"), at("Solta", "")],
            ..Catalog::default()
        };
        catalog.normalize();
        let id = |name: &str| catalog.connections.iter().find(|c| c.name == name).unwrap().id.clone();
        let name = |id: &String| catalog.get(id).unwrap().name.clone();
        // A BTreeSet of picks hands the ids over in no particular order.
        let picks = vec![id("Solta"), id("B2"), id("A1"), id("B1")];
        let mut view = CatalogView::default();
        let order =
            |view: &CatalogView| view.list_order(&catalog, &picks).iter().map(name).collect::<Vec<_>>();
        assert_eq!(order(&view), ["A1", "B1", "B2", "Solta"], "sections by group, by name inside");
        view.sort = Some(Sort { key: SortKey::Name, ascending: false });
        assert_eq!(order(&view), ["A1", "B2", "B1", "Solta"]);
        // A group picked from the sidebar while another one is shown.
        view.filter = Filter::Group("B".into());
        assert_eq!(order(&view), ["B2", "B1", "A1", "Solta"]);
    }

    #[test]
    fn host_column_shows_the_ssh_user() {
        let mut connection = Connection { host: "192.0.2.31".into(), ..Connection::new() };
        connection.ssh.user = "ops".into();
        assert_eq!(user_host(&connection), "192.0.2.31", "VNC only has no SSH user");
        connection.services.ssh = true;
        assert_eq!(user_host(&connection), "ops@192.0.2.31");
        connection.ssh.user.clear();
        assert_eq!(user_host(&connection), "192.0.2.31");
    }

    fn key(key: Key) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    /// Runs one frame of the catalog per list of events and returns what each asked for.
    fn frames(
        view: &mut CatalogView,
        catalog: &Catalog,
        frames: Vec<Vec<egui::Event>>,
    ) -> Vec<Option<CatalogAction>> {
        let ctx = egui::Context::default();
        let mut actions = Vec::new();
        for events in frames {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                actions.push(view.show(
                    ui,
                    catalog,
                    &mut Gallery::new(None),
                    &|_| RowState::Closed,
                    true,
                    |_| {},
                ));
            });
            output.textures_delta.clear();
        }
        actions
    }

    /// The field of a group name opens with its text selected, so typing
    /// replaces it, and Enter renames.
    #[test]
    fn typing_over_a_group_name_and_enter_renames_it() {
        let connection =
            Connection { name: "Estação 302".into(), folder: "Filiais".into(), ..Connection::new() };
        let mut catalog = Catalog { connections: vec![connection], ..Catalog::default() };
        catalog.normalize();
        let mut view = CatalogView {
            renaming: Some(("Filiais".into(), "Filiais".into(), false)),
            ..CatalogView::default()
        };
        let typed =
            vec![vec![], vec![], vec![egui::Event::Text("Empresa".into())], vec![key(Key::Enter)], vec![]];
        let renamed =
            frames(&mut view, &catalog, typed).into_iter().flatten().find_map(|action| match action {
                CatalogAction::RenameGroup(path, renamed) => Some((path, renamed)),
                _ => None,
            });
        assert_eq!(renamed, Some(("Filiais".into(), "Empresa".into())));
        assert!(view.renaming.is_none());
    }

    #[test]
    fn a_group_name_with_a_bar_or_taken_is_refused() {
        let catalog =
            Catalog { folders: vec!["Filiais".into(), "Filiais/Filial 117".into()], ..Catalog::default() };
        assert!(group_name_problem(&catalog, "Filial 204", "Filiais/Filial 204").is_none());
        assert!(group_name_problem(&catalog, "Filial 117", "Filiais/Filial 117").is_some());
        assert!(group_name_problem(&catalog, "a/b", "Filiais/a/b").is_some());
    }

    /// F2 opens the editor of the picked connection, as "Editar…" of the mockup.
    #[test]
    fn f2_edits_the_picked_connection() {
        let connection = Connection { name: "Estação 302".into(), ..Connection::new() };
        let id = connection.id.clone();
        let catalog = Catalog { connections: vec![connection], ..Catalog::default() };
        let mut view = CatalogView::default();
        view.select(id.clone());
        let actions = frames(&mut view, &catalog, vec![vec![], vec![key(Key::F2)]]);
        assert!(matches!(actions.last(), Some(Some(CatalogAction::Edit(edited))) if *edited == id));
    }

    /// A drop is read once and moves; the payload used to be taken by the
    /// check for a refused drop, and the move saw none.
    #[test]
    fn dropping_connections_on_a_group_moves_them() {
        let connection = Connection {
            name: "Estação 401".into(),
            folder: "Filiais/Filial 204".into(),
            ..Connection::new()
        };
        let id = connection.id.clone();
        let mut catalog = Catalog {
            folders: vec!["Filiais/Filial 216".into()],
            connections: vec![connection],
            ..Catalog::default()
        };
        catalog.normalize();
        let payload = Payload::Connections(vec![id.clone()]);
        let moved = drop_action(&catalog, &payload, "Filiais/Filial 216");
        assert!(
            matches!(moved, Some(CatalogAction::Move(ids, folder)) if ids == [id] && folder == "Filiais/Filial 216")
        );
        assert!(drop_action(&catalog, &payload, "Filiais/Filial 204").is_none(), "already there");
        let group = Payload::Group("Filiais/Filial 216".into());
        assert!(matches!(drop_action(&catalog, &group, ""), Some(CatalogAction::MoveGroup(..))));
        assert!(drop_action(&catalog, &group, "Filiais").is_none(), "its own parent");
    }

    /// The List at 1440: the columns start where the grid of the mockup puts them.
    #[test]
    fn list_columns_follow_the_grid_of_the_mockup() {
        let placed = columns(1176.0, false);
        let left =
            |column: Column| placed.iter().find(|(c, ..)| *c == column).map(|(_, left, _)| left.round());
        assert_eq!(left(Column::Name), Some(68.0));
        assert_eq!(left(Column::Host), Some(288.0));
        assert_eq!(left(Column::State), Some(579.0));
        assert_eq!(left(Column::Tags), Some(764.0));
        assert_eq!(left(Column::Services), Some(896.0));
        assert_eq!(left(Column::Open), Some(1084.0));
        let narrow = columns(640.0, true);
        let width = |column: Column| narrow.iter().find(|(c, ..)| *c == column).map(|(.., width)| *width);
        assert_eq!(width(Column::Tags), None, "Tags leave below 900");
        assert_eq!(width(Column::State), Some(128.0), "State keeps its least width");
        assert!(width(Column::Name).is_some_and(|name| name >= 120.0));
    }

    #[test]
    fn last_use_rounds_as_the_mockup() {
        assert_eq!(ago_text(20), t!("catalog-last-now"));
        assert_eq!(ago_text(18 * 60), t!("catalog-last-minutes", count = 18));
        assert_eq!(ago_text(26 * 3600), t!("catalog-last-days", count = 1));
        assert_eq!(ago_text(3 * 86400), t!("catalog-last-days", count = 3));
        assert_eq!(last_used(None), t!("catalog-last-never"));
    }

    #[test]
    fn grid_never_connects_and_walks_with_the_arrows() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let connections: Vec<Connection> = (0..3)
            .map(|index| {
                let mut connection = Connection {
                    name: format!("Estação {index}"),
                    host: "127.0.0.1".into(),
                    ..Connection::new()
                };
                connection.vnc.port = port;
                connection.ssh.port = port;
                connection.services = crate::catalog::Services { sftp: true, vnc: index < 2, ssh: true };
                connection
            })
            .collect();
        let ids: Vec<String> = connections.iter().map(|connection| connection.id.clone()).collect();
        let catalog = Catalog { connections, ..Catalog::default() };
        let mut view = CatalogView::default();
        assert_eq!(view.home, Home::Grid);
        let ctx = egui::Context::default();
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let frames = [vec![], vec![key(Key::ArrowRight)], vec![], vec![key(Key::ArrowDown)], vec![]];
        let mut cursors = Vec::new();
        for events in frames {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let action =
                    view.show(ui, &catalog, &mut Gallery::new(None), &|_| RowState::Closed, true, |_| {});
                assert!(action.is_none());
            });
            output.textures_delta.clear();
            cursors.push(view.selected.clone());
        }
        // Right goes to the second tile with a screen; Down from the first
        // row reaches the tile without a screen below it.
        assert_eq!(cursors[1].as_ref(), Some(&ids[1]));
        assert_eq!(cursors[3].as_ref(), Some(&ids[2]));
        std::thread::sleep(std::time::Duration::from_millis(50));
        let accepted = listener.accept();
        assert!(
            matches!(&accepted, Err(error) if error.kind() == std::io::ErrorKind::WouldBlock),
            "{accepted:?}"
        );
    }

    #[test]
    fn home_end_and_up_to_the_search() {
        let connections: Vec<Connection> = ["Estação 301", "Estação 302", "Estação 303"]
            .into_iter()
            .map(|name| Connection { name: name.into(), host: "192.0.2.31".into(), ..Connection::new() })
            .collect();
        let ids: Vec<String> = connections.iter().map(|connection| connection.id.clone()).collect();
        let catalog = Catalog { connections, ..Catalog::default() };
        for home in [Home::Grid, Home::List] {
            let ctx = egui::Context::default();
            let mut view = CatalogView { home, ..CatalogView::default() };
            let key = |key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            let frames = [
                vec![],
                vec![key(Key::End)],
                vec![],
                vec![key(Key::Home)],
                vec![],
                vec![key(Key::ArrowUp)],
                vec![],
            ];
            let mut cursors = Vec::new();
            for events in frames {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
                    events,
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    view.show(ui, &catalog, &mut Gallery::new(None), &|_| RowState::Closed, true, |_| {});
                });
                output.textures_delta.clear();
                cursors.push(view.selected.clone());
            }
            assert_eq!(cursors[1].as_ref(), Some(&ids[2]), "{home:?}");
            assert_eq!(cursors[3].as_ref(), Some(&ids[0]), "{home:?}");
            assert_eq!(cursors[5].as_ref(), Some(&ids[0]), "{home:?}");
            assert!(
                ctx.memory(|memory| memory.focused().is_some()),
                "{home:?}: Up on the first item focuses the search"
            );
        }
    }

    /// Text typed in the same frame as Ctrl+K reached no field, since the
    /// search only takes the focus on the next frame.
    #[test]
    fn typing_right_after_ctrl_k_lands_in_the_search() {
        let catalog = Catalog {
            connections: vec![Connection { name: "Estação 301".into(), ..Connection::new() }],
            ..Catalog::default()
        };
        let mut view = CatalogView::default();
        let ctrl_k = egui::Event::Key {
            key: Key::K,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        let typed = vec![
            vec![],
            vec![ctrl_k, egui::Event::Text("we".into())],
            vec![egui::Event::Text("b".into())],
            vec![],
        ];
        frames(&mut view, &catalog, typed);
        assert_eq!(view.query, "web");
    }

    #[test]
    fn down_from_search_keeps_the_cursor() {
        let ctx = egui::Context::default();
        let connections: Vec<Connection> = ["Estação 301", "Estação 302"]
            .into_iter()
            .map(|name| Connection { name: name.into(), host: "192.0.2.31".into(), ..Connection::new() })
            .collect();
        let first = connections[0].id.clone();
        let catalog = Catalog { connections, ..Catalog::default() };
        let mut view = CatalogView::default();
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let frames = [
            vec![],
            vec![key(Key::K, Modifiers::COMMAND)],
            vec![],
            vec![key(Key::ArrowDown, Modifiers::NONE)],
            vec![],
        ];
        for events in frames {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                view.show(ui, &catalog, &mut Gallery::new(None), &|_| RowState::Closed, true, |_| {});
            });
            output.textures_delta.clear();
        }
        assert_eq!(view.selected, Some(first));
    }

    /// Runs one frame of the catalog at `width` and returns the buttons as
    /// the screen reader sees them: label and place.
    fn buttons_in_frame(
        ctx: &egui::Context,
        view: &mut CatalogView,
        catalog: &Catalog,
        width: f32,
        events: Vec<egui::Event>,
    ) -> Vec<(String, Rect)> {
        ctx.enable_accesskit();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 900.0))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            view.show(ui, catalog, &mut Gallery::new(None), &|_| RowState::Closed, true, |_| {});
        });
        output.textures_delta.clear();
        let update = output.platform_output.accesskit_update.expect("accesskit is on");
        update
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == egui::accesskit::Role::Button)
            .filter_map(|(_, node)| {
                let bounds = node.bounds()?;
                let rect = Rect::from_min_max(
                    Pos2::new(bounds.x0 as f32, bounds.y0 as f32),
                    Pos2::new(bounds.x1 as f32, bounds.y1 as f32),
                );
                Some((node.label()?.to_string(), rect))
            })
            .collect()
    }

    fn click_at(point: Pos2) -> Vec<egui::Event> {
        let button = |pressed| egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(point), button(true), button(false)]
    }

    /// The toolbar loses labels on a narrow window; "Verificar tudo" stays
    /// as far from the right edge as on a wide one.
    #[test]
    fn check_all_stays_in_place_at_any_width() {
        let catalog = Catalog {
            connections: vec![Connection { name: "Estação 301".into(), ..Connection::new() }],
            ..Catalog::default()
        };
        let label = format!(
            "{}: {}",
            t!("catalog-check-all"),
            t!("catalog-check-all-hint", max = port_check::MAX_PARALLEL)
        );
        let from_right = |width: f32| {
            let ctx = egui::Context::default();
            let mut view = CatalogView::default();
            let mut found = None;
            for _ in 0..3 {
                found = buttons_in_frame(&ctx, &mut view, &catalog, width, vec![])
                    .into_iter()
                    .find(|(text, _)| *text == label)
                    .map(|(_, rect)| (width - rect.right(), rect.width()));
            }
            found.expect("the button is on the toolbar")
        };
        let wide = from_right(1440.0);
        assert!(wide.0 > 0.0, "{wide:?}");
        assert_eq!(from_right(1000.0), wide);
        assert_eq!(from_right(800.0), wide);
    }

    /// A search inside a group that only finds connections of another
    /// group says how many and lists them on a click, search kept.
    #[test]
    fn search_points_to_matches_in_other_groups() {
        let in_group = |name: &str, folder: &str| Connection {
            name: name.into(),
            folder: folder.into(),
            host: "192.0.2.31".into(),
            ..Connection::new()
        };
        let mut catalog = Catalog {
            connections: vec![in_group("Estação 301", "Filiais"), in_group("Servidor web", "Servidores")],
            ..Catalog::default()
        };
        catalog.normalize();
        let web = catalog.connections.iter().find(|c| c.name == "Servidor web").unwrap().id.clone();
        let mut view = CatalogView {
            filter: Filter::Group("Filiais".into()),
            query: "web".into(),
            ..CatalogView::default()
        };
        let ctx = egui::Context::default();
        let label = t!("catalog-see-elsewhere", count = 1);
        let mut target = None;
        for _ in 0..3 {
            target = buttons_in_frame(&ctx, &mut view, &catalog, 1440.0, vec![])
                .into_iter()
                .find(|(text, _)| *text == label)
                .map(|(_, rect)| rect.center());
        }
        let target = target.expect("the empty state offers the other groups");
        buttons_in_frame(&ctx, &mut view, &catalog, 1440.0, click_at(target));
        buttons_in_frame(&ctx, &mut view, &catalog, 1440.0, vec![]);
        assert_eq!(view.filter, Filter::All);
        assert_eq!(view.query, "web");
        assert_eq!(view.selected, Some(web));
    }

    #[test]
    fn team_lock_stays_left_of_any_count() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, None).unwrap();
        let mut widths = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for count in [7, 57, 575, 5750] {
                let font = style::monospace(style::TEXT_CAPTION);
                widths.push(ui.painter().layout_no_wrap(count.to_string(), font, Color32::WHITE).size().x);
            }
        });
        output.textures_delta.clear();
        let right = 240.0;
        for width in widths {
            let Trail { name_right, count_left, lock_center } = side_trail(right, width, true);
            assert_eq!(count_left + width, right - style::SPACE_2);
            let lock = lock_center.unwrap();
            assert!(lock + style::ICON_SIZE_SMALL / 2.0 < count_left, "lock over a count {width} wide");
            assert!(name_right < lock - style::ICON_SIZE_SMALL / 2.0, "name under the lock");
            let open = side_trail(right, width, false);
            assert_eq!(open.lock_center, None);
            assert!(open.name_right < count_left, "name under a count {width} wide");
        }
    }
}
