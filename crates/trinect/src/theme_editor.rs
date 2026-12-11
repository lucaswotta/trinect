//! The custom theme editor: a window of its own over the settings, with
//! every color token, a preview drawn from the edited colors and the
//! contrast pairs checked as the colors change. Nothing reaches the app
//! until Save.

use std::path::PathBuf;

use eframe::egui::{self, Color32};
use tokio::runtime::Handle;

use crate::components::{self, PathPick};
use crate::i18n::t;
use crate::icons::Icon;
use crate::prefs::Preferences;
use crate::style;
use crate::theme::{self, AppTheme, Hex};

/// A color of `AppTheme`, named as its field.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Token {
    Background,
    Panel,
    Surface,
    Raised,
    Hover,
    Selection,
    Scrim,
    Border,
    BorderStrong,
    Text,
    TextStrong,
    TextWeak,
    OnAccent,
    Accent,
    AccentFill,
    Ok,
    Warn,
    Danger,
    Info,
    WarnBg,
    DangerBg,
}

/// The tokens in the order of the list, under their group heading, as the
/// mockup's editor groups them.
const GROUPS: [(&str, &[Token]); 5] = [
    (
        "theme-editor-group-surfaces",
        &[
            Token::Background,
            Token::Panel,
            Token::Surface,
            Token::Raised,
            Token::Hover,
            Token::Selection,
            Token::Scrim,
        ],
    ),
    ("theme-editor-group-text", &[Token::Text, Token::TextStrong, Token::TextWeak]),
    ("theme-editor-group-accent", &[Token::Accent, Token::AccentFill, Token::OnAccent]),
    (
        "theme-editor-group-states",
        &[Token::Ok, Token::Warn, Token::Danger, Token::Info, Token::WarnBg, Token::DangerBg],
    ),
    ("theme-editor-group-lines", &[Token::Border, Token::BorderStrong]),
];

/// Outline of the picker's knobs, on any color.
const STROKE_KNOB: f32 = 1.0;
/// The color sample of a token row.
const SWATCH: f32 = 17.0;
/// Height of a token row of the list.
const TOKEN_ROW: f32 = 21.0;
/// The saturation and value square and the hue bar of the color picker.
const PICKER: egui::Vec2 = egui::vec2(386.0, 140.0);
const HUE_BAR: f32 = 12.0;

impl Token {
    #[cfg(test)]
    fn all() -> impl Iterator<Item = Token> {
        GROUPS.iter().flat_map(|(_, tokens)| tokens.iter().copied())
    }

    /// The field name, as the contrast pairs and the TOML file write it.
    pub fn name(self) -> &'static str {
        match self {
            Token::Background => "background",
            Token::Panel => "panel",
            Token::Surface => "surface",
            Token::Raised => "raised",
            Token::Hover => "hover",
            Token::Selection => "selection",
            Token::Scrim => "scrim",
            Token::Border => "border",
            Token::BorderStrong => "border_strong",
            Token::Text => "text",
            Token::TextStrong => "text_strong",
            Token::TextWeak => "text_weak",
            Token::OnAccent => "on_accent",
            Token::Accent => "accent",
            Token::AccentFill => "accent_fill",
            Token::Ok => "ok",
            Token::Warn => "warn",
            Token::Danger => "danger",
            Token::Info => "info",
            Token::WarnBg => "warn_bg",
            Token::DangerBg => "danger_bg",
        }
    }

    /// The name shown in the list, as the mockup's CSS tokens: `bg`,
    /// `text-strong`.
    fn label(self) -> String {
        match self {
            Token::Background => "bg".into(),
            token => token.name().replace('_', "-"),
        }
    }

    pub fn get(self, theme: &AppTheme) -> Hex {
        *Self::field(self, &mut theme.clone())
    }

    pub fn set(self, theme: &mut AppTheme, color: Hex) {
        *Self::field(self, theme) = color;
    }

    fn field(self, theme: &mut AppTheme) -> &mut Hex {
        match self {
            Token::Background => &mut theme.background,
            Token::Panel => &mut theme.panel,
            Token::Surface => &mut theme.surface,
            Token::Raised => &mut theme.raised,
            Token::Hover => &mut theme.hover,
            Token::Selection => &mut theme.selection,
            Token::Scrim => &mut theme.scrim,
            Token::Border => &mut theme.border,
            Token::BorderStrong => &mut theme.border_strong,
            Token::Text => &mut theme.text,
            Token::TextStrong => &mut theme.text_strong,
            Token::TextWeak => &mut theme.text_weak,
            Token::OnAccent => &mut theme.on_accent,
            Token::Accent => &mut theme.accent,
            Token::AccentFill => &mut theme.accent_fill,
            Token::Ok => &mut theme.ok,
            Token::Warn => &mut theme.warn,
            Token::Danger => &mut theme.danger,
            Token::Info => &mut theme.info,
            Token::WarnBg => &mut theme.warn_bg,
            Token::DangerBg => &mut theme.danger_bg,
        }
    }

    /// The failing pairs this token is the foreground of.
    pub fn failures(self, failures: &[theme::Failure]) -> Vec<&theme::Failure> {
        failures.iter().filter(|failure| failure.pair.split('/').next() == Some(self.name())).collect()
    }
}

/// Makes the edited colors "Personalizado" and picks it.
pub fn save(prefs: &mut Preferences, draft: AppTheme) {
    prefs.custom_theme = AppTheme { name: theme::CUSTOM.into(), ..draft };
    prefs.theme = theme::CUSTOM.into();
}

/// A button of the footer row.
enum Footer {
    Import,
    /// The file chosen in the system window.
    Export(PathBuf),
    Cancel,
    Save,
}

/// What the editor asks of the settings when it closes.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Open,
    Close,
    /// Saved: the message for the settings window.
    Saved(String),
}

pub struct ThemeEditor {
    draft: AppTheme,
    selected: Token,
    /// Save was pressed with pairs below the minimum.
    confirm: bool,
    message: Option<(bool, String)>,
    /// Path typed to import a theme file, while the row is open, and why
    /// the last try failed.
    import: Option<String>,
    import_error: Option<String>,
    hex_text: (Token, Hex, String),
    /// Text of the R, G and B fields, while typed.
    channels: [Option<String>; 3],
    /// The hue of the picker, kept while the color has none (grey).
    hue: f32,
}

impl ThemeEditor {
    /// Edits the colors of "Personalizado".
    pub fn open(prefs: &Preferences) -> Self {
        let draft = prefs.custom_theme.clone();
        Self {
            hex_text: (Token::Background, draft.background, draft.background.to_string()),
            draft,
            selected: Token::Background,
            confirm: false,
            message: None,
            import: None,
            import_error: None,
            channels: Default::default(),
            hue: 0.0,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, runtime: &Handle, prefs: &mut Preferences) -> Outcome {
        let mut outcome = Outcome::Open;
        let failures = self.draft.contrast_failures();
        let response =
            components::dialog_fixed(ctx, egui::Id::unique("theme-editor"), style::DIALOG_WIDE, |ui| {
                if components::dialog_header(ui, Icon::Edit, &t!("theme-editor-title"), None, true) {
                    outcome = Outcome::Close;
                }
                let body_height = ui.available_height() - style::DIALOG_FOOTER;
                let body =
                    egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), body_height));
                let list =
                    egui::Rect::from_min_size(body.min, egui::vec2(style::THEME_EDITOR_LIST, body_height));
                let current = theme::current(ui.ctx());
                ui.painter().vline(
                    list.right() - style::STROKE_THIN / 2.0,
                    list.y_range(),
                    egui::Stroke::new(style::STROKE_THIN, current.border.color32()),
                );
                let mut left = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(list.shrink2(egui::vec2(style::SPACE_3, style::SPACE_3)))
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                self.list_ui(&mut left, runtime, &failures);
                let side = egui::Rect::from_min_max(egui::pos2(list.right(), body.top()), body.max);
                let mut right = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(side.shrink2(egui::vec2(style::SPACE_4, style::SPACE_3)))
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                right.spacing_mut().item_spacing = egui::vec2(style::SPACE_2, style::SPACE_2);
                self.side_ui(&mut right, prefs, &failures);
                self.message_ui(&mut right, &failures);
                ui.allocate_rect(body, egui::Sense::hover());
                let mut left = None;
                let mut right = None;
                let importing = self.import.is_some();
                components::dialog_footer(
                    ui,
                    |ui| {
                        let import = components::button(t!("settings-theme-import-toml")).icon(Icon::Import);
                        if ui.add(import.on(importing)).clicked() {
                            left = Some(Footer::Import);
                        }
                        let export = components::button(t!("settings-theme-export")).icon(Icon::Export);
                        let home = std::env::home_dir().unwrap_or_default();
                        let suggested = home.join(self.draft.file_name()).display().to_string();
                        let pick = PathPick::Save(&["toml"]);
                        if let Some(path) =
                            components::browse(ui, export, runtime, "theme-export", pick, &suggested)
                        {
                            left = Some(Footer::Export(path));
                        }
                    },
                    |ui| {
                        if ui.add(components::button(t!("app-cancel"))).clicked() {
                            right = Some(Footer::Cancel);
                        }
                        if ui.add(components::primary(t!("theme-editor-save"))).clicked() {
                            right = Some(Footer::Save);
                        }
                    },
                );
                match left.or(right) {
                    None => {}
                    Some(Footer::Cancel) => outcome = Outcome::Close,
                    Some(Footer::Import) => {
                        self.import = if importing { None } else { Some(String::new()) };
                        self.import_error = None;
                    }
                    Some(Footer::Export(path)) => {
                        self.message = Some(crate::settings_view::export_theme(&self.draft, &path))
                    }
                    Some(Footer::Save) if failures.is_empty() || self.confirm => {
                        save(prefs, self.draft.clone());
                        outcome =
                            Outcome::Saved(t!("theme-editor-saved", name = theme::label(theme::CUSTOM)));
                    }
                    Some(Footer::Save) => self.confirm = true,
                }
            });
        if response.should_close() && outcome == Outcome::Open {
            outcome = Outcome::Close;
        }
        outcome
    }

    fn list_ui(&mut self, ui: &mut egui::Ui, runtime: &Handle, failures: &[theme::Failure]) {
        let current = theme::current(ui.ctx());
        ui.spacing_mut().item_spacing.y = style::SPACE_2;
        egui::Grid::new("theme-editor-head")
            .num_columns(2)
            .min_col_width(60.0)
            .spacing(egui::vec2(style::SPACE_2, style::SPACE_2))
            .show(ui, |ui| {
                ui.label(t!("theme-editor-base"));
                let options = [(None, t!("theme-editor-base-dark")), (None, t!("theme-editor-base-light"))];
                if let Some(index) = components::segmented_small(
                    ui,
                    &options,
                    usize::from(!self.draft.dark),
                    &t!("theme-editor-base"),
                ) {
                    self.draft.dark = index == 0;
                }
                ui.end_row();
            });
        self.import_ui(ui, runtime);
        egui::ScrollArea::vertical().id_salt("theme-editor-tokens").max_height(ui.available_height()).show(
            ui,
            |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (group, tokens) in GROUPS {
                    ui.add_space(style::SPACE_2);
                    let heading = crate::i18n::text(group, None).to_uppercase();
                    ui.label(egui::RichText::new(heading).size(11.0).color(current.text_weak.color32()));
                    ui.add_space(style::SPACE_1);
                    for &token in tokens {
                        let color = token.get(&self.draft);
                        let bad = token.failures(failures);
                        let (row, response) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), TOKEN_ROW),
                            egui::Sense::click(),
                        );
                        let on = self.selected == token;
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(egui::Role::Button, true, on, token.label())
                        });
                        let painter = ui.painter();
                        if on || response.hovered() {
                            let fill = if on { current.selection } else { current.hover };
                            painter.rect_filled(row, style::RADIUS_M, fill.color32());
                        }
                        let swatch = egui::Rect::from_min_size(
                            egui::pos2(row.left() + style::SPACE_2, row.center().y - SWATCH / 2.0),
                            egui::vec2(SWATCH, SWATCH),
                        );
                        painter.rect(
                            swatch,
                            style::RADIUS_S,
                            color.color32(),
                            egui::Stroke::new(style::STROKE_THIN, current.border_strong.color32()),
                            egui::StrokeKind::Inside,
                        );
                        let mono = style::monospace(style::TEXT_CAPTION);
                        painter.text(
                            egui::pos2(swatch.right() + style::SPACE_2, row.center().y),
                            egui::Align2::LEFT_CENTER,
                            token.label(),
                            mono.clone(),
                            current.text.color32(),
                        );
                        let hex_color = if bad.is_empty() { current.text_weak } else { current.danger };
                        painter.text(
                            egui::pos2(row.right() - style::SPACE_2, row.center().y),
                            egui::Align2::RIGHT_CENTER,
                            color.to_string(),
                            mono,
                            hex_color.color32(),
                        );
                        components::focus_ring(ui, &response, -style::STROKE_FOCUS);
                        let response = if bad.is_empty() {
                            response
                        } else {
                            response.on_hover_text(
                                bad.iter()
                                    .map(|failure| failure_text(failure))
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                            )
                        };
                        if response.clicked() {
                            self.selected = token;
                            self.channels = Default::default();
                        }
                    }
                }
            },
        );
    }

    fn side_ui(&mut self, ui: &mut egui::Ui, prefs: &Preferences, failures: &[theme::Failure]) {
        let current = theme::current(ui.ctx());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = style::SPACE_1;
            ui.label(egui::RichText::new(t!("theme-editor-editing")).size(style::TEXT_CAPTION).weak());
            ui.label(
                egui::RichText::new(self.selected.label())
                    .font(style::monospace(style::TEXT_CAPTION))
                    .strong()
                    .color(current.text_strong.color32()),
            );
        });
        let shown = self.selected.get(&self.draft);
        if let Some(color) = self.picker(ui, shown) {
            self.selected.set(&mut self.draft, color);
            self.channels = Default::default();
        }
        let shown = self.selected.get(&self.draft);
        if self.hex_text.0 != self.selected || self.hex_text.1 != shown {
            self.hex_text = (self.selected, shown, shown.to_string());
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let caption = |ui: &mut egui::Ui, text: &str| {
                ui.label(egui::RichText::new(text).size(style::TEXT_CAPTION).color(current.text.color32()));
            };
            caption(ui, &t!("theme-editor-hex"));
            let edit = components::small_field(
                ui,
                egui::TextEdit::singleline(&mut self.hex_text.2).font(style::monospace(style::TEXT_CAPTION)),
                84.0,
            );
            if edit.changed()
                && let Some(hex) = Hex::parse(self.hex_text.2.trim())
            {
                self.selected.set(&mut self.draft, hex);
                self.hex_text.1 = hex;
            }
            for (index, name) in ["R", "G", "B"].into_iter().enumerate() {
                caption(ui, name);
                let value = self.selected.get(&self.draft).0[index];
                let text = self.channels[index].get_or_insert_with(|| value.to_string());
                let field = components::small_field(
                    ui,
                    egui::TextEdit::singleline(text).font(style::monospace(style::TEXT_CAPTION)),
                    58.0,
                );
                if field.changed()
                    && let Ok(number) = text.trim().parse::<u8>()
                {
                    let mut color = self.selected.get(&self.draft);
                    color.0[index] = number;
                    self.selected.set(&mut self.draft, color);
                }
                if field.lost_focus() {
                    self.channels[index] = None;
                }
            }
            let (swatch, _) =
                ui.allocate_exact_size(egui::Vec2::splat(style::CONTROL_HEIGHT_SMALL), egui::Sense::hover());
            ui.painter().rect(
                swatch,
                style::RADIUS_M,
                self.selected.get(&self.draft).color32(),
                egui::Stroke::new(style::STROKE_THIN, current.border_strong.color32()),
                egui::StrokeKind::Inside,
            );
        });
        preview(ui, &self.draft, &prefs.terminal_theme_for(&self.draft));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (dot, _) = ui.allocate_exact_size(egui::vec2(8.0, 16.0), egui::Sense::hover());
            let color = if failures.is_empty() { current.ok } else { current.danger };
            ui.painter().circle_filled(dot.center(), 4.0, color.color32());
            let text = if failures.is_empty() {
                t!("theme-editor-contrast-ok", count = theme::pair_count())
            } else {
                t!("theme-editor-contrast-fails", count = failures.len())
            };
            ui.label(egui::RichText::new(text).size(style::TEXT_CAPTION).color(current.text.color32()));
        });
        for failure in failures.iter().take(3) {
            ui.label(
                egui::RichText::new(failure_text(failure))
                    .size(style::TEXT_CAPTION)
                    .color(current.danger.color32()),
            );
        }
    }

    /// The saturation and value square over the hue bar; returns the color
    /// picked this frame.
    fn picker(&mut self, ui: &mut egui::Ui, shown: Hex) -> Option<Hex> {
        let current = theme::current(ui.ctx());
        let hsva = egui::ecolor::Hsva::from_srgb(shown.0);
        if hsva.s > 0.0 && hsva.v > 0.0 {
            self.hue = hsva.h;
        }
        let width = ui.available_width().min(PICKER.x);
        let (square, area) =
            ui.allocate_exact_size(egui::vec2(width, PICKER.y), egui::Sense::click_and_drag());
        let (bar, slider) = ui.allocate_exact_size(egui::vec2(width, HUE_BAR), egui::Sense::click_and_drag());
        let painter = ui.painter();
        let steps = 24;
        let mut mesh = egui::Mesh::default();
        for row in 0..=steps {
            for column in 0..=steps {
                let (s, v) = (column as f32 / steps as f32, 1.0 - row as f32 / steps as f32);
                let color: Color32 = egui::ecolor::Hsva::new(self.hue, s, v, 1.0).into();
                mesh.colored_vertex(
                    egui::pos2(
                        square.left() + s * square.width(),
                        square.top() + (1.0 - v) * square.height(),
                    ),
                    color,
                );
            }
        }
        let side = steps + 1;
        for row in 0..steps {
            for column in 0..steps {
                let corner = row * side + column;
                mesh.add_triangle(corner, corner + 1, corner + side);
                mesh.add_triangle(corner + 1, corner + side, corner + side + 1);
            }
        }
        let mut hue_mesh = egui::Mesh::default();
        for step in 0..=36 {
            let h = step as f32 / 36.0;
            let color: Color32 = egui::ecolor::Hsva::new(h, 1.0, 1.0, 1.0).into();
            let x = bar.left() + h * bar.width();
            hue_mesh.colored_vertex(egui::pos2(x, bar.top()), color);
            hue_mesh.colored_vertex(egui::pos2(x, bar.bottom()), color);
            if step > 0 {
                let index = step * 2;
                hue_mesh.add_triangle(index - 2, index - 1, index);
                hue_mesh.add_triangle(index - 1, index, index + 1);
            }
        }
        painter.add(mesh);
        painter.add(hue_mesh);
        let border = egui::Stroke::new(style::STROKE_THIN, current.border_strong.color32());
        painter.rect_stroke(square, style::RADIUS_M, border, egui::StrokeKind::Inside);
        painter.rect_stroke(bar, style::RADIUS_S, border, egui::StrokeKind::Inside);
        let knob = egui::pos2(
            square.left() + hsva.s * square.width(),
            square.top() + (1.0 - hsva.v) * square.height(),
        );
        painter.circle_stroke(knob, 6.0, egui::Stroke::new(2.0, Color32::WHITE));
        painter.circle_stroke(knob, 7.0, egui::Stroke::new(STROKE_KNOB, Color32::BLACK));
        let x = bar.left() + self.hue * bar.width();
        let handle =
            egui::Rect::from_center_size(egui::pos2(x, bar.center().y), egui::vec2(6.0, HUE_BAR + 4.0));
        painter.rect(
            handle,
            style::RADIUS_S,
            Color32::WHITE,
            egui::Stroke::new(STROKE_KNOB, Color32::BLACK),
            egui::StrokeKind::Outside,
        );
        let mut picked = None;
        if let Some(pointer) = area.interact_pointer_pos()
            && (area.dragged() || area.clicked())
        {
            let s = ((pointer.x - square.left()) / square.width()).clamp(0.0, 1.0);
            let v = 1.0 - ((pointer.y - square.top()) / square.height()).clamp(0.0, 1.0);
            picked = Some(egui::ecolor::Hsva::new(self.hue, s, v, 1.0));
        }
        if let Some(pointer) = slider.interact_pointer_pos()
            && (slider.dragged() || slider.clicked())
        {
            self.hue = ((pointer.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
            picked = Some(egui::ecolor::Hsva::new(self.hue, hsva.s, hsva.v, 1.0));
        }
        picked.map(|hsva| Hex(hsva.to_srgb()))
    }

    /// The path row of "Importar tema TOML": the file's colors replace the
    /// draft, still to be saved.
    fn import_ui(&mut self, ui: &mut egui::Ui, runtime: &Handle) {
        let Some(path) = &mut self.import else { return };
        let mut imported = None;
        ui.horizontal(|ui| {
            let room = egui::vec2(ui.available_width() - 90.0, style::CONTROL_HEIGHT);
            let hint = t!("settings-theme-import-hint");
            let field = ui
                .allocate_ui(room, |ui| {
                    let pick = PathPick::File(&["toml"]);
                    components::path_field(ui, runtime, "theme-import", path, pick, Some(&hint), false)
                })
                .inner;
            if path.is_empty() && ui.memory(|memory| memory.focused().is_none()) {
                field.request_focus();
            }
            let enter = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            if ui.add(components::primary(t!("settings-theme-import-button"))).clicked() || enter {
                imported = Some(crate::settings_view::read_theme_file(path));
            }
        });
        match imported {
            Some(Ok(theme)) => {
                self.message = Some((true, t!("settings-theme-imported", name = theme.name.clone())));
                self.draft = AppTheme { name: theme::CUSTOM.into(), ..theme };
                self.hex_text = (
                    self.selected,
                    self.selected.get(&self.draft),
                    self.selected.get(&self.draft).to_string(),
                );
                self.channels = Default::default();
                self.import = None;
                self.import_error = None;
            }
            Some(Err(error)) => self.import_error = Some(error),
            None => {}
        }
        if let Some(error) = &self.import_error {
            let color = theme::current(ui.ctx()).danger.color32();
            ui.add(
                egui::Label::new(egui::RichText::new(error).size(style::TEXT_CAPTION).color(color)).wrap(),
            );
        }
    }

    fn message_ui(&mut self, ui: &mut egui::Ui, failures: &[theme::Failure]) {
        let current = theme::current(ui.ctx());
        if self.confirm && !failures.is_empty() {
            ui.label(
                egui::RichText::new(t!("theme-editor-confirm", count = failures.len()))
                    .color(current.warn.color32()),
            );
        } else if let Some((ok, text)) = &self.message {
            let color = if *ok { current.ok } else { current.danger };
            ui.label(egui::RichText::new(text).color(color.color32()));
        }
    }
}

fn failure_text(failure: &theme::Failure) -> String {
    t!(
        "settings-theme-contrast-fail",
        pair = failure.pair.replace('/', " / "),
        ratio = format!("{:.2}", failure.ratio),
        minimum = format!("{}", failure.minimum)
    )
}

/// Height of the preview of the edited theme.
const PREVIEW_HEIGHT: f32 = 160.0;

/// A catalog and session in miniature, painted only with the edited
/// colors, and a line of the terminal theme in use.
fn preview(ui: &mut egui::Ui, draft: &AppTheme, terminal: &theme::TerminalTheme) {
    let c = |hex: Hex| -> Color32 { hex.color32() };
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), PREVIEW_HEIGHT), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let font = egui::FontId::proportional(style::TEXT_BODY);
    let stroke = |hex: Hex| egui::Stroke::new(style::STROKE_THIN, c(hex));
    painter.rect(rect, style::RADIUS_M, c(draft.background), stroke(draft.border), egui::StrokeKind::Inside);
    let side = egui::Rect::from_min_size(rect.min, egui::vec2(110.0, rect.height()));
    painter.rect(side, style::RADIUS_M, c(draft.panel), stroke(draft.border), egui::StrokeKind::Inside);
    let rows = [
        (t!("theme-editor-preview-all"), draft.text_strong, Some(draft.selection)),
        (t!("theme-editor-preview-branches"), draft.text, None),
        (t!("theme-editor-preview-servers"), draft.text_weak, None),
    ];
    for (index, (label, color, fill)) in rows.into_iter().enumerate() {
        let row = egui::Rect::from_min_size(
            side.min + egui::vec2(6.0, 8.0 + 24.0 * index as f32),
            egui::vec2(side.width() - 12.0, 22.0),
        );
        if let Some(fill) = fill {
            painter.rect_filled(row, style::RADIUS_S, c(fill));
        }
        painter.text(
            row.left_center() + egui::vec2(6.0, 0.0),
            egui::Align2::LEFT_CENTER,
            label,
            font.clone(),
            c(color),
        );
    }
    let left = side.right() + 10.0;
    let button = egui::Rect::from_min_size(egui::pos2(left, rect.top() + 8.0), egui::vec2(100.0, 24.0));
    painter.rect_filled(button, style::RADIUS_S, c(draft.accent_fill));
    painter.text(
        button.center(),
        egui::Align2::CENTER_CENTER,
        t!("theme-editor-preview-new"),
        font.clone(),
        c(draft.on_accent),
    );
    let field =
        egui::Rect::from_min_size(egui::pos2(button.right() + 8.0, button.top()), egui::vec2(120.0, 24.0));
    painter.rect_stroke(field, style::RADIUS_S, stroke(draft.border_strong), egui::StrokeKind::Inside);
    painter.text(
        field.left_center() + egui::vec2(6.0, 0.0),
        egui::Align2::LEFT_CENTER,
        t!("theme-editor-preview-search"),
        font.clone(),
        c(draft.text_weak),
    );
    let card = egui::Rect::from_min_size(
        egui::pos2(left, button.bottom() + 8.0),
        egui::vec2(rect.right() - left - 10.0, 44.0),
    );
    painter.rect(card, style::RADIUS_M, c(draft.surface), stroke(draft.border), egui::StrokeKind::Inside);
    painter.text(
        card.min + egui::vec2(8.0, 6.0),
        egui::Align2::LEFT_TOP,
        "servidor-01",
        font.clone(),
        c(draft.text_strong),
    );
    let address =
        painter.layout_no_wrap("192.0.2.31".into(), style::monospace(style::TEXT_CAPTION), c(draft.text));
    let address_width = address.size().x;
    painter.galley(card.min + egui::vec2(8.0, 25.0), address, c(draft.text));
    let dot = card.min + egui::vec2(8.0 + address_width + 10.0, 32.0);
    painter.circle_filled(dot, 4.0, c(draft.ok));
    painter.text(
        dot + egui::vec2(8.0, 0.0),
        egui::Align2::LEFT_CENTER,
        t!("theme-editor-preview-on"),
        egui::FontId::proportional(style::TEXT_CAPTION),
        c(draft.text_weak),
    );
    let term =
        egui::Rect::from_min_size(egui::pos2(left, card.bottom() + 8.0), egui::vec2(card.width(), 44.0));
    painter.rect_filled(term, style::RADIUS_M, terminal.background.color32());
    let line = t!("settings-terminal-preview");
    let colors = [
        terminal.palette[2],
        terminal.foreground,
        terminal.palette[4],
        terminal.foreground,
        terminal.palette[3],
        terminal.foreground,
        terminal.palette[1],
    ];
    let mono = style::monospace(style::TEXT_CAPTION);
    let mut x = term.left() + 8.0;
    // A word that does not fit whole inside the box is left out, not cut.
    for (text, color) in line.split('|').zip(colors) {
        let galley = painter.layout_no_wrap(text.to_string(), mono.clone(), color.color32());
        let width = galley.size().x;
        if x + width > term.right() - 8.0 {
            break;
        }
        painter.galley(egui::pos2(x, term.top() + 6.0), galley, color.color32());
        x += width;
    }
    let card = term;
    let states = [
        (t!("theme-editor-preview-down"), draft.danger),
        (t!("theme-editor-preview-ssh"), draft.warn),
        (t!("theme-editor-preview-accent"), draft.accent),
    ];
    let mut x = left;
    for (label, color) in states {
        let galley = painter.layout_no_wrap(label, font.clone(), c(color));
        let width = galley.size().x;
        painter.galley(egui::pos2(x, card.bottom() + 10.0), galley, c(color));
        x += width + 12.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dark() -> AppTheme {
        AppTheme::builtin().into_iter().find(|builtin| builtin.name == theme::DARK).unwrap()
    }

    #[test]
    fn every_color_field_is_one_token() {
        let names: Vec<_> = Token::all().map(Token::name).collect();
        assert_eq!(names.len(), 21);
        let mut unique = names.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 21);
        // Each token reaches its own field: the TOML key of that name changes.
        for token in Token::all() {
            let mut edited = dark();
            token.set(&mut edited, Hex([1, 2, 3]));
            assert_eq!(token.get(&edited), Hex([1, 2, 3]));
            let line = edited
                .to_toml()
                .lines()
                .find(|line| line.starts_with(&format!("{} =", token.name())))
                .map(str::to_string);
            assert_eq!(line, Some(format!("{} = \"#010203\"", token.name())), "{}", token.name());
        }
    }

    #[test]
    fn failures_follow_the_edited_color() {
        let mut edited = dark();
        assert!(edited.contrast_failures().is_empty());
        let background = edited.background;
        Token::TextWeak.set(&mut edited, background);
        let failures = edited.contrast_failures();
        assert!(!Token::TextWeak.failures(&failures).is_empty());
        assert!(Token::Text.failures(&failures).is_empty());
        assert!(Token::Background.failures(&failures).is_empty());
    }

    #[test]
    fn save_makes_the_draft_the_custom_theme_and_picks_it() {
        let mut prefs = Preferences::default();
        save(&mut prefs, AppTheme { name: "Importado".into(), accent: Hex([9, 9, 9]), ..dark() });
        assert_eq!(prefs.theme, theme::CUSTOM);
        assert_eq!(prefs.custom_theme.name, theme::CUSTOM);
        assert_eq!(prefs.app_theme().accent, Hex([9, 9, 9]));
    }

    #[test]
    fn the_editor_starts_from_the_custom_colors() {
        let prefs = Preferences::default();
        assert_eq!(ThemeEditor::open(&prefs).draft, theme::custom_default());
    }
}
