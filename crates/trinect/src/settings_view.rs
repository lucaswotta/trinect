//! Preferences screen. Changes apply at once and are saved by the app; the
//! VNC and SSH options take effect on the next connection.

use std::path::PathBuf;

use eframe::egui::{self, KeyboardShortcut};
use tokio::runtime::Handle;
use trinect_ssh::known_hosts;

use crate::catalog::{Catalog, SavedCommand};
use crate::catalog_view::CatalogAction;
use crate::components::{self, PathPick};
use crate::fonts::MonoFont;
use crate::i18n::t;
use crate::icons::{self, Icon};
use crate::prefs::{
    HostKeys, LAYOUT_WIDTH_MAX, Language, Layout, OPEN_MANY_ASK, Preferences, RELEASE_KEYS, SCROLLBACK_LINES,
    ThumbnailQuality, UI_SCALES, release_key_label,
};
use crate::session_layout;
use crate::shortcuts::{self, Action, Check, Shortcuts};
use crate::style;
use crate::theme::{self, AppTheme, Hex, TerminalTheme};
use crate::theme_editor::{Outcome, ThemeEditor};

const APP_NAME: &str = "trinect";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const LICENSE: &str = env!("CARGO_PKG_LICENSE");
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// Written by cargo about in release.yml, with the notices of the crates
/// and fonts the binary carries.
const THIRD_PARTY_LICENSES: &str = "THIRD-PARTY-LICENSES.html";

/// Sizes of the terminal font offered, as the mockup's select.
const TERMINAL_SIZES: [f32; 4] = [12.0, 13.0, 14.0, 16.0];

#[derive(Default)]
pub struct SettingsView {
    known_hosts_text: String,
    keys_dir_text: String,
    host_keys: Option<Result<Vec<known_hosts::Entry>, String>>,
    /// What is typed in the filter of the saved host keys.
    host_key_filter: String,
    error: Option<String>,
    /// Name field of the edited terminal theme: the theme it belongs to and
    /// the text typed, applied once it is a free name.
    terminal_theme_name: (String, String),
    /// The shortcut row whose next key press becomes its key.
    recording: Option<Row>,
    /// What the last recorded combination ran into, under its row.
    shortcut_check: Option<(Row, KeyboardShortcut, Check)>,
    /// Text of "Buscar ação ou tecla".
    shortcut_query: String,
    /// Text of the history field, kept while it is not a number.
    scrollback_text: Option<String>,
    /// Text of the "Abrir todas" limit field, kept while it is not a number.
    open_many_text: Option<String>,
    /// Width and height fields of the default layout, as typed.
    layout_text: [Option<String>; 4],
    /// Result of the last theme export or import: `true` when it worked.
    theme_message: Option<(bool, String)>,
    pub pane: Pane,
    /// The theme editor, drawn in place of the settings while open.
    editor: Option<ThemeEditor>,
    /// "Restore default settings" asks in its own window.
    confirm_restore: bool,
    /// Why the log folder did not open, under its button.
    logs_error: Option<String>,
    /// The preferences before a restore, for the app to offer Undo.
    restored: Option<Preferences>,
    /// "Restore the default layout" asks in its own window.
    confirm_layout: bool,
    /// The layout before its restore, for the app to offer Undo.
    layout_restored: Option<Layout>,
    /// A saved command changed this frame; the app saves the catalog.
    commands_changed: bool,
    /// Name of the command deleted this frame, for the app to offer Undo.
    command_deleted: Option<String>,
    /// What is typed in the filter of the saved commands.
    command_filter: String,
    /// Index of the saved command being edited under the list.
    command_open: Option<usize>,
    /// The library file being imported or exported.
    command_file: Option<CommandFile>,
    /// How the last import or export went, under its buttons.
    command_message: Option<(bool, String)>,
    /// Master password of the local vault being typed, cleared once used.
    vault_password: String,
    vault_confirm: String,
    /// How the last create, unlock or lock of the local vault went.
    vault_message: Option<(bool, String)>,
    /// The team being synced, set by the app before `show`.
    pub team_syncing: Option<String>,
    /// The last sync that failed: team id and the reason, shown in its row.
    team_error: Option<(String, String)>,
    /// "Adicionar catálogo da equipe" form, while open.
    team_form: Option<TeamForm>,
    /// The team whose removal waits for the confirmation.
    team_removing: Option<String>,
    team_request: Option<TeamRequest>,
    /// A button of the Data pane, for the app to run once the window closes.
    catalog_request: Option<CatalogAction>,
}

/// What the Team pane asks the app to do.
pub enum TeamRequest {
    Add(crate::team::Source),
    Sync(String),
    Remove(String),
}

#[derive(Default)]
struct TeamForm {
    name: String,
    source: String,
    /// Add was pressed with a field empty.
    tried: bool,
}

/// A row of the shortcut table: an action, or the key that releases the
/// captured keyboard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Row {
    Action(Action),
    Release,
}

impl SettingsView {
    pub fn new(prefs: &Preferences) -> Self {
        let text =
            |path: &Option<PathBuf>| path.as_ref().map(|path| path.display().to_string()).unwrap_or_default();
        Self {
            known_hosts_text: text(&prefs.known_hosts),
            keys_dir_text: text(&prefs.ssh_keys_dir),
            ..Self::default()
        }
    }

    /// Opens on `pane`, as "Editar comandos…" of the terminal does.
    pub fn at(prefs: &Preferences, pane: Pane) -> Self {
        Self { pane, ..Self::new(prefs) }
    }

    /// Whether the saved commands changed, and the name of one deleted,
    /// since the last call.
    pub fn take_team_request(&mut self) -> Option<TeamRequest> {
        self.team_request.take()
    }

    /// The import or export the Data pane asked for; the window closes
    /// with it, so the dialog it opens is on top.
    pub fn take_catalog_request(&mut self) -> Option<CatalogAction> {
        self.catalog_request.take()
    }

    /// A sync of `team` failed: the reason shows in its row, over the
    /// veil that hides the status bar.
    pub fn team_failed(&mut self, team: &str, error: &str) {
        self.team_error = Some((team.to_string(), error.to_string()));
    }

    pub fn take_command_changes(&mut self) -> (bool, Option<String>) {
        (std::mem::take(&mut self.commands_changed), self.command_deleted.take())
    }

    /// The settings window, over the catalog or a session; returns `false`
    /// once the user closes it. `fonts` is `None` while the installed fonts
    /// are still being read.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runtime: &Handle,
        prefs: &mut Preferences,
        fonts: Option<&[MonoFont]>,
        catalog: &mut Catalog,
    ) -> bool {
        if let Some(editor) = &mut self.editor {
            match editor.show(ctx, runtime, prefs) {
                Outcome::Open => {}
                Outcome::Close => self.editor = None,
                Outcome::Saved(message) => {
                    self.editor = None;
                    self.theme_message = Some((true, message));
                }
            }
            return true;
        }
        // Esc while recording or with a conflict open cancels that, not
        // the window.
        let busy = self.recording.is_some() || self.shortcut_check.is_some();
        let mut open = true;
        let response =
            components::dialog_fixed(ctx, egui::Id::unique("settings"), style::DIALOG_WIDE, |ui| {
                if components::dialog_header(ui, Icon::Settings, &t!("settings-title"), None, true) {
                    open = false;
                }
                let body = ui.available_rect_before_wrap();
                let nav =
                    egui::Rect::from_min_size(body.min, egui::vec2(style::SETTINGS_NAV_WIDTH, body.height()));
                let labels: Vec<String> = Pane::ALL.iter().map(|pane| pane.label()).collect();
                let chosen = Pane::ALL.iter().position(|pane| *pane == self.pane).unwrap_or(0);
                if let Some(index) = components::side_nav(ui, nav, &labels, chosen) {
                    self.pane = Pane::ALL[index];
                    self.recording = None;
                    self.shortcut_check = None;
                }
                let pane = egui::Rect::from_min_max(egui::pos2(nav.right(), body.top()), body.max);
                let mut child = ui.new_child(
                    egui::UiBuilder::new().max_rect(pane).layout(egui::Layout::top_down(egui::Align::Min)),
                );
                egui::ScrollArea::vertical()
                    .id_salt(("settings-pane", self.pane))
                    .max_height(pane.height())
                    .auto_shrink(false)
                    .show(&mut child, |ui| {
                        egui::Frame::NONE
                            .inner_margin(egui::Margin::symmetric(style::SPACE_6 as i8, style::SPACE_4 as i8))
                            .show(ui, |ui| {
                                ui.set_width(pane.width() - 2.0 * style::SPACE_6);
                                ui.spacing_mut().item_spacing = egui::vec2(style::SPACE_2, style::SPACE_4);
                                self.pane_ui(ui, runtime, prefs, fonts, catalog);
                            });
                    });
                ui.allocate_rect(body, egui::Sense::hover());
            });
        if response.should_close() {
            if busy {
                self.recording = None;
                self.shortcut_check = None;
            } else {
                open = false;
            }
        }
        self.restore_dialog(ctx, prefs);
        self.layout_dialog(ctx, prefs);
        if self.catalog_request.is_some() {
            open = false;
        }
        open
    }

    /// The preferences replaced by the last restore, once.
    pub fn take_restored(&mut self) -> Option<Preferences> {
        self.restored.take()
    }

    /// The layout replaced by the last layout restore, once.
    pub fn take_layout_restored(&mut self) -> Option<Layout> {
        self.layout_restored.take()
    }

    /// `resetPrefsDialog` of the mockup.
    fn restore_dialog(&mut self, ctx: &egui::Context, prefs: &mut Preferences) {
        if !self.confirm_restore {
            return;
        }
        let mut answer = None;
        let response = components::dialog(ctx, egui::Id::unique("settings-restore"), style::DIALOG_S, |ui| {
            components::dialog_header(ui, Icon::Refresh, &t!("settings-restore-button-title"), None, false);
            components::dialog_body(ui, |ui| {
                ui.add(egui::Label::new(t!("settings-restore-reset")).wrap());
                components::note(ui, &t!("settings-restore-kept"));
            });
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    let cancel = ui.add(components::button(t!("app-cancel")));
                    if ui.memory(|memory| memory.focused().is_none()) {
                        cancel.request_focus();
                    }
                    if cancel.clicked() {
                        answer = Some(false);
                    }
                    if ui.add(components::danger(t!("settings-restore-confirm"))).clicked() {
                        answer = Some(true);
                    }
                },
            );
        });
        if response.should_close() {
            answer = Some(false);
        }
        match answer {
            Some(true) => {
                self.confirm_restore = false;
                self.restored = Some(std::mem::replace(prefs, prefs.restored()));
                *self = Self { restored: self.restored.take(), pane: self.pane, ..Self::new(prefs) };
            }
            Some(false) => self.confirm_restore = false,
            None => {}
        }
    }

    /// `factoryLayoutDialog` of the mockup.
    fn layout_dialog(&mut self, ctx: &egui::Context, prefs: &mut Preferences) {
        if !self.confirm_layout {
            return;
        }
        let default = Layout::default();
        let mut answer = None;
        let response = components::dialog(ctx, egui::Id::unique("settings-layout"), style::DIALOG_S, |ui| {
            components::dialog_header(ui, Icon::Refresh, &t!("settings-layout-restore-title"), None, false);
            components::dialog_body(ui, |ui| {
                let text = t!(
                    "settings-layout-restore-text",
                    sftp = default.sftp_width as u32,
                    ssh = default.ssh_width as u32
                );
                ui.add(egui::Label::new(text).wrap());
            });
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    let cancel = ui.add(components::button(t!("app-cancel")));
                    if ui.memory(|memory| memory.focused().is_none()) {
                        cancel.request_focus();
                    }
                    if cancel.clicked() {
                        answer = Some(false);
                    }
                    if ui.add(components::danger(t!("settings-restore-confirm"))).clicked() {
                        answer = Some(true);
                    }
                },
            );
        });
        if response.should_close() {
            answer = Some(false);
        }
        match answer {
            Some(true) => {
                self.confirm_layout = false;
                self.layout_text = Default::default();
                self.layout_restored = Some(std::mem::take(&mut prefs.layout));
            }
            Some(false) => self.confirm_layout = false,
            None => {}
        }
    }

    fn pane_ui(
        &mut self,
        ui: &mut egui::Ui,
        runtime: &Handle,
        prefs: &mut Preferences,
        fonts: Option<&[MonoFont]>,
        catalog: &mut Catalog,
    ) {
        match self.pane {
            Pane::Appearance => self.appearance_ui(ui, prefs),
            Pane::Session => self.layout_ui(ui, prefs),
            Pane::Terminal => self.terminal_ui(ui, prefs, fonts),
            Pane::Keyboard => self.keyboard_ui(ui, prefs),
            Pane::Commands => self.commands_ui(ui, runtime, catalog),
            Pane::Connection => {
                self.connection_ui(ui, runtime, prefs, catalog);
                self.local_vault_ui(ui);
                self.host_keys_ui(ui, prefs);
            }
            Pane::Catalog => {
                self.data_ui(ui);
                self.team_ui(ui, runtime, catalog);
            }
            Pane::Ai => ai_ui(ui, prefs, catalog),
            Pane::Updates => updates_ui(ui, prefs),
            Pane::About => self.about_ui(ui, prefs),
        }
    }
}

/// "IA (MCP)": MCP on or off, how to set up a client, and the teams the
/// AI may reach.
fn ai_ui(ui: &mut egui::Ui, prefs: &mut Preferences, catalog: &Catalog) {
    components::section_title(ui, &t!("mcp-settings-title"));
    components::note(ui, &t!("mcp-settings-note"));
    ui.add_space(style::SPACE_3);
    components::checkbox(ui, &mut prefs.mcp.enabled, t!("mcp-settings-enabled"));
    ui.add_space(style::SPACE_3);
    ui.label(t!("mcp-settings-setup"));
    let command = mcp_setup_command();
    // The path of the app may be long: the command wraps over its own lines.
    let text = egui::RichText::new(&command).font(egui::FontId::monospace(style::TEXT_MONO));
    ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Wrap));
    if ui.add(components::ghost(t!("mcp-settings-copy")).icon(Icon::Copy).small()).clicked() {
        ui.ctx().copy_text(command);
    }
    ui.add_space(style::SPACE_4);
    components::section_title(ui, &t!("mcp-settings-read"));
    components::note(ui, &t!("mcp-settings-read-hint"));
    ui.add_space(style::SPACE_2);
    // Raw lines, blank ones too: a line just opened with Enter stays.
    let mut read = prefs.mcp.read_commands.join("\n");
    let edit = egui::TextEdit::multiline(&mut read)
        .font(egui::FontId::monospace(style::TEXT_MONO))
        .desired_rows(4)
        .desired_width(f32::INFINITY);
    if ui.add(edit).changed() {
        prefs.mcp.read_commands = read.split('\n').map(str::to_owned).collect();
    }
    ui.add_space(style::SPACE_4);
    components::section_title(ui, &t!("mcp-settings-screen-title"));
    components::note(ui, &t!("mcp-settings-screen-hint"));
    ui.add_space(style::SPACE_2);
    components::checkbox(ui, &mut prefs.mcp.screen, t!("mcp-settings-screen"));
    ui.add_space(style::SPACE_2);
    ui.horizontal(|ui| {
        ui.label(t!("mcp-settings-task-minutes"));
        ui.add(egui::DragValue::new(&mut prefs.mcp.task_minutes).range(1..=240));
    });
    ui.add_space(style::SPACE_4);
    components::section_title(ui, &t!("mcp-settings-teams"));
    components::note(ui, &t!("mcp-settings-teams-hint"));
    ui.add_space(style::SPACE_2);
    if catalog.teams.is_empty() {
        components::note(ui, &t!("mcp-settings-no-teams"));
    }
    for team in &catalog.teams {
        let mut allowed = prefs.mcp.teams.contains(&team.id);
        components::checkbox(ui, &mut allowed, team.name.clone());
        if allowed {
            prefs.mcp.teams.insert(team.id.clone());
        } else {
            prefs.mcp.teams.remove(&team.id);
        }
    }
}

/// `claude mcp add` with the path of this copy of the app, which the
/// Windows installer does not put on the `PATH`.
fn mcp_setup_command() -> String {
    let exe = std::env::current_exe().ok().map(|exe| exe.display().to_string());
    let exe = match exe {
        Some(exe) if exe.contains(' ') => format!("\"{exe}\""),
        Some(exe) => exe,
        None => "trinect".to_owned(),
    };
    format!("claude mcp add trinect -- {exe} mcp") // shell
}

/// "Atualizações": the check, its channel, and what a newer release
/// brings, installed as this copy of the app allows.
fn updates_ui(ui: &mut egui::Ui, prefs: &mut Preferences) {
    use crate::update::{Channel, Done, Format, State, Updater};
    let theme = theme::current(ui.ctx());
    static FORMAT: std::sync::LazyLock<Format> = std::sync::LazyLock::new(Format::detect);
    let format = &*FORMAT;
    let updater = Updater::global();
    components::section_title(ui, &t!("settings-pane-updates"));
    components::note(ui, &t!("update-note", version = VERSION, format = format.label()));
    ui.add_space(style::SPACE_3);
    components::checkbox(ui, &mut prefs.update_check, t!("update-check-at-start"));
    ui.add_space(style::SPACE_2);
    ui.horizontal(|ui| {
        ui.label(t!("update-channel"));
        let label = |channel: Channel| match channel {
            Channel::Stable => t!("update-channel-stable"),
            Channel::Pre => t!("update-channel-pre"),
        };
        egui::ComboBox::from_id_salt("update-channel").selected_text(label(prefs.update_channel)).show_ui(
            ui,
            |ui| {
                for channel in [Channel::Stable, Channel::Pre] {
                    ui.selectable_value(&mut prefs.update_channel, channel, label(channel));
                }
            },
        );
    });
    ui.add_space(style::SPACE_3);
    let state = updater.state();
    let busy = matches!(state, State::Checking | State::Downloading(_));
    let check = components::button(t!("update-check-now")).icon(Icon::Refresh);
    if ui.add_enabled(!busy, check).clicked() {
        updater.check(ui.ctx(), prefs.update_channel);
    }
    ui.add_space(style::SPACE_3);
    let notes = |ui: &mut egui::Ui, release: &crate::update::Release| {
        if release.notes.is_empty() {
            return;
        }
        ui.add_space(style::SPACE_2);
        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
            ui.add(egui::Label::new(egui::RichText::new(&release.notes).size(style::TEXT_CAPTION)).wrap());
        });
    };
    match &state {
        State::Idle => {}
        State::Checking => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t!("update-checking"));
            });
        }
        State::UpToDate => {
            ui.label(
                egui::RichText::new(t!("update-up-to-date", version = VERSION)).color(theme.ok.color32()),
            );
        }
        State::Failed(error) => components::field_error(ui, &t!("update-failed", error = error.as_str())),
        State::Available(release) => {
            ui.label(
                egui::RichText::new(t!("update-available", version = release.version.as_str()))
                    .strong()
                    .color(theme.text_strong.color32()),
            );
            notes(ui, release);
            ui.add_space(style::SPACE_2);
            ui.horizontal_wrapped(|ui| {
                if *format != Format::Manual {
                    let label = match format {
                        Format::Deb => t!("update-download-deb"),
                        _ => t!("update-download-install"),
                    };
                    if ui.add(components::primary(label).icon(Icon::Download)).clicked() {
                        updater.download(ui.ctx(), release.clone(), format.clone());
                    }
                }
                if ui.add(components::button(t!("update-open-page")).icon(Icon::External)).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(&release.page));
                }
            });
            if *format == Format::Manual {
                components::note(ui, &t!("update-manual"));
            }
        }
        State::Downloading(release) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t!("update-downloading", version = release.version.as_str()));
            });
        }
        State::Ready(release, done) => {
            ui.label(
                egui::RichText::new(t!("update-verified", version = release.version.as_str()))
                    .color(theme.ok.color32()),
            );
            ui.add_space(style::SPACE_2);
            match done {
                Done::Command(command) => {
                    components::note(ui, &t!("update-deb-command"));
                    components::fingerprint_box(ui, command);
                    if ui.add(components::button(t!("update-copy-command")).icon(Icon::Copy)).clicked() {
                        ui.ctx().copy_text(command.clone());
                    }
                }
                Done::Restart(_) | Done::Installer(_) => {
                    let label = match done {
                        Done::Restart(_) => t!("update-restart"),
                        _ => t!("update-run-installer"),
                    };
                    if ui.add(components::primary(label).icon(Icon::Refresh)).clicked() {
                        match crate::update::launch(done) {
                            Ok(()) => ui
                                .ctx()
                                .send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close),
                            Err(error) => components::field_error(ui, &error),
                        }
                    }
                }
            }
        }
    }
}

/// Width of the scope list of a command card, as in the mockup.
const SCOPE_WIDTH: f32 = 184.0;
/// Fields of the team form, as `.fieldset .form` leaves them.
const TEAM_FIELD: f32 = 360.0;

impl SettingsView {
    /// `sessao` of the mockup: the default layout and its restore.
    fn layout_ui(&mut self, ui: &mut egui::Ui, prefs: &mut Preferences) {
        let layout = &mut prefs.layout;
        let texts = &mut self.layout_text;
        let blocks = [
            (
                t!("settings-layout-title"),
                [(t!("settings-layout-sftp-width"), 0), (t!("settings-layout-ssh-width"), 1)],
                t!("settings-layout-hint"),
            ),
            (
                t!("settings-narrow-title"),
                [(t!("settings-layout-sftp-height"), 2), (t!("settings-layout-ssh-height"), 3)],
                t!("settings-narrow-hint"),
            ),
        ];
        for (title, rows, hint) in blocks {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                components::section_title(ui, &title);
                components::form_grid(ui, ("layout", &title), |ui| {
                    for (label, slot) in rows {
                        components::form_label(ui, &label);
                        let (value, range) = match slot {
                            0 => (&mut layout.sftp_width, session_layout::COLUMN_MIN[0]..=LAYOUT_WIDTH_MAX),
                            1 => (&mut layout.ssh_width, session_layout::COLUMN_MIN[2]..=LAYOUT_WIDTH_MAX),
                            2 => (&mut layout.sftp_height, session_layout::ROW_MIN..=session_layout::ROW_MAX),
                            _ => (&mut layout.ssh_height, session_layout::ROW_MIN..=session_layout::ROW_MAX),
                        };
                        ui.horizontal(|ui| {
                            number_field(ui, &mut texts[slot], value, range, FIELD_NUMBER);
                            ui.label(t!("settings-pixels"));
                        });
                        ui.end_row();
                    }
                    components::form_hint(ui, &hint);
                });
            });
        }
        if ui.add(components::button(t!("settings-layout-restore")).icon(Icon::Refresh)).clicked() {
            self.confirm_layout = true;
        }
    }

    /// The `conexao` pane: what happens to a connection and the machine
    /// state test, then the VNC picture and the SSH files.
    fn connection_ui(
        &mut self,
        ui: &mut egui::Ui,
        runtime: &Handle,
        prefs: &mut Preferences,
        catalog: &Catalog,
    ) {
        components::form_grid(ui, "connection", |ui| {
            components::form_label(ui, &t!("settings-reconnect"));
            components::checkbox(ui, &mut prefs.auto_reconnect, t!("settings-auto-reconnect-hint"));
            ui.end_row();
            components::form_label(ui, &t!("settings-machine-summary"));
            components::checkbox(ui, &mut prefs.machine_summary, t!("settings-machine-summary-hint"));
            ui.end_row();
            components::form_label(ui, &t!("settings-open-many"));
            ui.horizontal(|ui| {
                let mut above = prefs.open_many_ask_above as f32;
                let range = *OPEN_MANY_ASK.start() as f32..=*OPEN_MANY_ASK.end() as f32;
                if number_field(ui, &mut self.open_many_text, &mut above, range, FIELD_NUMBER) {
                    prefs.open_many_ask_above = above as usize;
                }
                ui.label(t!("settings-open-many-unit"));
            });
            ui.end_row();
            components::form_hint(ui, &t!("settings-open-many-hint", batch = crate::open_queue::BATCH));
        });
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            components::section_title(ui, &t!("settings-check-title"));
            components::form_grid(ui, "check", |ui| {
                components::form_label(ui, &t!("settings-check-when"));
                note_box(ui, &t!("settings-check-manual-hint"));
                ui.end_row();
                components::form_label(ui, &t!("settings-check-what"));
                note_box(ui, &t!("settings-check-what-text"));
                ui.end_row();
                components::form_label(ui, &t!("settings-check-cost"));
                let ports: usize = catalog
                    .connections
                    .iter()
                    .map(|connection| {
                        usize::from(connection.services.uses_ssh_login())
                            + usize::from(connection.services.vnc)
                    })
                    .sum();
                note_box(
                    ui,
                    &t!(
                        "settings-check-cost-text",
                        count = catalog.connections.len(),
                        ports = ports,
                        parallel = crate::port_check::MAX_PARALLEL
                    ),
                );
                ui.end_row();
            });
        });
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            components::section_title(ui, "VNC");
            components::form_grid(ui, "vnc", |ui| {
                components::form_label(ui, &t!("settings-jpeg-quality"));
                level_ui(
                    ui,
                    "jpeg",
                    &mut prefs.jpeg_quality,
                    &t!("settings-lossless"),
                    6,
                    &t!("settings-jpeg-hint"),
                );
                ui.end_row();
                components::form_label(ui, &t!("settings-compression"));
                level_ui(
                    ui,
                    "compression",
                    &mut prefs.compress_level,
                    &t!("settings-server-default"),
                    6,
                    &t!("settings-compression-hint"),
                );
                ui.end_row();
                thumbnail_rows(ui, prefs);
            });
        });
        self.ssh_ui(ui, runtime, prefs);
    }

    /// "Cofre local de senhas": created, unlocked or locked here, for
    /// sessions where the system vault does not answer.
    fn local_vault_ui(&mut self, ui: &mut egui::Ui) {
        use crate::local_vault::{self, Status};
        let status = local_vault::status();
        let mut run = false;
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            components::section_title(ui, &t!("settings-vault-title"));
            components::form_grid(ui, "local-vault", |ui| {
                components::form_label(ui, &t!("settings-vault-state"));
                let path = local_vault::path().map(|path| path.display().to_string()).unwrap_or_default();
                let text = match status {
                    Status::Absent => t!("settings-vault-absent"),
                    Status::Locked => t!("settings-vault-locked"),
                    Status::Unlocked => t!("settings-vault-unlocked", path = path),
                };
                note_box(ui, &text);
                ui.end_row();
                if status != Status::Unlocked {
                    components::form_label(ui, &t!("settings-vault-password"));
                    let field = egui::TextEdit::singleline(&mut self.vault_password)
                        .password(true)
                        .desired_width(TEAM_FIELD);
                    let field = components::field(ui, field, None);
                    run |= field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    ui.end_row();
                }
                if status == Status::Absent {
                    components::form_label(ui, &t!("settings-vault-confirm"));
                    let field = egui::TextEdit::singleline(&mut self.vault_confirm)
                        .password(true)
                        .desired_width(TEAM_FIELD);
                    let field = components::field(ui, field, None);
                    run |= field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    ui.end_row();
                }
                ui.label("");
                let label = match status {
                    Status::Absent => t!("settings-vault-create"),
                    Status::Locked => t!("settings-vault-unlock"),
                    Status::Unlocked => t!("settings-vault-lock"),
                };
                run |= ui.add(components::button(label)).clicked();
                ui.end_row();
            });
            if let Some((ok, message)) = &self.vault_message {
                let theme = theme::current(ui.ctx());
                let color = if *ok { theme.ok } else { theme.danger };
                let text = egui::RichText::new(message).size(style::TEXT_CAPTION).color(color.color32());
                ui.add(egui::Label::new(text).wrap());
            }
        });
        if !run {
            return;
        }
        let done = match status {
            Status::Absent => vault_password_error(&self.vault_password, &self.vault_confirm)
                .map_or_else(|| local_vault::create_here(&self.vault_password), Err)
                .map(|()| t!("settings-vault-created")),
            Status::Locked => {
                local_vault::unlock_here(&self.vault_password).map(|()| t!("settings-vault-opened"))
            }
            Status::Unlocked => {
                local_vault::lock();
                Ok(t!("settings-vault-closed"))
            }
        };
        self.vault_message = Some(match done {
            Ok(text) => (true, text),
            Err(error) => (false, error),
        });
        self.vault_password.clear();
        self.vault_confirm.clear();
    }

    fn ssh_ui(&mut self, ui: &mut egui::Ui, runtime: &Handle, prefs: &mut Preferences) {
        let default_known_hosts = known_hosts::default_path().map(|path| path.display().to_string());
        let default_keys = std::env::home_dir().map(|home| home.join(".ssh").display().to_string());
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            components::section_title(ui, "SSH");
            components::form_grid(ui, "ssh", |ui| {
                components::form_label(ui, &t!("settings-known-hosts"));
                let field = components::field(
                    ui,
                    egui::TextEdit::singleline(&mut self.known_hosts_text)
                        .hint_text(default_known_hosts.unwrap_or_default())
                        .font(egui::TextStyle::Monospace)
                        .clip_text(true)
                        .desired_width(f32::INFINITY),
                    None,
                );
                if field.changed() {
                    prefs.known_hosts = path_or_none(&self.known_hosts_text);
                    self.host_keys = None;
                }
                ui.end_row();
                components::form_label(ui, &t!("settings-new-host-key"));
                egui::ComboBox::from_id_salt("host-keys")
                    .width(SELECT_M)
                    .selected_text(prefs.host_keys.label())
                    .show_ui(ui, |ui| {
                        for host_keys in HostKeys::ALL {
                            ui.selectable_value(&mut prefs.host_keys, host_keys, host_keys.label());
                        }
                    });
                ui.end_row();
                components::form_hint(ui, &t!("settings-new-host-key-hint"));
                components::form_label(ui, &t!("settings-keys-dir"));
                let field = components::path_field(
                    ui,
                    runtime,
                    "settings-keys-dir",
                    &mut self.keys_dir_text,
                    PathPick::Folder,
                    default_keys.as_deref(),
                    false,
                );
                if field.changed() {
                    prefs.ssh_keys_dir = path_or_none(&self.keys_dir_text);
                }
                ui.end_row();
                components::form_hint(ui, &t!("settings-keys-dir-hint"));
            });
        });
    }

    /// `dados` of the mockup: where the catalog lives and the ways in and
    /// out of it.
    fn data_ui(&mut self, ui: &mut egui::Ui) {
        let path = catalog_path();
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            components::section_title(ui, &t!("settings-catalog-file"));
            components::fingerprint_box(ui, &path.as_deref().map(home_relative).unwrap_or_default());
            ui.add_space(6.0);
            components::note(ui, &t!("settings-data-note"));
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                let folder = path.as_ref().and_then(|path| path.parent().map(PathBuf::from));
                let open = components::button(t!("settings-open-folder")).icon(Icon::Folder);
                if ui.add_enabled(folder.is_some(), open).clicked()
                    && let Some(folder) = folder
                {
                    self.error = open_folder(&folder).err();
                }
                if ui.add(components::button(t!("settings-export-toml")).icon(Icon::Export)).clicked() {
                    self.catalog_request = Some(CatalogAction::Export);
                }
                if ui.add(components::button(t!("settings-import-toml")).icon(Icon::Import)).clicked() {
                    self.catalog_request = Some(CatalogAction::Import);
                }
            });
            if let Some(error) = &self.error {
                ui.add_space(style::SPACE_2);
                components::field_error(ui, error);
            }
        });
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            components::section_title(ui, &t!("settings-import-other"));
            ui.horizontal_wrapped(|ui| {
                let ssh = components::button(t!("settings-import-ssh")).icon(Icon::Import);
                if ui.add(ssh).clicked() {
                    self.catalog_request = Some(CatalogAction::ImportFrom(crate::import::Source::SshConfig));
                }
                let other = components::button(t!("settings-import-program")).icon(Icon::Import);
                if ui.add(other).clicked() {
                    self.catalog_request = Some(CatalogAction::ImportFrom(crate::import::Source::Remmina));
                }
            });
            ui.add_space(6.0);
            components::note(ui, &t!("settings-import-note"));
        });
    }

    /// The `equipe` pane of the mockup: one row per source in one box, then
    /// the form to add one.
    fn team_ui(&mut self, ui: &mut egui::Ui, runtime: &Handle, catalog: &Catalog) {
        let theme = theme::current(ui.ctx());
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            components::section_title(ui, &t!("settings-team-title"));
            components::note(ui, &t!("settings-team-note"));
        });
        egui::Frame::new()
            .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
            .corner_radius(egui::CornerRadius::same(style::RADIUS_M))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = egui::vec2(style::SPACE_2, 0.0);
                if catalog.teams.is_empty() {
                    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                        ui.label(egui::RichText::new(t!("team-none")).size(style::TEXT_CAPTION));
                    });
                }
                for (index, source) in catalog.teams.iter().enumerate() {
                    if index > 0 {
                        let y = ui.cursor().top();
                        ui.painter().hline(
                            ui.max_rect().x_range(),
                            y + 0.5,
                            egui::Stroke::new(style::STROKE_THIN, theme.border.color32()),
                        );
                        ui.add_space(style::STROKE_THIN);
                    }
                    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let count = catalog
                            .connections
                            .iter()
                            .filter(|c| crate::team::team_id(&c.folder) == Some(source.id.as_str()))
                            .count();
                        let syncing = self.team_syncing.as_deref() == Some(source.id.as_str());
                        let failed = self
                            .team_error
                            .as_ref()
                            .filter(|(id, _)| *id == source.id && !syncing)
                            .map(|(_, error)| error.clone());
                        let buttons = 103.0 + style::CONTROL_HEIGHT_SMALL + style::SPACE_1;
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width() - buttons - style::SPACE_3);
                                ui.spacing_mut().item_spacing.y = style::SPACE_1;
                                let caption =
                                    |text: String| egui::RichText::new(text).size(style::TEXT_CAPTION);
                                ui.label(
                                    egui::RichText::new(&source.name)
                                        .font(style::strong(style::TEXT_CAPTION))
                                        .color(theme.text_strong.color32()),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&source.source)
                                            .font(style::monospace(style::TEXT_CAPTION))
                                            .color(theme.text_weak.color32()),
                                    )
                                    .truncate(),
                                );
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let (dot, _) =
                                        ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                                    let color = if failed.is_some() {
                                        theme.danger
                                    } else if source.synced.is_some() {
                                        theme.ok
                                    } else {
                                        theme.warn
                                    };
                                    ui.painter().circle_filled(dot.center(), 4.0, color.color32());
                                    let state = if syncing {
                                        t!("team-syncing")
                                    } else if source.synced.is_some() {
                                        t!("team-synced-at", at = crate::catalog_view::clock(source.synced))
                                    } else {
                                        t!("team-never-synced")
                                    };
                                    ui.label(caption(t!("team-state", state = state, count = count)));
                                });
                                if let Some(error) = failed {
                                    let text =
                                        t!("team-sync-failed", team = source.name.as_str(), error = error);
                                    let text = caption(text).color(theme.danger.color32());
                                    ui.add(egui::Label::new(text).wrap());
                                }
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = style::SPACE_1;
                                let hint = t!("team-remove-hint", team = source.name.as_str());
                                if components::icon_button(ui, Icon::Trash, hint).clicked() {
                                    self.team_removing = Some(source.id.clone());
                                }
                                let sync = components::button(t!("team-sync")).icon(Icon::Refresh).small();
                                if ui.add_enabled(self.team_syncing.is_none(), sync).clicked() {
                                    self.team_error = None;
                                    self.team_request = Some(TeamRequest::Sync(source.id.clone()));
                                }
                            });
                        });
                        if self.team_removing.as_deref() == Some(source.id.as_str()) {
                            ui.add_space(style::SPACE_2);
                            ui.label(
                                egui::RichText::new(t!("team-remove-text", count = count))
                                    .size(style::TEXT_CAPTION),
                            );
                            ui.add_space(style::SPACE_2);
                            ui.horizontal(|ui| {
                                if ui.add(components::button(t!("app-cancel")).small()).clicked() {
                                    self.team_removing = None;
                                }
                                if ui.add(components::danger(t!("team-remove")).small()).clicked() {
                                    self.team_removing = None;
                                    self.team_request = Some(TeamRequest::Remove(source.id.clone()));
                                }
                            });
                        }
                    });
                }
            });
        let Some(form) = &mut self.team_form else {
            if ui.add(components::button(t!("team-add")).icon(Icon::Plus)).clicked() {
                self.team_form = Some(TeamForm::default());
            }
            return;
        };
        let mut close = false;
        egui::Frame::new()
            .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
            .corner_radius(egui::CornerRadius::same(style::RADIUS_M))
            .inner_margin(egui::Margin::same(style::SPACE_3 as i8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(
                    egui::RichText::new(t!("team-add-legend"))
                        .font(style::strong(style::TEXT_BODY))
                        .color(theme.text_strong.color32()),
                );
                ui.add_space(style::SPACE_2);
                let missing = t!("settings-required");
                components::form_grid(ui, "team-form", |ui| {
                    components::form_label(ui, &t!("team-name"));
                    let name_missing = form.tried && form.name.trim().is_empty();
                    let name = egui::TextEdit::singleline(&mut form.name)
                        .hint_text(t!("team-name-hint"))
                        .desired_width(TEAM_FIELD);
                    let response = components::form_field(ui, name, name_missing);
                    if form.name.is_empty()
                        && !form.tried
                        && !response.has_focus()
                        && ui.memory(|m| m.focused().is_none())
                    {
                        response.request_focus();
                    }
                    ui.end_row();
                    if name_missing {
                        ui.label("");
                        components::field_error(ui, &missing);
                        ui.end_row();
                    }
                    components::form_label(ui, &t!("team-path"));
                    let source_missing = form.tried && form.source.trim().is_empty();
                    ui.allocate_ui(egui::vec2(TEAM_FIELD, style::CONTROL_HEIGHT), |ui| {
                        components::path_field(
                            ui,
                            runtime,
                            "team-source",
                            &mut form.source,
                            PathPick::File(&["toml"]),
                            Some("https://intranet.example.org/equipe.toml"),
                            source_missing,
                        )
                    });
                    ui.end_row();
                    if source_missing {
                        ui.label("");
                        components::field_error(ui, &missing);
                        ui.end_row();
                    }
                    ui.label("");
                    ui.horizontal(|ui| {
                        if ui.add(components::button(t!("app-cancel"))).clicked() {
                            close = true;
                        }
                        let add = components::primary(t!("team-add-sync"));
                        let submit = ui.input(|input| input.key_pressed(egui::Key::Enter))
                            && ui.memory(|memory| memory.focused().is_some());
                        if ui.add_enabled(self.team_syncing.is_none(), add).clicked() || submit {
                            form.tried = true;
                            if !form.name.trim().is_empty() && !form.source.trim().is_empty() {
                                self.team_request = Some(TeamRequest::Add(crate::team::Source::new(
                                    format!("t{}", crate::catalog::new_id()),
                                    form.name.trim().to_string(),
                                    form.source.trim().to_string(),
                                )));
                                close = true;
                            }
                        }
                    });
                    ui.end_row();
                });
            });
        if close {
            self.team_form = None;
        }
    }

    /// `commandsPane` of the mockup, as a list that keeps its height with
    /// any number of commands: a filter, a row per command grouped by
    /// scope, and the card of the one picked under it.
    /// The commands of a team are the team's: they are neither listed nor
    /// changed here, imported over nor exported, and the indices of the
    /// pane are those of this person's commands alone, which a sync does
    /// not move.
    fn commands_ui(&mut self, ui: &mut egui::Ui, runtime: &Handle, catalog: &mut Catalog) {
        let mut team = Vec::new();
        let mut index = 0;
        catalog.commands.retain(|command| {
            let of_team = crate::team::team_id(&command.scope).is_some();
            if of_team {
                team.push((index, command.clone()));
            }
            index += 1;
            !of_team
        });
        self.personal_commands_ui(ui, runtime, catalog);
        for (index, command) in team {
            catalog.commands.insert(index.min(catalog.commands.len()), command);
        }
    }

    fn personal_commands_ui(&mut self, ui: &mut egui::Ui, runtime: &Handle, catalog: &mut Catalog) {
        let theme = theme::current(ui.ctx());
        components::note(ui, &t!("settings-commands-note"));
        let scopes: Vec<String> = std::iter::once(String::new())
            .chain(catalog.folders.iter().filter(|folder| crate::team::team_id(folder).is_none()).cloned())
            .collect();
        let scope_label = |scope: &str| {
            if scope.is_empty() { t!("terminal-commands-all") } else { scope.replace('/', " / ") }
        };
        if self.command_open.is_some_and(|index| index >= catalog.commands.len()) {
            self.command_open = None;
        }
        self.command_open = drop_blank_commands(&mut catalog.commands, self.command_open);
        let mut delete = None;
        let mut changed = false;
        if !catalog.commands.is_empty() {
            let edit = egui::TextEdit::singleline(&mut self.command_filter)
                .hint_text(t!("settings-commands-filter"));
            components::small_field(ui, edit, HOST_KEYS_FILTER_WIDTH);
            let rows = command_rows(&catalog.commands, &self.command_filter);
            if rows.is_empty() {
                components::note(ui, &t!("settings-commands-none"));
            } else {
                let line = egui::Stroke::new(style::STROKE_THIN, theme.border.color32());
                egui::Frame::new()
                    .stroke(line)
                    .corner_radius(egui::CornerRadius::same(style::RADIUS_M))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("settings-commands")
                            .max_height(COMMANDS_HEIGHT)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.spacing_mut().item_spacing = egui::vec2(style::SPACE_2, 0.0);
                                for index in rows {
                                    let command = &catalog.commands[index];
                                    let open = self.command_open == Some(index);
                                    let scope = scope_label(&command.scope);
                                    if command_row(ui, &theme, command, &scope, open).clicked() {
                                        self.command_open = (!open).then_some(index);
                                    }
                                }
                            });
                    });
            }
        }
        if let Some(index) = self.command_open {
            let command = &mut catalog.commands[index];
            egui::Frame::new()
                .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
                .corner_radius(egui::CornerRadius::same(style::RADIUS_M))
                .inner_margin(egui::Margin::same(style::SPACE_2 as i8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    ui.horizontal(|ui| {
                        let room = ui.available_width() - SCOPE_WIDTH - style::CONTROL_HEIGHT_SMALL - 12.0;
                        let name = egui::TextEdit::singleline(&mut command.name)
                            .hint_text(t!("settings-command-name-hint"))
                            .font(egui::FontId::proportional(style::TEXT_CAPTION))
                            .desired_width(room);
                        changed |= components::field(ui, name, None).changed();
                        egui::ComboBox::from_id_salt(("command-scope", index))
                            .width(SCOPE_WIDTH)
                            .height(f32::INFINITY)
                            .selected_text(scope_label(&command.scope))
                            .show_ui(ui, |ui| {
                                for scope in &scopes {
                                    let label = scope_label(scope);
                                    changed |= ui
                                        .selectable_value(&mut command.scope, scope.clone(), label)
                                        .changed();
                                }
                            });
                        let hint = t!("settings-command-delete", name = command.name.as_str());
                        if components::icon_button(ui, Icon::Trash, hint).clicked() {
                            delete = Some(index);
                        }
                    });
                    let line = egui::TextEdit::singleline(&mut command.command)
                        .hint_text(t!("settings-command-line-hint"))
                        .font(style::monospace(style::TEXT_CAPTION))
                        .desired_width(f32::INFINITY);
                    changed |= components::field(ui, line, None).changed();
                    ui.horizontal(|ui| {
                        let options =
                            [(None, t!("settings-command-run")), (None, t!("settings-command-paste"))];
                        let chosen = usize::from(command.paste);
                        if let Some(picked) =
                            components::segmented_small(ui, &options, chosen, &t!("settings-command-mode"))
                        {
                            changed |= command.paste != (picked == 1);
                            command.paste = picked == 1;
                        }
                        let words = crate::multi_run::danger_words(&command.command);
                        let hint = if command.paste {
                            t!("settings-command-confirm-paste")
                        } else if words.is_empty() {
                            t!("settings-command-confirm-hint")
                        } else {
                            t!("settings-command-confirm-always", words = words.join(", "))
                        };
                        let mut checked = !command.paste && command.needs_confirm();
                        let enabled = !command.paste && words.is_empty();
                        let check = ui
                            .add_enabled_ui(enabled, |ui| {
                                components::checkbox(ui, &mut checked, t!("settings-command-confirm"))
                            })
                            .inner;
                        if check.on_hover_text(&hint).on_disabled_hover_text(&hint).changed() {
                            command.confirm = checked;
                            changed = true;
                        }
                    });
                });
        }
        if let Some(index) = delete {
            let gone = catalog.commands.remove(index);
            self.command_deleted = Some(gone.name);
            self.command_open = None;
            changed = true;
        }
        components::note(ui, &t!("settings-commands-vars"));
        components::note(ui, &t!("settings-commands-danger"));
        ui.horizontal(|ui| {
            if ui.add(components::button(t!("settings-command-add")).icon(Icon::Plus)).clicked() {
                let name = t!("settings-command-new");
                catalog.commands.push(SavedCommand { name, ..Default::default() });
                self.command_filter.clear();
                self.command_open = Some(catalog.commands.len() - 1);
                changed = true;
            }
            if ui.add(components::button(t!("settings-commands-import")).icon(Icon::Import)).clicked() {
                self.command_file = Some(CommandFile { export: false, path: default_library_path() });
            }
            let export = components::button(t!("settings-commands-export")).icon(Icon::Export);
            if ui.add_enabled(!catalog.commands.is_empty(), export).clicked() {
                self.command_file = Some(CommandFile { export: true, path: default_library_path() });
            }
        });
        changed |= self.command_file_ui(ui, runtime, catalog);
        self.commands_changed |= changed;
    }

    /// The path of the library being imported or exported, under the
    /// buttons; whether the import added commands.
    fn command_file_ui(&mut self, ui: &mut egui::Ui, runtime: &Handle, catalog: &mut Catalog) -> bool {
        let mut added = false;
        if let Some(file) = &mut self.command_file {
            let mut run = false;
            let mut cancel = false;
            ui.horizontal(|ui| {
                let field = egui::TextEdit::singleline(&mut file.path)
                    .font(style::monospace(style::TEXT_CAPTION))
                    .hint_text(t!("settings-commands-file"));
                let room = ui.available_width() - 2.0 * SCOPE_WIDTH;
                let field = components::small_field(ui, field, room.max(SCOPE_WIDTH));
                run = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                let browse = components::button(t!("browse")).icon(Icon::FolderOpen).small();
                let pick = if file.export { PathPick::Save(&["toml"]) } else { PathPick::File(&["toml"]) };
                if let Some(picked) =
                    components::browse(ui, browse, runtime, "settings-commands-file", pick, &file.path)
                {
                    file.path = picked.display().to_string();
                }
                let label =
                    if file.export { t!("settings-commands-export") } else { t!("settings-commands-import") };
                run |= ui.add(components::primary(label).small()).clicked();
                cancel = ui.add(components::button(t!("app-cancel")).small()).clicked();
            });
            if run {
                let path = std::path::Path::new(file.path.trim());
                self.command_message = Some(if file.export {
                    match export_commands(&catalog.commands, path) {
                        Ok(count) => {
                            (true, t!("settings-commands-exported", count = count, path = file.path.trim()))
                        }
                        Err(error) => (false, t!("settings-commands-export-failed", error = error)),
                    }
                } else {
                    match import_commands(&mut catalog.commands, path) {
                        Ok(count) => {
                            added = count > 0;
                            (true, t!("settings-commands-imported", count = count, path = file.path.trim()))
                        }
                        Err(error) => (false, t!("settings-commands-import-failed", error = error)),
                    }
                });
            }
            if run || cancel {
                self.command_file = None;
            }
        }
        if let Some((ok, message)) = &self.command_message {
            let theme = theme::current(ui.ctx());
            let color = if *ok { theme.ok } else { theme.danger };
            let text = egui::RichText::new(message).size(style::TEXT_CAPTION).color(color.color32());
            ui.add(egui::Label::new(text).wrap());
        }
        added
    }
}

/// Why a new master password is refused, if it is.
fn vault_password_error(password: &str, confirm: &str) -> Option<String> {
    if password.chars().count() < crate::local_vault::MIN_PASSWORD {
        Some(t!("settings-vault-short", min = crate::local_vault::MIN_PASSWORD))
    } else if password != confirm {
        Some(t!("settings-vault-mismatch"))
    } else {
        None
    }
}

/// Import or export of the saved commands, with the path being typed.
struct CommandFile {
    export: bool,
    path: String,
}

fn default_library_path() -> String {
    let home = directories::UserDirs::new().map(|dirs| dirs.home_dir().to_path_buf()).unwrap_or_default();
    home.join(COMMANDS_FILE).display().to_string()
}

const COMMANDS_FILE: &str = "trinect-commands.toml";

/// Writes the commands as a catalog file with only `[[command]]` tables,
/// which "Importar catálogo" also reads; how many went.
fn export_commands(commands: &[SavedCommand], path: &std::path::Path) -> Result<usize, String> {
    let library = Catalog { commands: commands.to_vec(), ..Catalog::default() };
    library.save(path)?;
    Ok(commands.iter().filter(|command| !command.is_blank()).count())
}

/// Adds the commands of a library or catalog file whose name is not here
/// yet, as importing a catalog does; how many were added.
fn import_commands(commands: &mut Vec<SavedCommand>, path: &std::path::Path) -> Result<usize, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let library = Catalog::from_toml(&text)?;
    let before = commands.len();
    for command in library.commands {
        if !command.is_blank() && !commands.iter().any(|known| known.name == command.name) {
            commands.push(command);
        }
    }
    Ok(commands.len() - before)
}

/// Height of the list of saved commands: about eight rows.
const COMMANDS_HEIGHT: f32 = 8.0 * COMMAND_ROW;
const COMMAND_ROW: f32 = 30.0;

/// Leaves only the command being edited without a line to send, so a
/// command added and left empty does not stay as a blank row; the new index
/// of the open one.
fn drop_blank_commands(commands: &mut Vec<SavedCommand>, open: Option<usize>) -> Option<usize> {
    let open = open.map(|open| open - commands[..open].iter().filter(|command| command.is_blank()).count());
    let mut index = 0;
    commands.retain(|command| {
        let keep = !command.is_blank() || open == Some(index);
        index += usize::from(keep);
        keep
    });
    open
}

/// The commands `filter` finds by name or text, those for every connection
/// first and then group by group, each group in the order saved.
fn command_rows(commands: &[SavedCommand], filter: &str) -> Vec<usize> {
    let filter = filter.trim().to_lowercase();
    let mut rows: Vec<usize> = (0..commands.len())
        .filter(|&index| {
            let command = &commands[index];
            filter.is_empty()
                || command.name.to_lowercase().contains(&filter)
                || command.command.to_lowercase().contains(&filter)
        })
        .collect();
    rows.sort_by(|&a, &b| commands[a].scope.cmp(&commands[b].scope));
    rows
}

/// A row of the list: the name, its scope and the start of the command.
fn command_row(
    ui: &mut egui::Ui,
    theme: &AppTheme,
    command: &SavedCommand,
    scope: &str,
    open: bool,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), COMMAND_ROW), egui::Sense::click());
    if open || response.hovered() {
        let fill = if open { theme.selection.color32() } else { theme.hover.color32() };
        ui.painter().rect_filled(rect, 0.0, fill);
    }
    let inner = rect.shrink2(egui::vec2(12.0, 0.0));
    let name_width = (inner.width() * 0.3).min(220.0);
    let scope_width = SCOPE_WIDTH.min(inner.width() * 0.25);
    let cells = [
        (command.name.as_str(), style::proportional(style::TEXT_BODY), theme.text_strong, name_width),
        (scope, style::proportional(style::TEXT_CAPTION), theme.text_weak, scope_width),
        (
            command.command.as_str(),
            style::monospace(style::TEXT_CAPTION),
            theme.text,
            inner.width() - name_width - scope_width - 2.0 * style::SPACE_2,
        ),
    ];
    let mut left = inner.left();
    for (text, font, color, width) in cells {
        let cell = egui::Rect::from_min_size(
            egui::pos2(left, rect.top()),
            egui::vec2(width.max(0.0), rect.height()),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new().max_rect(cell).layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        child.add(
            egui::Label::new(egui::RichText::new(text).font(font).color(color.color32()))
                .truncate()
                .selectable(false),
        );
        left += width + style::SPACE_2;
    }
    let label = format!("{} · {scope}", command.name);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, &label));
    response.on_hover_text(&command.command)
}

/// Line height of the terminal preview, as the mockup's 12 px mono.
const PREVIEW_LINE: f32 = 18.0;
/// Width of a number field of the settings, as `inp(..., '80px')`.
const FIELD_NUMBER: f32 = 80.0;
/// The history field, `inp('history', '100px')`.
const FIELD_HISTORY: f32 = 100.0;
const SELECT_S: f32 = 80.0;
const SELECT_M: f32 = 160.0;
const SELECT_L: f32 = 220.0;
/// Width of the key button of a shortcut row, `.kb-btn`.
const KEY_BUTTON: f32 = 120.0;
/// The "Padrão" column of a shortcut row.
const KEY_DEFAULT: f32 = 72.0;
/// Height of a shortcut row, `.kb-row`.
const KEY_ROW: f32 = 36.0;

/// Quality of the grid thumbnails, in the VNC section: what the server is
/// asked for the small screens.
fn thumbnail_rows(ui: &mut egui::Ui, prefs: &mut Preferences) {
    components::form_label(ui, &t!("settings-thumbnail-quality"));
    egui::ComboBox::from_id_salt("thumbnail-quality")
        .width(SELECT_M)
        .selected_text(prefs.thumbnail_quality.label())
        .show_ui(ui, |ui| {
            for quality in ThumbnailQuality::ALL {
                ui.selectable_value(&mut prefs.thumbnail_quality, quality, quality.label());
            }
        });
    ui.end_row();
    let params = prefs.thumbnail_quality.params();
    components::form_hint(
        ui,
        &t!(
            "settings-thumbnail-params",
            jpeg = params.jpeg_quality,
            compression = params.compress_level,
            width = params.max_width
        ),
    );
}

impl SettingsView {
    /// `sobre` of the mockup: what the app is, the facts asked in a bug
    /// report, where it keeps its files, privacy once, and the way back to
    /// the defaults.
    fn about_ui(&mut self, ui: &mut egui::Ui, prefs: &mut Preferences) {
        let theme = theme::current(ui.ctx());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = style::SPACE_3;
            let (mark, _) = ui.allocate_exact_size(egui::Vec2::splat(32.0), egui::Sense::hover());
            // The bars of `about-mark`, on its 16 point grid.
            let unit = mark.width() / 16.0;
            for (x, width) in [(0.0, 2.0), (4.0, 6.0), (12.0, 4.0)] {
                let bar = egui::Rect::from_min_size(
                    mark.min + egui::vec2(x * unit, 0.0),
                    egui::vec2(width * unit, mark.height()),
                );
                ui.painter().rect_filled(bar, 0.0, theme.text_strong.color32());
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = style::SPACE_1;
                ui.label(
                    egui::RichText::new(APP_NAME)
                        .font(style::strong(style::TEXT_SECTION))
                        .color(theme.text_strong.color32()),
                );
                ui.add(egui::Label::new(t!("settings-about-description")).wrap());
            });
        });
        let system = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
        let folder = catalog_path()
            .and_then(|path| path.parent().map(home_relative))
            .unwrap_or_else(|| t!("settings-no-config-dir"));
        let rows = [
            (t!("settings-about-version"), VERSION.to_string(), true),
            (t!("settings-about-system"), system, true),
            (t!("settings-about-license"), LICENSE.to_string(), false),
            (t!("settings-about-repository"), REPOSITORY.to_string(), true),
            (t!("settings-about-files"), folder, true),
        ];
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = style::SPACE_1;
            ui.spacing_mut().interact_size.y = 0.0;
            for (label, value, mono) in rows {
                ui.horizontal(|ui| {
                    let (cell, _) = ui.allocate_exact_size(egui::vec2(104.0, 17.0), egui::Sense::hover());
                    ui.painter().text(
                        cell.left_center(),
                        egui::Align2::LEFT_CENTER,
                        label,
                        egui::FontId::proportional(style::TEXT_CAPTION),
                        theme.text_weak.color32(),
                    );
                    let font = if mono {
                        style::monospace(style::TEXT_CAPTION)
                    } else {
                        egui::FontId::proportional(style::TEXT_CAPTION)
                    };
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(value).font(font).color(theme.text_strong.color32()),
                        )
                        .selectable(true)
                        .truncate(),
                    );
                });
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.add(components::button(t!("settings-about-releases")).icon(Icon::External)).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(format!("{REPOSITORY}/releases")));
            }
            // Not found when run from cargo: only the packages carry it.
            static NOTICES: std::sync::LazyLock<Option<PathBuf>> = std::sync::LazyLock::new(|| {
                std::env::current_exe().ok().and_then(|exe| third_party_licenses(&exe))
            });
            if let Some(notices) = NOTICES.as_deref()
                && ui.add(components::button(t!("settings-about-third-party")).icon(Icon::External)).clicked()
            {
                self.logs_error = open_folder(notices).err();
            }
        });
        privacy_box(ui);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            components::section_title(ui, &t!("settings-diagnostics-title"));
            let logs = crate::logging::dir();
            components::fingerprint_box(ui, &logs.as_deref().map(home_relative).unwrap_or_default());
            ui.add_space(6.0);
            components::note(ui, &t!("settings-diagnostics-note"));
            ui.add_space(style::SPACE_2);
            components::checkbox(ui, &mut prefs.verbose_log, t!("settings-diagnostics-verbose"));
            ui.add_space(style::SPACE_3);
            ui.horizontal_wrapped(|ui| {
                let open = components::button(t!("settings-diagnostics-open")).icon(Icon::Folder);
                if ui.add_enabled(logs.is_some(), open).clicked()
                    && let Some(logs) = &logs
                {
                    self.logs_error = open_folder(logs).err();
                }
                let restore = components::danger(t!("settings-restore-button")).icon(Icon::Refresh);
                if ui.add(restore).clicked() {
                    self.confirm_restore = true;
                }
            });
            if let Some(error) = &self.logs_error {
                ui.add_space(style::SPACE_2);
                components::field_error(ui, error);
            }
        });
    }
}

/// `privacyHtml` of the mockup, with what the app really reaches.
fn privacy_box(ui: &mut egui::Ui) {
    let theme = theme::current(ui.ctx());
    egui::Frame::new()
        .fill(theme.panel.color32())
        .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
        .corner_radius(egui::CornerRadius::same(style::RADIUS_M))
        .inner_margin(egui::Margin::symmetric(style::SPACE_3 as i8, style::SPACE_2 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = style::SPACE_1;
            let caption = |text: String| {
                egui::RichText::new(text).size(style::TEXT_CAPTION).color(theme.text.color32())
            };
            ui.label(
                egui::RichText::new(t!("settings-privacy-title"))
                    .font(style::strong(style::TEXT_CAPTION))
                    .color(theme.text_strong.color32()),
            );
            ui.add(egui::Label::new(caption(t!("settings-privacy-note"))).wrap());
        });
}

impl SettingsView {
    fn appearance_ui(&mut self, ui: &mut egui::Ui, prefs: &mut Preferences) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            components::section_title(ui, &t!("settings-app-theme"));
            self.theme_grid(ui, prefs);
            if let Some((ok, message)) = &self.theme_message {
                ui.add_space(style::SPACE_2);
                let theme = theme::current(ui.ctx());
                let color = if *ok { theme.ok } else { theme.danger };
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(message).size(style::TEXT_CAPTION).color(color.color32()),
                    )
                    .wrap(),
                );
            }
        });
        components::form_grid(ui, "appearance", |ui| {
            components::form_label(ui, &t!("settings-terminal-theme"));
            self.terminal_theme_picker(ui, prefs);
            ui.end_row();
            ui.label("");
            terminal_preview(ui, &prefs.terminal_theme_for(&theme::current(ui.ctx())));
            ui.end_row();
            if let Some(index) =
                prefs.terminal_themes.iter().position(|custom| custom.name == prefs.terminal_theme)
            {
                let taken = theme_names(prefs);
                let edited = &mut prefs.terminal_themes[index];
                if let Some(name) = name_row(ui, &mut self.terminal_theme_name, &edited.name, &taken) {
                    edited.name = name.clone();
                    prefs.terminal_theme = name;
                }
                let edited = &mut prefs.terminal_themes[index];
                let (normal, bright) = edited.palette.split_at_mut(8);
                for (label, colors) in [
                    (t!("settings-theme-normal-colors"), normal),
                    (t!("settings-theme-bright-colors"), bright),
                ] {
                    components::form_label(ui, &label);
                    ui.horizontal(|ui| {
                        for color in colors {
                            ui.color_edit_button_srgb(&mut color.0);
                        }
                    });
                    ui.end_row();
                }
                color_row(ui, &t!("settings-theme-background"), &mut edited.background);
                color_row(ui, &t!("settings-theme-text"), &mut edited.foreground);
                color_row(ui, &t!("settings-theme-cursor"), &mut edited.cursor);
                color_row(ui, &t!("settings-theme-selection"), &mut edited.selection);
            }
            components::form_label(ui, &t!("settings-ui-scale"));
            egui::ComboBox::from_id_salt("ui-scale")
                .width(SELECT_S + 40.0)
                .selected_text(format!("{}%", prefs.ui_scale))
                .show_ui(ui, |ui| {
                    for scale in UI_SCALES {
                        ui.selectable_value(&mut prefs.ui_scale, scale, format!("{scale}%"));
                    }
                });
            ui.end_row();
            components::form_label(ui, &t!("settings-language"));
            egui::ComboBox::from_id_salt("language")
                .width(SELECT_L)
                .selected_text(prefs.language.label())
                .show_ui(ui, |ui| {
                    for language in Language::ALL {
                        ui.selectable_value(&mut prefs.language, language, language.label());
                    }
                });
            ui.end_row();
            components::form_hint(ui, &t!("settings-language-hint"));
        });
    }

    /// `.themes` of the mockup: the four app themes in one row of cards;
    /// "Personalizado" also opens its editor.
    fn theme_grid(&mut self, ui: &mut egui::Ui, prefs: &mut Preferences) {
        let current = theme::current(ui.ctx());
        let gap = style::SPACE_2;
        let themes = prefs.app_themes();
        let columns = themes.len() as f32;
        let width = ((ui.available_width() - (columns - 1.0) * gap) / columns).floor();
        for row in themes.chunks(themes.len()) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(gap, style::SPACE_1);
                for choice in row {
                    let on = prefs.theme == choice.name;
                    let custom = choice.name == theme::CUSTOM;
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        let name = egui::WidgetText::from(theme::label(&choice.name)).into_galley(
                            ui,
                            Some(egui::TextWrapMode::Truncate),
                            width - 2.0 * style::SPACE_2,
                            egui::FontId::proportional(style::TEXT_BODY),
                        );
                        let height = 4.0 * style::STROKE_THIN
                            + 3.0 * style::SPACE_2
                            + style::THEME_PREVIEW
                            + name.size().y;
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::Button,
                                true,
                                on,
                                theme::label(&choice.name),
                            )
                        });
                        let painter = ui.painter();
                        let radius = egui::CornerRadius::same(style::RADIUS_M);
                        if response.hovered() && !on {
                            painter.rect_filled(rect, radius, current.hover.color32());
                        }
                        let border = if on { current.accent } else { current.border };
                        painter.rect_stroke(
                            rect,
                            radius,
                            egui::Stroke::new(style::STROKE_THIN, border.color32()),
                            egui::StrokeKind::Inside,
                        );
                        if on {
                            // `outline: 1px solid accent` outside the border.
                            painter.rect_stroke(
                                rect,
                                radius,
                                egui::Stroke::new(style::STROKE_THIN, current.accent.color32()),
                                egui::StrokeKind::Outside,
                            );
                        }
                        let inner = rect.shrink(style::STROKE_THIN + style::SPACE_2);
                        let preview = egui::Rect::from_min_size(
                            inner.min,
                            egui::vec2(inner.width(), style::THEME_PREVIEW + 2.0 * style::STROKE_THIN),
                        );
                        let split = preview.left() + (preview.width() * 0.28).round();
                        painter.rect_filled(
                            egui::Rect::from_min_max(preview.min, egui::pos2(split, preview.bottom())),
                            0.0,
                            choice.panel.color32(),
                        );
                        painter.rect_filled(
                            egui::Rect::from_min_max(egui::pos2(split, preview.top()), preview.max),
                            0.0,
                            choice.background.color32(),
                        );
                        painter.rect_filled(
                            egui::Rect::from_min_max(
                                egui::pos2(split, preview.top()),
                                egui::pos2(preview.right(), preview.top() + 4.0),
                            ),
                            0.0,
                            choice.accent.color32(),
                        );
                        painter.rect_stroke(
                            preview,
                            0.0,
                            egui::Stroke::new(style::STROKE_THIN, current.border_strong.color32()),
                            egui::StrokeKind::Inside,
                        );
                        painter.galley(
                            egui::pos2(inner.left(), preview.bottom() + style::SPACE_2),
                            name,
                            current.text_strong.color32(),
                        );
                        if response.clicked() {
                            prefs.theme = choice.name.clone();
                            if custom {
                                self.editor = Some(ThemeEditor::open(prefs));
                            }
                        }
                        components::focus_ring(ui, &response, style::FOCUS_OFFSET);
                        if custom {
                            response.on_hover_text(t!("settings-theme-custom-hint"));
                        }
                    });
                }
            });
            ui.add_space(gap);
        }
    }

    fn terminal_theme_picker(&mut self, ui: &mut egui::Ui, prefs: &mut Preferences) {
        let themes = prefs.terminal_themes();
        let custom = prefs.terminal_themes.iter().position(|custom| custom.name == prefs.terminal_theme);
        let shown = prefs.terminal_theme_for(&theme::current(ui.ctx()));
        let selected = if prefs.terminal_theme == crate::prefs::FOLLOW_APP {
            t!("settings-terminal-follow")
        } else {
            theme::label(&shown.name)
        };
        ui.horizontal(|ui| {
            let buttons = if custom.is_some() { 2 } else { 1 };
            let width = ui.available_width() - buttons as f32 * (style::CONTROL_HEIGHT + style::SPACE_2);
            egui::ComboBox::from_id_salt("terminal-theme").selected_text(selected).width(width).show_ui(
                ui,
                |ui| {
                    ui.selectable_value(
                        &mut prefs.terminal_theme,
                        crate::prefs::FOLLOW_APP.to_owned(),
                        t!("settings-terminal-follow"),
                    );
                    for choice in &themes {
                        ui.selectable_value(
                            &mut prefs.terminal_theme,
                            choice.name.clone(),
                            theme::label(&choice.name),
                        );
                    }
                },
            );
            if components::icon_button(ui, Icon::Copy, t!("settings-theme-copy")).clicked() {
                let source = shown.clone();
                let name = theme::copy_name(
                    &source.name,
                    &theme_names(prefs).iter().map(String::as_str).collect::<Vec<_>>(),
                );
                prefs.terminal_themes.push(TerminalTheme { name: name.clone(), ..source });
                prefs.terminal_theme = name;
            }
            if let Some(index) = custom
                && components::icon_button(ui, Icon::Trash, t!("settings-theme-delete")).clicked()
            {
                prefs.terminal_themes.remove(index);
                prefs.terminal_theme = theme::TRINECT_TERMINAL.into();
            }
        });
    }

    fn terminal_ui(&mut self, ui: &mut egui::Ui, prefs: &mut Preferences, fonts: Option<&[MonoFont]>) {
        components::form_grid(ui, "terminal", |ui| {
            components::form_label(ui, &t!("settings-font"));
            ui.horizontal(|ui| {
                let selected = prefs.terminal_font.clone().unwrap_or_else(|| t!("settings-default-font"));
                egui::ComboBox::from_id_salt("terminal-font")
                    .selected_text(selected)
                    .width(SELECT_L)
                    .height(f32::INFINITY)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut prefs.terminal_font, None, t!("settings-default-font"));
                        for font in fonts.unwrap_or_default() {
                            ui.selectable_value(
                                &mut prefs.terminal_font,
                                Some(font.family.clone()),
                                &font.family,
                            );
                        }
                    });
                if fonts.is_none() {
                    ui.spinner();
                }
            });
            ui.end_row();
            components::form_label(ui, &t!("settings-font-size"));
            let size = prefs.terminal_font_size;
            let mut sizes: Vec<f32> = TERMINAL_SIZES.to_vec();
            if !sizes.contains(&size) {
                sizes.push(size);
                sizes.sort_by(f32::total_cmp);
            }
            egui::ComboBox::from_id_salt("terminal-size")
                .width(SELECT_S)
                .selected_text(format!("{size}"))
                .show_ui(ui, |ui| {
                    for choice in sizes {
                        ui.selectable_value(&mut prefs.terminal_font_size, choice, format!("{choice}"));
                    }
                });
            ui.end_row();
            components::form_label(ui, &t!("settings-scrollback"));
            ui.horizontal(|ui| {
                let mut lines = prefs.terminal_scrollback as f32;
                let range = *SCROLLBACK_LINES.start() as f32..=*SCROLLBACK_LINES.end() as f32;
                if number_field(ui, &mut self.scrollback_text, &mut lines, range, FIELD_HISTORY) {
                    prefs.terminal_scrollback = lines as usize;
                }
                ui.label(t!("settings-lines"));
            });
            ui.end_row();
        });
    }

    fn keyboard_ui(&mut self, ui: &mut egui::Ui, prefs: &mut Preferences) {
        let current = Shortcuts::from_prefs(&prefs.shortcuts);
        if let Some(row) = self.recording
            && let Some(combo) = recorded(ui)
        {
            self.recording = None;
            self.shortcut_check = combo.and_then(|combo| match row {
                Row::Action(action) => {
                    let check = shortcuts::check(&current, action, combo, prefs.release_key());
                    if matches!(check, Check::Free | Check::System | Check::CtrlAlt) {
                        shortcuts::assign(&mut prefs.shortcuts, action, combo);
                    }
                    Some((row, combo, check))
                }
                Row::Release => {
                    let offered = combo.modifiers.is_none() && RELEASE_KEYS.contains(&combo.logical_key);
                    if offered {
                        prefs.release_key = combo.logical_key.name().to_string();
                        None
                    } else {
                        Some((row, combo, Check::Fixed))
                    }
                }
            });
        }
        let current = Shortcuts::from_prefs(&prefs.shortcuts);
        let query = self.shortcut_query.trim().to_lowercase();
        let rows: Vec<(Row, String, String, String)> = Action::ALL
            .iter()
            .map(|action| {
                (
                    Row::Action(*action),
                    action.label(),
                    action.group(),
                    shortcuts::format(current.get(*action)),
                )
            })
            .chain(std::iter::once((
                Row::Release,
                t!("settings-release-key"),
                t!("shortcut-group-sessions"),
                release_key_label(prefs.release_key()),
            )))
            .filter(|(_, label, group, key)| {
                query.is_empty() || format!("{label} {group} {key}").to_lowercase().contains(&query)
            })
            .collect();
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            components::section_title(ui, &t!("settings-shortcuts"));
            ui.horizontal(|ui| {
                let reset = components::button(t!("settings-shortcut-reset-all"));
                let reset_width = 2.0 * (style::BUTTON_PADDING + style::STROKE_THIN)
                    + ui.fonts_mut(|fonts| {
                        fonts
                            .layout_no_wrap(
                                t!("settings-shortcut-reset-all"),
                                egui::FontId::new(style::TEXT_BODY, style::medium()),
                                egui::Color32::WHITE,
                            )
                            .size()
                            .x
                    });
                let edit = egui::TextEdit::singleline(&mut self.shortcut_query)
                    .hint_text(t!("settings-shortcut-search"))
                    .desired_width(ui.available_width() - reset_width - style::SPACE_2);
                components::field(ui, edit, None);
                if ui.add(reset).clicked() {
                    prefs.shortcuts.clear();
                    prefs.release_key = egui::Key::ControlRight.name().to_string();
                    self.shortcut_check = None;
                }
            });
            ui.add_space(style::SPACE_2);
            if rows.is_empty() {
                components::note(ui, &t!("settings-shortcut-none", query = self.shortcut_query.trim()));
            } else {
                self.shortcut_table(ui, prefs, &rows);
            }
            ui.add_space(style::SPACE_2);
            components::note(ui, &t!("settings-shortcut-fixed-note"));
        });
    }

    /// `.kb-table`: one 36 px row per action, the key in a 120 px button
    /// and "Padrão" when it differs from the default.
    fn shortcut_table(
        &mut self,
        ui: &mut egui::Ui,
        prefs: &mut Preferences,
        rows: &[(Row, String, String, String)],
    ) {
        let theme = theme::current(ui.ctx());
        let line = egui::Stroke::new(style::STROKE_THIN, theme.border.color32());
        egui::Frame::new().stroke(line).corner_radius(egui::CornerRadius::same(style::RADIUS_M)).show(
            ui,
            |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = egui::vec2(style::SPACE_2, 0.0);
                for (index, (row, label, group, key)) in rows.iter().enumerate() {
                    if index > 0 {
                        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top() + 0.5, line);
                        ui.add_space(style::STROKE_THIN);
                    }
                    let changed = match row {
                        Row::Action(action) => prefs.shortcuts.contains_key(action.id()),
                        Row::Release => prefs.release_key() != egui::Key::ControlRight,
                    };
                    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(style::SPACE_3 as i8, 0)).show(
                        ui,
                        |ui| {
                            ui.set_width(ui.available_width());
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), KEY_ROW),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    let text_width = ui.available_width()
                                        - KEY_BUTTON
                                        - KEY_DEFAULT
                                        - 2.0 * style::SPACE_2;
                                    let mut job = egui::text::LayoutJob::default();
                                    let font = egui::FontId::proportional(style::TEXT_CAPTION);
                                    job.append(
                                        label,
                                        0.0,
                                        egui::TextFormat::simple(font.clone(), theme.text.color32()),
                                    );
                                    job.append(
                                        &format!(" · {group}"),
                                        0.0,
                                        egui::TextFormat::simple(font, theme.text_weak.color32()),
                                    );
                                    job.wrap.max_width = text_width;
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(text_width, KEY_ROW),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.set_width(text_width);
                                            ui.add(egui::Label::new(job).wrap());
                                        },
                                    );
                                    let recording = self.recording == Some(*row);
                                    if key_button(ui, key, recording).clicked() {
                                        self.recording = Some(*row);
                                        self.shortcut_check = None;
                                    }
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(KEY_DEFAULT, KEY_ROW),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            let default = match row {
                                                Row::Action(action) => {
                                                    shortcuts::format(action.default_combo())
                                                }
                                                Row::Release => release_key_label(egui::Key::ControlRight),
                                            };
                                            if changed
                                                && ui
                                                    .add(
                                                        components::ghost(t!("settings-shortcut-default"))
                                                            .small(),
                                                    )
                                                    .on_hover_text(t!(
                                                        "settings-shortcut-back-to",
                                                        key = default
                                                    ))
                                                    .clicked()
                                            {
                                                match row {
                                                    Row::Action(action) => {
                                                        prefs.shortcuts.remove(action.id());
                                                    }
                                                    Row::Release => {
                                                        prefs.release_key =
                                                            egui::Key::ControlRight.name().to_string();
                                                    }
                                                }
                                                self.shortcut_check = None;
                                            }
                                        },
                                    );
                                },
                            );
                            if let Some((checked, combo, check)) = self.shortcut_check.clone()
                                && checked == *row
                            {
                                self.check_row(ui, prefs, *row, combo, &check);
                            }
                        },
                    );
                }
            },
        );
    }

    /// `.kb-msg`: what a recorded key ran into, with the swap of a
    /// conflict.
    fn check_row(
        &mut self,
        ui: &mut egui::Ui,
        prefs: &mut Preferences,
        row: Row,
        combo: KeyboardShortcut,
        check: &Check,
    ) {
        let theme = theme::current(ui.ctx());
        let combo_text = shortcuts::format(combo);
        let message = match (row, check) {
            (_, Check::Free) => return,
            (Row::Release, _) => t!(
                "settings-release-only",
                keys = RELEASE_KEYS.iter().map(|key| release_key_label(*key)).collect::<Vec<_>>().join(", ")
            ),
            (_, Check::Conflict(other)) => {
                t!("settings-shortcut-conflict", combo = combo_text.clone(), action = other.label())
            }
            (_, Check::ReleaseKey) => t!("settings-shortcut-release", combo = combo_text.clone()),
            (_, Check::Fixed) => t!("settings-shortcut-fixed", combo = combo_text.clone()),
            (_, Check::System) => t!("settings-shortcut-system", combo = combo_text.clone()),
            (_, Check::CtrlAlt) => t!("settings-shortcut-ctrl-alt", combo = combo_text.clone()),
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(style::SPACE_2, style::SPACE_1);
            let (icon, _) =
                ui.allocate_exact_size(egui::Vec2::splat(style::ICON_SIZE_SMALL), egui::Sense::hover());
            icons::paint(ui.painter(), icon, Icon::Alert, theme.warn.color32());
            ui.label(
                egui::RichText::new(message).size(style::TEXT_CAPTION).color(theme.text_strong.color32()),
            );
            if let (Row::Action(action), Check::Conflict(_)) = (row, check) {
                if ui.add(components::button(t!("settings-shortcut-swap")).small()).clicked() {
                    shortcuts::assign(&mut prefs.shortcuts, action, combo);
                    self.shortcut_check = None;
                }
                if ui.add(components::ghost(t!("app-cancel")).small()).clicked() {
                    self.shortcut_check = None;
                }
            }
        });
        ui.add_space(style::SPACE_2);
    }

    fn host_keys_ui(&mut self, ui: &mut egui::Ui, prefs: &Preferences) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let Some(path) = prefs.known_hosts_path() else {
                components::section_title(ui, &t!("settings-host-keys"));
                components::note(ui, &t!("settings-no-config-dir"));
                return;
            };
            let entries = self.host_keys.get_or_insert_with(|| {
                known_hosts::list(&path).map_err(|error| format!("{}: {error}", path.display()))
            });
            let entries = match entries {
                Ok(entries) => entries.clone(),
                Err(error) => {
                    components::section_title(ui, &t!("settings-host-keys"));
                    components::field_error(ui, error);
                    return;
                }
            };
            if entries.is_empty() {
                components::section_title(ui, &t!("settings-host-keys"));
                components::note(ui, &t!("settings-no-host-keys"));
                return;
            }
            // Closed at first: a known_hosts used for years holds hundreds of keys.
            let title = t!("settings-host-keys-count", count = entries.len());
            let section = egui::CollapsingHeader::new(egui::RichText::new(title).strong())
                .id_salt("settings-host-keys")
                .default_open(false)
                .show(ui, |ui| self.host_key_list(ui, &entries));
            if let Some(entry) = section.body_returned.flatten() {
                self.error = known_hosts::remove(&path, &entry).err().map(|error| error.to_string());
                self.host_keys = None;
            }
            if let Some(error) = &self.error {
                ui.add_space(style::SPACE_2);
                components::field_error(ui, error);
            }
        });
    }

    /// The filter and the rows of the saved host keys, in a list that
    /// scrolls past `HOST_KEYS_HEIGHT`. Returns the key whose Remove was
    /// clicked.
    fn host_key_list(
        &mut self,
        ui: &mut egui::Ui,
        entries: &[known_hosts::Entry],
    ) -> Option<known_hosts::Entry> {
        let theme = theme::current(ui.ctx());
        ui.spacing_mut().item_spacing.y = style::SPACE_2;
        let edit =
            egui::TextEdit::singleline(&mut self.host_key_filter).hint_text(t!("settings-host-keys-filter"));
        components::small_field(ui, edit, HOST_KEYS_FILTER_WIDTH);
        let shown: Vec<&known_hosts::Entry> =
            entries.iter().filter(|entry| host_key_matches(&entry.hosts, &self.host_key_filter)).collect();
        if shown.is_empty() {
            components::note(ui, &t!("settings-host-keys-none"));
            return None;
        }
        let mut remove = None;
        let line = egui::Stroke::new(style::STROKE_THIN, theme.border.color32());
        egui::Frame::new().stroke(line).corner_radius(egui::CornerRadius::same(style::RADIUS_M)).show(
            ui,
            |ui| {
                egui::ScrollArea::vertical()
                    .max_height(HOST_KEYS_HEIGHT)
                    .min_scrolled_height(HOST_KEYS_HEIGHT)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing = egui::vec2(style::SPACE_2, 0.0);
                        for (index, entry) in shown.iter().enumerate() {
                            if index > 0 {
                                ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top() + 0.5, line);
                                ui.add_space(style::STROKE_THIN);
                            }
                            egui::Frame::NONE.inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let remove_width = 80.0;
                                    ui.vertical(|ui| {
                                        ui.set_width(ui.available_width() - remove_width);
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(format!(
                                                    "{}  ·  {}",
                                                    entry.hosts, entry.algorithm
                                                ))
                                                .font(style::monospace(style::TEXT_CAPTION))
                                                .color(theme.text_strong.color32()),
                                            )
                                            .truncate(),
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(short_fingerprint(&entry.fingerprint))
                                                    .font(style::monospace(style::TEXT_CAPTION))
                                                    .color(theme.text_weak.color32()),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&entry.fingerprint);
                                    });
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let button = components::button(t!("settings-remove")).small();
                                        if ui.add(button).on_hover_text(t!("settings-remove-hint")).clicked()
                                        {
                                            remove = Some((*entry).clone());
                                        }
                                    });
                                });
                            });
                        }
                    });
            },
        );
        remove
    }
}

/// Height of the list of saved host keys: about eight rows.
const HOST_KEYS_HEIGHT: f32 = 320.0;
const HOST_KEYS_FILTER_WIDTH: f32 = 240.0;

/// Whether the host field of a known_hosts line, as `[192.0.2.10]:5900`
/// or a comma list, holds every word of `filter`, ignoring case.
fn host_key_matches(hosts: &str, filter: &str) -> bool {
    let hosts = hosts.to_lowercase();
    filter.split_whitespace().all(|word| hosts.contains(&word.to_lowercase()))
}

/// `SHA256:` and the first and last characters of the hash, enough to tell
/// keys apart in a row; the whole fingerprint goes in the row's tooltip.
fn short_fingerprint(fingerprint: &str) -> String {
    const ENDS: usize = 8;
    let (kind, hash) = match fingerprint.split_once(':') {
        Some((kind, hash)) => (format!("{kind}:"), hash),
        None => (String::new(), fingerprint),
    };
    let chars: Vec<char> = hash.chars().collect();
    if chars.len() <= 2 * ENDS + 1 {
        return fingerprint.to_string();
    }
    let head: String = chars[..ENDS].iter().collect();
    let tail: String = chars[chars.len() - ENDS..].iter().collect();
    format!("{kind}{head}…{tail}")
}

/// The key of a shortcut row: a `kbd` in a 120 px button, or the
/// recording prompt.
fn key_button(ui: &mut egui::Ui, key: &str, recording: bool) -> egui::Response {
    let theme = theme::current(ui.ctx());
    let size = egui::vec2(KEY_BUTTON, style::CONTROL_HEIGHT_SMALL);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, recording, key));
    let painter = ui.painter();
    let radius = egui::CornerRadius::same(style::RADIUS_M);
    let (fill, border) = if recording {
        (theme.selection, theme.accent)
    } else if response.hovered() {
        (theme.hover, theme.border)
    } else {
        (theme.raised, theme.border)
    };
    painter.rect(
        rect,
        radius,
        fill.color32(),
        egui::Stroke::new(style::STROKE_THIN, border.color32()),
        egui::StrokeKind::Inside,
    );
    if recording {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            t!("settings-shortcut-record"),
            egui::FontId::new(style::TEXT_CAPTION, style::medium()),
            theme.text_strong.color32(),
        );
    } else {
        let width = components::key_size(ui, key).x;
        let cap = egui::Rect::from_center_size(rect.center(), egui::vec2(width, components::KEY_HEIGHT));
        components::paint_key(ui, cap, key);
    }
    components::focus_ring(ui, &response, style::FOCUS_OFFSET);
    response
}

/// Every theme name in use, app and terminal alike, so a name always
/// means one theme in the file.
pub(crate) fn theme_names(prefs: &Preferences) -> Vec<String> {
    let app = prefs.app_themes().into_iter().map(|theme| theme.name);
    let terminal = prefs.terminal_themes().into_iter().map(|theme| theme.name);
    app.chain(terminal).collect()
}

/// The name field of an edited theme; returns the new name once it is
/// free.
fn name_row(ui: &mut egui::Ui, field: &mut (String, String), name: &str, taken: &[String]) -> Option<String> {
    if field.0 != name {
        *field = (name.to_string(), name.to_string());
    }
    components::form_label(ui, &t!("settings-theme-name"));
    let mut renamed = None;
    ui.horizontal(|ui| {
        let edit = components::field(
            ui,
            egui::TextEdit::singleline(&mut field.1).desired_width(style::FIELD_S),
            None,
        );
        let wanted = field.1.trim();
        let free = !wanted.is_empty() && !taken.iter().any(|used| used == wanted);
        if edit.changed() && free {
            field.0 = wanted.to_string();
            renamed = Some(wanted.to_string());
        } else if wanted != name {
            components::note(ui, &t!("settings-theme-name-taken"));
        }
    });
    ui.end_row();
    renamed
}

fn color_row(ui: &mut egui::Ui, label: &str, color: &mut Hex) {
    components::form_label(ui, label);
    ui.color_edit_button_srgb(&mut color.0);
    ui.end_row();
}

/// `.term-preview`: one line in the terminal theme's colors.
fn terminal_preview(ui: &mut egui::Ui, chosen: &TerminalTheme) {
    let current = theme::current(ui.ctx());
    let font = style::monospace(style::TEXT_CAPTION);
    let line_height = ui.fonts_mut(|fonts| fonts.row_height(&font));
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), line_height.max(PREVIEW_LINE) + 12.0 + 2.0 * style::STROKE_THIN),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        style::RADIUS_M,
        chosen.background.color32(),
        egui::Stroke::new(style::STROKE_THIN, current.border.color32()),
        egui::StrokeKind::Inside,
    );
    let mut position = egui::pos2(rect.left() + 10.0, rect.center().y - line_height / 2.0);
    // The words of `.term-preview`, each in the palette color it shows.
    let line = t!("settings-terminal-preview");
    let colors = [
        chosen.palette[2],
        chosen.foreground,
        chosen.palette[4],
        chosen.foreground,
        chosen.palette[3],
        chosen.foreground,
        chosen.palette[1],
        chosen.foreground,
        chosen.palette[6],
    ];
    // A word that does not fit whole inside the box is left out, not cut.
    for (text, color) in line.split('|').zip(colors) {
        let galley = painter.layout_no_wrap(text.to_string(), font.clone(), color.color32());
        let width = galley.size().x;
        if position.x + width > rect.right() - 10.0 {
            break;
        }
        painter.galley(position, galley, color.color32());
        position.x += width;
    }
}

/// A number typed in a field of `width`, kept as text while it is not a
/// number and written to `value` within `range`; returns whether `value`
/// changed.
fn number_field(
    ui: &mut egui::Ui,
    text: &mut Option<String>,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    width: f32,
) -> bool {
    let typed = text.get_or_insert_with(|| format!("{}", value.round()));
    let edit = egui::TextEdit::singleline(typed).font(egui::TextStyle::Monospace).desired_width(width);
    let response = components::field(ui, edit, None);
    let mut changed = false;
    if response.lost_focus() {
        if let Ok(number) = typed.trim().parse::<f32>() {
            let number = number.round().clamp(*range.start(), *range.end());
            changed = number != *value;
            *value = number;
        }
        *text = None;
    }
    changed
}

/// Writes the theme to `path`, chosen in the system window.
pub(crate) fn export_theme(edited: &AppTheme, path: &std::path::Path) -> (bool, String) {
    match crate::catalog::write_atomically(path, &edited.to_toml()) {
        Ok(()) => (true, t!("settings-theme-exported", path = path.display().to_string())),
        Err(error) => (false, error),
    }
}

/// The theme in the file at `path`, refused when it does not read or falls
/// below the minimum contrast.
pub(crate) fn read_theme_file(path: &str) -> Result<AppTheme, String> {
    let path = path.trim();
    let path = match path.strip_prefix("~/") {
        Some(rest) => std::env::home_dir().map(|home| home.join(rest)).unwrap_or_else(|| PathBuf::from(path)),
        None => PathBuf::from(path),
    };
    let text = std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    AppTheme::from_toml(&text).map_err(|error| match error {
        theme::ImportError::Invalid(error) => format!("{}: {error}", path.display()),
        theme::ImportError::Contrast(failures) => t!(
            "settings-theme-import-contrast",
            count = failures.len(),
            pairs = failures.iter().map(|failure| failure.pair).collect::<Vec<_>>().join(", ")
        ),
    })
}

/// The first key press while recording, taken from the frame's events so
/// nothing else answers it: `Some(None)` for Esc, which cancels. Tab still
/// moves the focus out.
fn recorded(ui: &egui::Ui) -> Option<Option<KeyboardShortcut>> {
    ui.input_mut(|input| {
        let position = input.events.iter().position(|event| {
            matches!(event, egui::Event::Key { key, pressed: true, repeat: false, .. }
                if *key != egui::Key::Tab && !is_modifier(*key))
        })?;
        let egui::Event::Key { key, modifiers, .. } = input.events.remove(position) else { unreachable!() };
        Some((key != egui::Key::Escape).then(|| KeyboardShortcut::new(modifiers, key)))
    })
}

/// egui also reports Ctrl, Shift and Alt pressed alone; the recording
/// waits for the key they go with.
fn is_modifier(key: egui::Key) -> bool {
    ["Control", "Shift", "Alt", "Meta", "Super"].iter().any(|prefix| key.name().starts_with(prefix))
}

/// `.note-box`: 12 px text on the panel color.
fn note_box(ui: &mut egui::Ui, text: &str) {
    let theme = theme::current(ui.ctx());
    egui::Frame::new()
        .fill(theme.panel.color32())
        .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
        .corner_radius(egui::CornerRadius::same(style::RADIUS_M))
        .inner_margin(egui::Margin::symmetric(style::SPACE_3 as i8, style::SPACE_2 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let text = egui::RichText::new(text).size(style::TEXT_CAPTION).color(theme.text.color32());
            ui.add(egui::Label::new(text).wrap());
        });
}

/// A 0..=9 level that may be left unset.
fn level_ui(ui: &mut egui::Ui, id: &str, level: &mut Option<u8>, unset: &str, initial: u8, hint: &str) {
    ui.horizontal(|ui| {
        ui.push_id(id, |ui| {
            let mut set = level.is_some();
            if components::checkbox(ui, &mut set, "").changed() {
                *level = set.then_some(initial);
            }
            match level {
                Some(value) => {
                    ui.add(egui::Slider::new(value, 0..=9));
                    components::note(ui, hint);
                }
                None => components::note(ui, unset),
            }
        });
    });
}

fn path_or_none(text: &str) -> Option<PathBuf> {
    let text = text.trim();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

/// Where the app keeps `catalog.toml`, as the app finds it.
fn catalog_path() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|dirs| dirs.config_dir().join("trinect").join("catalog.toml"))
}

/// `path` with the home folder written as `~`, as the mockup shows paths.
fn home_relative(path: &std::path::Path) -> String {
    match std::env::home_dir().and_then(|home| path.strip_prefix(home).ok().map(PathBuf::from)) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// The notices file of the package `exe` came in: next to it in the .zip,
/// the installer and the .tar.gz; in `share/doc/trinect` beside `bin` in
/// the .deb and the AppImage.
fn third_party_licenses(exe: &std::path::Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    [dir.join(THIRD_PARTY_LICENSES), dir.join("../share/doc/trinect").join(THIRD_PARTY_LICENSES)]
        .into_iter()
        .find(|path| path.is_file())
}

/// Opens `folder` in the file manager of the system; a file opens in the
/// program the system picks for it.
pub fn open_folder(folder: &std::path::Path) -> Result<(), String> {
    let program = if cfg!(windows) { "explorer" } else { "xdg-open" };
    std::process::Command::new(program)
        .arg(folder)
        .spawn()
        .map(drop)
        .map_err(|error| format!("{program}: {error}"))
}

/// The sections of the settings window, in the order of its left column.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Pane {
    #[default]
    Appearance,
    Session,
    Terminal,
    Keyboard,
    Commands,
    Connection,
    Catalog,
    Ai,
    Updates,
    About,
}

impl Pane {
    pub const ALL: [Pane; 10] = [
        Pane::Appearance,
        Pane::Session,
        Pane::Terminal,
        Pane::Keyboard,
        Pane::Commands,
        Pane::Connection,
        Pane::Catalog,
        Pane::Ai,
        Pane::Updates,
        Pane::About,
    ];

    fn label(self) -> String {
        match self {
            Pane::Appearance => t!("settings-appearance"),
            Pane::Session => t!("settings-pane-session"),
            Pane::Terminal => t!("settings-terminal"),
            Pane::Keyboard => t!("settings-pane-keyboard"),
            Pane::Commands => t!("settings-pane-commands"),
            Pane::Connection => t!("settings-pane-connection"),
            Pane::Catalog => t!("settings-pane-catalog"),
            Pane::Ai => t!("settings-pane-ai"),
            Pane::Updates => t!("settings-pane-updates"),
            Pane::About => t!("settings-pane-about"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SettingsView, THIRD_PARTY_LICENSES, command_rows, drop_blank_commands, export_commands,
        host_key_matches, import_commands, short_fingerprint, third_party_licenses,
    };
    use crate::catalog::{Catalog, SavedCommand};
    use crate::prefs::Preferences;
    use eframe::egui;

    fn saved(name: &str, command: &str, scope: &str) -> SavedCommand {
        SavedCommand { name: name.into(), command: command.into(), scope: scope.into(), ..Default::default() }
    }

    #[test]
    fn command_filter_finds_name_or_text_grouped_by_scope() {
        let commands = [
            saved("Logs", "journalctl -f", "Filiais"),
            saved("Disco", "df -h", ""),
            saved("Reiniciar PDV", "systemctl restart pdv", "Filiais"),
            saved("Memória", "free -m", ""),
        ];
        assert_eq!(command_rows(&commands, ""), [1, 3, 0, 2]);
        assert_eq!(command_rows(&commands, " SYSTEMCTL "), [2]);
        assert_eq!(command_rows(&commands, "disco"), [1]);
        assert!(command_rows(&commands, "nada").is_empty());
    }

    #[test]
    fn a_short_or_mistyped_master_password_is_refused() {
        assert!(super::vault_password_error("curta", "curta").is_some());
        assert!(super::vault_password_error("senha mestra", "senha mestre").is_some());
        assert_eq!(super::vault_password_error("senha mestra", "senha mestra"), None);
    }

    #[test]
    fn the_command_library_goes_out_and_back_as_toml() {
        let dir = std::env::temp_dir().join(format!("trinect-commands-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("biblioteca.toml");
        let ours = [saved("Disco", "df -h", ""), saved("Log de hoje", "tail pdv-{data}.log", "Filiais")];
        assert_eq!(export_commands(&ours, &path), Ok(2));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[[command]]") && !text.contains("[[connection]]"), "{text}");
        let mut theirs = vec![saved("Disco", "df -hT", "")];
        assert_eq!(import_commands(&mut theirs, &path), Ok(1));
        assert_eq!(theirs, [saved("Disco", "df -hT", ""), ours[1].clone()]);
        assert_eq!(import_commands(&mut theirs, &path), Ok(0));
        assert!(import_commands(&mut theirs, &dir.join("nada.toml")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn empty_commands_leave_the_list_except_the_one_being_edited() {
        let mut commands =
            vec![saved("", "", ""), saved("Disco", "df -h", ""), saved("Novo", " ", ""), saved("", "", "")];
        assert_eq!(drop_blank_commands(&mut commands, Some(2)), Some(1));
        assert_eq!(commands, [saved("Disco", "df -h", ""), saved("Novo", " ", "")]);
        assert_eq!(drop_blank_commands(&mut commands, None), None);
        assert_eq!(commands, [saved("Disco", "df -h", "")]);
    }

    /// Each command was a card in a column with no scroll of its own, so
    /// the pane grew with the list.
    #[test]
    fn commands_pane_keeps_its_height_with_many_commands() {
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let height = |count: usize| {
            let commands = (0..count).map(|index| saved(&format!("Comando {index}"), "uptime", "")).collect();
            let mut catalog = Catalog { commands, ..Catalog::default() };
            let mut view = SettingsView::new(&Preferences::default());
            let ctx = egui::Context::default();
            let mut height = 0.0;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                height = ui
                    .scope(|ui| view.commands_ui(ui, runtime.handle(), &mut catalog))
                    .response
                    .rect
                    .height();
            });
            output.textures_delta.clear();
            height
        };
        assert_eq!(height(100), height(20));
        assert!(height(5) < height(20));
    }

    /// Commands of a team come from its file: the pane neither lists nor
    /// drops them, and they keep their place among the personal ones.
    #[test]
    fn commands_of_a_team_stay_out_of_the_pane() {
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let commands =
            vec![saved("", "", "@n2/Rede"), saved("Disco", "df -h", ""), saved("Logs", "tail", "@n2")];
        let mut catalog = Catalog { commands: commands.clone(), ..Catalog::default() };
        let mut view = SettingsView::new(&Preferences::default());
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            view.commands_ui(ui, runtime.handle(), &mut catalog);
        });
        output.textures_delta.clear();
        assert_eq!(catalog.commands, commands);
    }

    #[test]
    fn host_key_filter_finds_ssh_and_vnc_lines() {
        assert!(host_key_matches("192.0.2.10", ""));
        assert!(host_key_matches("192.0.2.10", "192.0.2.10"));
        assert!(host_key_matches("[192.0.2.10]:5900", "192.0.2.10 5900"));
        assert!(host_key_matches("web-01,192.0.2.11", "WEB"));
        assert!(!host_key_matches("[192.0.2.10]:5900", "192.0.2.11"));
    }

    #[test]
    fn fingerprint_keeps_its_kind_and_both_ends() {
        let whole = "SHA256:abcdefgh0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ0";
        assert_eq!(short_fingerprint(whole), "SHA256:abcdefgh…TUVWXYZ0");
        assert_eq!(short_fingerprint("SHA256:short"), "SHA256:short");
        assert_eq!(short_fingerprint("MD5"), "MD5");
    }

    #[test]
    fn third_party_licenses_are_found_in_each_package_layout() {
        let root = std::env::temp_dir().join(format!("trinect-notices-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // .zip, installer and .tar.gz: the file sits next to the executable.
        let flat = root.join("flat");
        std::fs::create_dir_all(&flat).unwrap();
        let exe = flat.join("trinect.exe");
        assert_eq!(third_party_licenses(&exe), None);
        std::fs::write(flat.join(THIRD_PARTY_LICENSES), "").unwrap();
        assert_eq!(third_party_licenses(&exe), Some(flat.join(THIRD_PARTY_LICENSES)));
        // .deb and AppImage: usr/bin/trinect and usr/share/doc/trinect.
        let usr = root.join("usr");
        std::fs::create_dir_all(usr.join("bin")).unwrap();
        std::fs::create_dir_all(usr.join("share/doc/trinect")).unwrap();
        let exe = usr.join("bin").join("trinect");
        assert_eq!(third_party_licenses(&exe), None);
        std::fs::write(usr.join("share/doc/trinect").join(THIRD_PARTY_LICENSES), "").unwrap();
        let found = third_party_licenses(&exe).unwrap();
        assert_eq!(
            found.canonicalize().unwrap(),
            usr.join("share/doc/trinect").join(THIRD_PARTY_LICENSES).canonicalize().unwrap()
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Only in Portuguese: the tests share the process-wide language.
    #[test]
    fn every_pane_fits_the_window_width() {
        use crate::style;
        let width = style::DIALOG_WIDE.x - style::SETTINGS_NAV_WIDTH - 2.0 * style::SPACE_6;
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        for pane in super::Pane::ALL {
            let mut prefs = Preferences::default();
            let mut catalog = Catalog::default();
            let mut view = SettingsView { pane, ..SettingsView::new(&prefs) };
            let ctx = egui::Context::default();
            style::apply(&ctx);
            crate::fonts::install(&ctx, None).unwrap();
            let mut right = 0.0;
            for _ in 0..3 {
                let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                    let max_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 4000.0));
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(max_rect)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    child.spacing_mut().item_spacing = egui::vec2(style::SPACE_2, style::SPACE_4);
                    view.pane_ui(&mut child, runtime.handle(), &mut prefs, Some(&[]), &mut catalog);
                    right = child.min_rect().right();
                });
                output.textures_delta.clear();
            }
            assert!(right <= width, "{pane:?} ends at {right}, past {width}");
        }
    }
}
