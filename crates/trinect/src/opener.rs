//! "Open a connection", the "+" of the tab bar: a search over the catalog
//! and a quick connection to a typed address, shown over whatever tab is
//! in front, so a second session opens without going back to the catalog.

use eframe::egui::{self, Align2, CornerRadius, Key, Pos2, Rect, Sense, vec2};

use crate::catalog::{Catalog, Connection};
use crate::catalog_list::QuickTarget;
use crate::components;
use crate::i18n::t;
use crate::icons::{self, Icon};
use crate::style;
use crate::theme;

/// Rows shown before the list scrolls.
const VISIBLE_ROWS: usize = 8;
/// Connections listed at most; the search narrows the rest.
const LISTED: usize = 50;

pub struct Opener {
    query: String,
    /// The row Enter opens.
    selected: usize,
    focus: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    /// A catalog connection, by id.
    Open(String),
    Quick(QuickTarget),
    /// The editor of a new connection.
    New,
    Close,
}

#[derive(Debug, PartialEq)]
enum Row<'a> {
    Quick(QuickTarget),
    Connection(&'a Connection),
    New,
}

impl Default for Opener {
    fn default() -> Self {
        Self { query: String::new(), selected: 0, focus: true }
    }
}

/// The rows for `query` that scroll: the connections it finds, the most
/// recently used first. "Nova conexão…" stays below them, out of the
/// scrolling list, at the index after the last row. A text that reads as an address
/// offers the quick connection, first when it looks like one (`@`, `:` or
/// `.`) or finds nothing.
fn rows<'a>(catalog: &'a Catalog, query: &str) -> Vec<Row<'a>> {
    let text = query.trim();
    let mut found: Vec<&Connection> =
        catalog.connections.iter().filter(|connection| connection.matches(text)).collect();
    found.sort_by_key(|connection| std::cmp::Reverse(connection.last_used));
    found.truncate(LISTED);
    let quick = Some(text)
        .filter(|text| !text.is_empty() && !text.contains(char::is_whitespace) && !text.starts_with('#'))
        .and_then(QuickTarget::parse);
    // The bare host of a connection is that connection first.
    let known = found.iter().any(|connection| connection.host.eq_ignore_ascii_case(text));
    let quick_first = !known && (text.contains(['@', ':', '.']) || found.is_empty());
    let mut rows: Vec<Row> = found.into_iter().map(Row::Connection).collect();
    if let Some(quick) = quick {
        rows.insert(if quick_first { 0 } else { rows.len() }, Row::Quick(quick));
    }
    rows
}

impl Opener {
    /// `open` holds the ids of the connections with a session open, whose
    /// row goes to their tab.
    pub fn show(&mut self, ctx: &egui::Context, catalog: &Catalog, open: &[&str]) -> Option<Picked> {
        let mut rows = rows(catalog, &self.query);
        // The last place is "Nova conexão…", under the list.
        let places = rows.len() + 1;
        self.selected = self.selected.min(places - 1);
        let keys = crate::shortcuts::current(ctx);
        let (up, down, enter, new) = ctx.input_mut(|input| {
            (
                input.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                input.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                input.consume_key(egui::Modifiers::NONE, Key::Enter),
                keys.pressed(input, crate::shortcuts::Action::New),
            )
        });
        if down {
            self.selected = (self.selected + 1) % places;
        }
        if up {
            self.selected = (self.selected + places - 1) % places;
        }
        let mut picked = enter.then_some(self.selected);
        if new {
            picked = Some(rows.len());
        }
        let moved = up || down;
        let modal = components::dialog(ctx, egui::Id::unique("opener"), style::DIALOG_M, |ui| {
            components::dialog_body(ui, |ui| {
                let has_text = !self.query.is_empty();
                let edit = egui::TextEdit::singleline(&mut self.query)
                    .hint_text(t!("opener-hint"))
                    .desired_width(f32::INFINITY);
                let (field, cleared) =
                    components::search_field(ui, edit, "Esc", &t!("opener-clear"), has_text);
                if field.changed() {
                    self.selected = 0;
                }
                if cleared {
                    self.query.clear();
                    self.selected = 0;
                }
                if std::mem::take(&mut self.focus) || cleared || !field.has_focus() {
                    field.request_focus();
                }
                ui.add_space(style::SPACE_1);
                if !rows.is_empty() {
                    let height = style::ROW_HEIGHT * rows.len().min(VISIBLE_ROWS) as f32;
                    egui::ScrollArea::vertical().max_height(height).auto_shrink([false, true]).show(
                        ui,
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            for (index, row) in rows.iter().enumerate() {
                                let response = row_ui(ui, row, index == self.selected, open);
                                if moved && index == self.selected {
                                    response.scroll_to_me(None);
                                }
                                if response.clicked() {
                                    picked = Some(index);
                                }
                            }
                        },
                    );
                }
                if row_ui(ui, &Row::New, self.selected == rows.len(), open).clicked() {
                    picked = Some(rows.len());
                }
                ui.add_space(style::SPACE_1);
                components::note(ui, &t!("opener-keys", new = keys.text(crate::shortcuts::Action::New)));
            });
        });
        rows.push(Row::New);
        match picked.and_then(|index| rows.into_iter().nth(index)) {
            Some(Row::Quick(target)) => Some(Picked::Quick(target)),
            Some(Row::Connection(connection)) => Some(Picked::Open(connection.id.clone())),
            Some(Row::New) => Some(Picked::New),
            None => modal.should_close().then_some(Picked::Close),
        }
    }
}

/// One row: icon, name and, at the right, the host or what the row does.
fn row_ui(ui: &mut egui::Ui, row: &Row<'_>, selected: bool, open: &[&str]) -> egui::Response {
    let theme = theme::current(ui.ctx());
    let (icon, label, detail) = match row {
        Row::Quick(target) => {
            let mut address = target.host.clone();
            if !target.user.is_empty() {
                address = format!("{}@{address}", target.user);
            }
            if let Some(port) = target.port {
                address = format!("{address}:{port}");
            }
            (Icon::Zap, t!("opener-quick", address = address), t!("opener-quick-detail"))
        }
        Row::Connection(connection) => {
            let detail = match open.contains(&connection.id.as_str()) {
                true => t!("opener-open-tab", host = connection.host.as_str()),
                false => connection.host.clone(),
            };
            let icon = if connection.services.vnc { Icon::Monitor } else { Icon::Terminal };
            (icon, connection.name.clone(), detail)
        }
        Row::New => (Icon::Plus, t!("opener-new"), String::new()),
    };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), style::ROW_HEIGHT), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &label));
    let painter = ui.painter();
    if selected || response.hovered() {
        let fill = if selected { theme.selection } else { theme.hover };
        painter.rect_filled(rect, CornerRadius::same(style::RADIUS_M), fill.color32());
    }
    let strong = theme.text_strong.color32();
    let size = style::ICON_SIZE_SMALL;
    let left = rect.left() + style::SPACE_2;
    let icon_rect = Rect::from_min_size(Pos2::new(left, rect.center().y - size / 2.0), vec2(size, size));
    icons::paint(painter, icon_rect, icon, if selected { strong } else { theme.text.color32() });
    let detail =
        painter.layout_no_wrap(detail, style::monospace(style::TEXT_CAPTION), theme.text_weak.color32());
    let detail_left = rect.right() - style::SPACE_2 - detail.size().x;
    painter.galley(Pos2::new(detail_left, rect.center().y - detail.size().y / 2.0), detail, strong);
    let name_left = left + size + style::SPACE_2;
    let clip = Rect::from_min_max(
        Pos2::new(name_left, rect.top()),
        Pos2::new(detail_left - style::SPACE_2, rect.bottom()),
    );
    painter.with_clip_rect(clip.intersect(painter.clip_rect())).text(
        Pos2::new(name_left, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        style::proportional(style::TEXT_BODY),
        strong,
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        let connection = |name: &str, host: &str, last_used| Connection {
            name: name.into(),
            host: host.into(),
            last_used,
            ..Connection::new()
        };
        Catalog {
            connections: vec![
                connection("Filial 117", "192.0.2.17", Some(10)),
                connection("Filial 118", "192.0.2.18", Some(30)),
                connection("Bastião", "bastiao.lan", None),
            ],
            ..Catalog::default()
        }
    }

    fn names(rows: &[Row<'_>]) -> Vec<String> {
        rows.iter()
            .map(|row| match row {
                Row::Quick(target) => format!("quick:{}", target.host),
                Row::Connection(connection) => connection.name.clone(),
                Row::New => "new".into(),
            })
            .collect()
    }

    #[test]
    fn an_empty_search_lists_the_catalog_by_last_use() {
        let catalog = catalog();
        assert_eq!(names(&rows(&catalog, "")), ["Filial 118", "Filial 117", "Bastião"]);
    }

    #[test]
    fn a_name_finds_connections_and_offers_the_address_after_them() {
        let catalog = catalog();
        assert_eq!(names(&rows(&catalog, "filial")), ["Filial 118", "Filial 117", "quick:filial"]);
        assert_eq!(names(&rows(&catalog, "filial 118")), ["Filial 118"]);
    }

    #[test]
    fn an_address_offers_the_quick_connection_first() {
        let catalog = catalog();
        // Even to a host of the catalog: another user or port is a new login.
        assert_eq!(names(&rows(&catalog, "root@192.0.2.17:2222")), ["quick:192.0.2.17"]);
        assert_eq!(names(&rows(&catalog, "192.0.2.17")), ["Filial 117", "quick:192.0.2.17"]);
        assert_eq!(names(&rows(&catalog, "servidor")), ["quick:servidor"]);
        assert!(rows(&catalog, "#ops").is_empty());
    }
}
