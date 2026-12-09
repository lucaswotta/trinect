//! The shortcut sheet of F1 (`openShortcuts` and `shortcutTable` of the
//! mockup): every action with its key, the fixed keys and the legend of
//! the services symbol.

use eframe::egui::{self, Align2, Pos2, Sense, vec2};

use crate::catalog_view::controls::{btn, key_cap, key_cap_width};
use crate::components;
use crate::i18n::t;
use crate::icons::Icon;
use crate::shortcuts::{Action, Shortcuts};
use crate::style;
use crate::theme;

/// The key that opens the sheet, fixed.
pub const KEY: egui::Key = egui::Key::F1;
/// Width of the key column, as `.keys-table`.
const KEY_COLUMN: f32 = 180.0;
const ROW: f32 = 22.0;

/// What the footer of the sheet asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Close,
    About,
    Keyboard,
}

/// Draws the sheet; `release_key` is the label of the key that frees a
/// captured keyboard.
pub fn show(ctx: &egui::Context, keys: &Shortcuts, release_key: &str) -> Option<Request> {
    let mut request = None;
    let modal = components::dialog(ctx, egui::Id::unique("shortcut-sheet"), style::DIALOG_L, |ui| {
        if components::dialog_header(ui, Icon::Keyboard, &t!("sheet-title"), None, true) {
            request = Some(Request::Close);
        }
        let height = (ctx.content_rect().height() * 0.88 - 92.0).max(120.0);
        egui::ScrollArea::vertical().max_height(height).show(ui, |ui| {
            components::dialog_body(ui, |ui| {
                let mut groups: Vec<String> = Vec::new();
                for action in Action::ALL {
                    if !groups.contains(&action.group()) {
                        groups.push(action.group());
                    }
                }
                for (index, group) in groups.iter().enumerate() {
                    let mut rows: Vec<(String, String)> = Action::ALL
                        .into_iter()
                        .filter(|action| action.group() == *group)
                        .map(|action| (keys.text(action), action.label()))
                        .collect();
                    if index == 0 {
                        rows.push((KEY.name().to_string(), t!("sheet-help")));
                    }
                    table(ui, group, &rows);
                }
                table(ui, &t!("sheet-group-vnc"), &[(release_key.to_string(), t!("sheet-release"))]);
                let fixed = [
                    (t!("sheet-fixed-arrows-key"), t!("sheet-fixed-arrows")),
                    ("Enter".to_string(), t!("sheet-fixed-enter")),
                    ("Esc".to_string(), t!("sheet-fixed-esc")),
                    ("Delete".to_string(), t!("sheet-fixed-delete")),
                    (t!("sheet-fixed-numbers-key"), t!("sheet-fixed-numbers")),
                    (t!("sheet-fixed-click-key"), t!("sheet-fixed-click")),
                    ("Ctrl+Shift+F".to_string(), t!("sheet-fixed-find")),
                    (t!("sheet-fixed-ip-key"), t!("sheet-fixed-ip")),
                ];
                table(ui, &t!("sheet-group-fixed"), &fixed);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = style::SPACE_2;
                    heading(ui, &t!("sheet-group-services"));
                    crate::catalog_view::services_legend(ui, f32::INFINITY);
                });
            });
        });
        let mut about = false;
        components::dialog_footer(
            ui,
            |ui| {
                about = ui.add(btn(t!("sheet-about")).icon(Icon::Info)).clicked();
                // The guide in the interface's language, on GitHub.
                if ui.add(btn(t!("sheet-guide")).icon(Icon::External)).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(t!("sheet-guide-url")));
                }
            },
            |ui| {
                if ui.add(btn(t!("sheet-change")).icon(Icon::Keyboard)).clicked() {
                    request = Some(Request::Keyboard);
                }
            },
        );
        if about {
            request = Some(Request::About);
        }
    });
    if modal.should_close() && request.is_none() {
        request = Some(Request::Close);
    }
    request
}

fn heading(ui: &mut egui::Ui, text: &str) {
    let theme = theme::current(ui.ctx());
    ui.label(
        egui::RichText::new(text).font(style::strong(style::TEXT_BODY)).color(theme.text_strong.color32()),
    );
}

/// One group: its name and a row per key, the key cap in a 180 point column.
fn table(ui: &mut egui::Ui, title: &str, rows: &[(String, String)]) {
    let theme = theme::current(ui.ctx());
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = style::SPACE_2;
            heading(ui, title);
        });
        for (key, what) in rows {
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
            let cap = key_cap_width(ui, key);
            key_cap(ui, Pos2::new(row.left() + cap, row.center().y), key);
            ui.painter().text(
                // A key wider than its column pushes its own text.
                Pos2::new(row.left() + cap.max(KEY_COLUMN) + style::SPACE_3, row.center().y),
                Align2::LEFT_CENTER,
                what,
                style::proportional(style::TEXT_BODY),
                theme.text.color32(),
            );
        }
    });
}
