//! Grid: one tile per connection with the last screen kept when its VNC
//! session closed. It reads files only and never connects; live screens
//! are the wall's (F4).

use chrono::{Local, TimeZone};

use super::*;
use crate::snapshot::{self, Gallery, Picture};

const LINE_1: f32 = 32.0;
const LINE_2: f32 = 24.0;
const LINE_3: f32 = 20.0;

/// Tiles that fit in `width`, each at least `TILE_MIN_WIDTH` wide, as the
/// mockup's `repeat(auto-fill, minmax(208px, 1fr))`.
pub fn columns(width: f32) -> usize {
    (((width + style::TILE_GAP) / (style::TILE_MIN_WIDTH + style::TILE_GAP)).floor() as usize).max(1)
}

/// The tiles of one group: those with a screen, then those without.
pub struct Section<'a> {
    /// `None` when the filter shows every connection without groups.
    pub folder: Option<&'a str>,
    pub screens: Vec<&'a Connection>,
    pub plain: Vec<&'a Connection>,
}

pub fn sections<'a>(visible: &[&'a Connection], flat: bool) -> Vec<Section<'a>> {
    let mut sections: Vec<Section<'a>> = Vec::new();
    for &connection in visible {
        let folder = (!flat).then_some(connection.folder.as_str());
        if sections.last().is_none_or(|section| section.folder != folder) {
            sections.push(Section { folder, screens: Vec::new(), plain: Vec::new() });
        }
        let section = sections.last_mut().expect("pushed above");
        if connection.services.vnc {
            section.screens.push(connection);
        } else {
            section.plain.push(connection);
        }
    }
    sections
}

/// "imagem de hoje 14:32", "de ontem", "de 28/11", in local time.
pub fn snapshot_when(taken: u64, now: u64) -> String {
    let local = |seconds: u64| Local.timestamp_opt(seconds as i64, 0).single();
    let (Some(taken), Some(now)) = (local(taken), local(now)) else { return String::new() };
    let time = taken.format("%H:%M").to_string();
    match (now.date_naive() - taken.date_naive()).num_days() {
        0 => t!("catalog-snapshot-today", time = time),
        1 => t!("catalog-snapshot-yesterday", time = time),
        _ => t!("catalog-snapshot-day", day = taken.format("%d/%m").to_string(), time = time),
    }
}

impl CatalogView {
    /// Draws the grid and returns its tiles in the order the keys walk.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn grid_ui<'a>(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        gallery: &mut Gallery,
        theme: &AppTheme,
        visible: &[&'a Connection],
        state: &dyn Fn(&str) -> RowState,
        color_of: &dyn Fn(&str) -> Color32,
        action: &mut Option<CatalogAction>,
    ) -> Vec<&'a Connection> {
        let sections = sections(visible, self.filter.is_flat());
        let order: Vec<&Connection> = sections
            .iter()
            .filter(|section| section.folder.is_none_or(|folder| !self.collapsed.contains(folder)))
            .flat_map(|section| section.screens.iter().chain(&section.plain).copied())
            .collect();
        let mut rects = Vec::new();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(style::TILE_GAP, 0.0);
            let width = ui.available_width();
            let count = columns(width);
            let tile_width = (width - style::TILE_GAP * (count - 1) as f32) / count as f32;
            for section in &sections {
                if let Some(folder) = section.folder {
                    let total = section.screens.len() + section.plain.len();
                    self.section_ui(ui, catalog, theme, folder, total, color_of, action);
                    if self.collapsed.contains(folder) {
                        continue;
                    }
                }
                // `.tiles { padding: 12px 0 8px }`; the ones without a screen
                // come right under, as `.tiles.compact { padding-top: 0 }`.
                for (tiles, compact) in [(&section.screens, false), (&section.plain, true)] {
                    if tiles.is_empty() {
                        continue;
                    }
                    if !compact {
                        ui.add_space(style::SPACE_3);
                    }
                    for (index, row) in tiles.chunks(count).enumerate() {
                        if index > 0 {
                            ui.add_space(style::TILE_GAP);
                        }
                        ui.horizontal(|ui| {
                            for &connection in row {
                                let rect = self.tile_ui(
                                    ui,
                                    catalog,
                                    gallery,
                                    theme,
                                    connection,
                                    state(&connection.id),
                                    tile_width,
                                    compact,
                                    &order,
                                    action,
                                );
                                rects.push((connection.id.clone(), rect));
                            }
                        });
                    }
                    ui.add_space(style::SPACE_2);
                }
            }
        });
        self.tile_rects = rects;
        order
    }

    #[allow(clippy::too_many_arguments)]
    fn tile_ui(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        gallery: &mut Gallery,
        theme: &AppTheme,
        connection: &Connection,
        state: RowState,
        width: f32,
        compact: bool,
        order: &[&Connection],
        action: &mut Option<CatalogAction>,
    ) -> Rect {
        let id = &connection.id;
        // `.thumb { aspect-ratio: 4 / 3 }`, its bottom line included.
        let thumb_height = if compact { 0.0 } else { ((width - 2.0) * 3.0 / 4.0).round() };
        let height =
            2.0 * style::STROKE_THIN + thumb_height + LINE_1 + LINE_2 + if compact { 0.0 } else { LINE_3 };
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
        let picked = self.picked.contains(id);
        let cursor = !self.quick_selected && self.selected.as_ref() == Some(id);
        if cursor && self.scroll_to_cursor {
            ui.scroll_to_rect(rect, None);
            self.scroll_to_cursor = false;
        }
        let over = response.contains_pointer();
        let pointer = ui.ctx().pointer_hover_pos().filter(|_| over);
        let painter = ui.painter_at(rect.expand(2.0));
        let radius = CornerRadius::same(style::RADIUS_M);
        painter.rect_filled(rect, radius, theme.surface.color32());
        let inner = rect.shrink(style::STROKE_THIN);
        let weak = theme.text_weak.color32();
        let caption = style::proportional(style::TEXT_CAPTION);

        let mut when = t!("catalog-tile-last", when = last_used(connection.last_used));
        if !compact {
            let thumb =
                Rect::from_min_size(inner.min, vec2(inner.width(), thumb_height - style::STROKE_THIN));
            let top = CornerRadius { nw: style::RADIUS_M - 1, ne: style::RADIUS_M - 1, sw: 0, se: 0 };
            // Only tiles on screen ask for their picture, so opening the
            // grid reads a screenful and not the whole catalog.
            let picture =
                if ui.is_rect_visible(thumb) { gallery.get(ui.ctx(), id) } else { Picture::Loading };
            let loading = matches!(picture, Picture::Loading);
            let shown = match picture {
                Picture::Ready(shown) => Some(shown),
                _ => None,
            };
            match shown {
                Some(shown) => {
                    painter.rect_filled(thumb, top, Color32::BLACK);
                    // As `fitTiles` of the mockup: the picture takes the width
                    // and what is left over at the bottom is cut.
                    let size = shown.texture.size_vec2();
                    let image = Rect::from_min_size(thumb.min, size * (thumb.width() / size.x));
                    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                    painter.with_clip_rect(thumb).image(shown.texture.id(), image, uv, Color32::WHITE);
                }
                None if loading => {
                    painter.rect_filled(thumb, top, theme.panel.color32());
                }
                None => {
                    // `.no-snap`: two lines, 4 apart, wrapped 12 from the sides.
                    painter.rect_filled(thumb, top, theme.panel.color32());
                    let room = thumb.width() - 2.0 * style::SPACE_3;
                    let lines =
                        [t!("catalog-tile-no-snapshot"), t!("catalog-tile-no-snapshot-note")].map(|text| {
                            let mut job = egui::text::LayoutJob::simple(text, caption.clone(), weak, room);
                            job.halign = egui::Align::Center;
                            painter.layout_job(job)
                        });
                    let total = lines.iter().map(|line| line.size().y).sum::<f32>() + style::SPACE_1;
                    let mut y = thumb.center().y - total / 2.0;
                    for line in lines {
                        let height = line.size().y;
                        painter.galley(Pos2::new(thumb.center().x, y), line, weak);
                        y += height + style::SPACE_1;
                    }
                }
            }
            let line = thumb.bottom() + style::STROKE_THIN / 2.0;
            painter.hline(inner.x_range(), line, Stroke::new(style::STROKE_THIN, theme.border.color32()));
            let l3 = Rect::from_min_size(
                Pos2::new(inner.left(), inner.top() + thumb_height + LINE_1 + LINE_2),
                vec2(inner.width(), LINE_3),
            );
            let text = match shown {
                Some(shown) => snapshot_when(shown.taken, snapshot::now()),
                None if loading => String::new(),
                None => t!("catalog-tile-no-snapshot-short"),
            };
            if let Some(shown) = shown {
                when = t!("catalog-tile-not-now", when = snapshot_when(shown.taken, snapshot::now()));
            }
            let clip = painter.with_clip_rect(l3);
            let galley = elided(&clip, text, caption.clone(), weak, l3.width() - 2.0 * style::SPACE_2);
            clip.galley(Pos2::new(l3.left() + style::SPACE_2, l3.top()), galley, weak);
        }
        let mut hint = vec![connection.name.clone(), connection.host.clone()];
        if compact {
            hint.push(t!("catalog-tile-no-screen"));
        }
        hint.push(when);
        if !connection.notes.is_empty() {
            hint.push(connection.notes.clone());
        }
        let mut hint = hint.join(" \u{b7} ");

        // First line: star, name, services and Open, as `.l1`.
        let l1 = Rect::from_min_size(
            Pos2::new(inner.left(), inner.top() + thumb_height),
            vec2(inner.width(), LINE_1),
        );
        let star_cell = Rect::from_min_size(
            Pos2::new(l1.left() + style::SPACE_1, l1.center().y - style::CONTROL_HEIGHT_SMALL / 2.0),
            vec2(style::CONTROL_HEIGHT_SMALL, style::CONTROL_HEIGHT_SMALL),
        );
        star(ui, theme, &painter, star_cell.center(), connection.favorite, pointer);
        let mut right = l1.right() - style::SPACE_2;
        // As `.tile:hover .open-btn, .tile.sel .open-btn`.
        // With a session open, a double click goes to its tab instead.
        let show_open = (over || picked) && self.picked.len() <= 1 && !state.is_session();
        let mut open_clicked = false;
        if show_open {
            let open = btn(t!("catalog-tile-open")).small();
            let button_width = open.natural_width(ui);
            let button = Rect::from_min_size(
                Pos2::new(right - button_width, l1.center().y - style::CONTROL_HEIGHT_SMALL / 2.0),
                vec2(button_width, style::CONTROL_HEIGHT_SMALL),
            );
            // Placed, not put: `Ui::put` would start the next tile beside the button.
            open_clicked = controls::place(ui, button, open).clicked();
            right = button.left() - 6.0;
        }
        let glyph = services_glyph(
            &painter,
            theme,
            Pos2::new(right - SERVICES_WIDTH, l1.center().y),
            connection.services,
        );
        if pointer.is_some_and(|pointer| glyph.contains(pointer)) {
            hint = services_text(connection.services);
        }
        right = glyph.left() - 6.0;
        let name_left = star_cell.right() + 6.0;
        let name_rect = Rect::from_x_y_ranges(name_left..=right, l1.y_range());
        let name = elided(
            &painter,
            connection.name.clone(),
            style::strong(style::TEXT_BODY),
            theme.text_strong.color32(),
            name_rect.width(),
        );
        painter.with_clip_rect(name_rect).galley(
            Pos2::new(name_left, l1.center().y - name.size().y / 2.0),
            name,
            theme.text_strong.color32(),
        );

        // Second line, `.l2`: the host whole (after the user, which gives
        // way, when there is no screen), the jump and the state at the right.
        let l2 = Rect::from_min_size(Pos2::new(inner.left(), l1.bottom()), vec2(inner.width(), LINE_2));
        let y = l2.top() + (LINE_2 - style::SPACE_1) / 2.0;
        let mono = style::monospace(style::TEXT_MONO);
        let clip = painter.with_clip_rect(l2);
        let state_width = style::STATE_DOT
            + 6.0
            + painter.layout_no_wrap(state_text(state), caption.clone(), weak).size().x;
        let left = l2.left() + style::SPACE_2;
        let state_left = (l2.right() - style::SPACE_2 - state_width).max(left);
        let jump = crate::target::Jump::resolve(&connection.ssh.jump, &catalog.connections);
        let via_width = if jump.is_some() { 6.0 + style::ICON_SIZE_SMALL } else { 0.0 };
        let room = (state_left - 6.0 - left - via_width).max(0.0);
        let host = elided(&clip, connection.host.clone(), mono.clone(), theme.text.color32(), room);
        let mut x = left;
        if compact && !connection.ssh.user.is_empty() {
            let user = format!("{}@", connection.ssh.user);
            let user = elided(&clip, user, mono, weak, (room - host.size().x).max(0.0));
            let width = user.size().x;
            clip.galley(Pos2::new(x, y - user.size().y / 2.0), user, weak);
            x += width;
        }
        let host_right = x + host.size().x;
        clip.galley(Pos2::new(x, y - host.size().y / 2.0), host, theme.text.color32());
        if let Some(jump) = jump {
            let icon = Rect::from_min_size(
                Pos2::new(host_right + 6.0, y - style::ICON_SIZE_SMALL / 2.0),
                egui::Vec2::splat(style::ICON_SIZE_SMALL),
            );
            icons::paint(&clip, icon, Icon::Route, weak);
            if pointer.is_some_and(|pointer| icon.contains(pointer)) {
                hint = t!("catalog-via-tile", label = jump.label.clone());
            }
        }
        state_cell(&clip, theme, Pos2::new(state_left, y), state, weak);

        let border = if picked {
            theme.accent.color32()
        } else if over {
            theme.border_strong.color32()
        } else {
            theme.border.color32()
        };
        painter.rect_stroke(rect, radius, Stroke::new(style::STROKE_THIN, border), StrokeKind::Inside);
        if picked {
            painter.rect_stroke(rect, radius, Stroke::new(style::STROKE_THIN, border), StrokeKind::Outside);
        }
        if cursor && self.picked.len() > 1 && ui.memory(|memory| memory.focused().is_none()) {
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(style::STROKE_FOCUS, theme.accent.color32()),
                StrokeKind::Outside,
            );
        }
        components::focus_ring(ui, &response, style::STROKE_THIN);

        let response = response.on_hover_text(hint);
        if open_clicked {
            *action = Some(CatalogAction::Open(id.clone()));
        }
        self.item_interaction(
            ui,
            catalog,
            connection,
            &response,
            picked,
            star_cell,
            Rect::NOTHING,
            order,
            action,
        );
        rect
    }

    /// Up and Down in the grid go to the tile of the next row nearest to
    /// the cursor's column, as `moveSel` in the mockup.
    pub(super) fn grid_vertical(&self, from: &str, down: bool) -> Option<String> {
        let current = self.tile_rects.iter().find(|(id, _)| id == from)?.1;
        let rows = self.tile_rects.iter().filter(|(_, rect)| {
            if down { rect.top() > current.top() + 4.0 } else { rect.top() < current.top() - 4.0 }
        });
        let row_top =
            rows.map(|(_, rect)| rect.top()).reduce(|a, b| if down { a.min(b) } else { a.max(b) })?;
        self.tile_rects
            .iter()
            .filter(|(_, rect)| (rect.top() - row_top).abs() < 4.0)
            .min_by(|(_, a), (_, b)| {
                let distance = |rect: &Rect| (rect.center().x - current.center().x).abs();
                distance(a).total_cmp(&distance(b))
            })
            .map(|(id, _)| id.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_fit_the_minimum_tile_width() {
        assert_eq!(columns(100.0), 1);
        assert_eq!(columns(208.0), 1);
        assert_eq!(columns(2.0 * 208.0 + 12.0 - 0.5), 1);
        assert_eq!(columns(2.0 * 208.0 + 12.0), 2);
        // 1440 px window: sidebar 232 and 16 on each side leave 1176.
        assert_eq!(columns(1176.0), 5);
        // 720 px window with the rail: 720 - 44 - 32.
        assert_eq!(columns(644.0), 2);
    }

    /// Opening the grid on a large catalog read every picture in one
    /// frame; tiles below the fold ask for none.
    #[test]
    fn only_tiles_on_screen_ask_for_their_picture() {
        let connections: Vec<Connection> = (0..300)
            .map(|index| {
                let mut connection = Connection {
                    name: format!("Estação {index}"),
                    host: "192.0.2.31".into(),
                    ..Connection::new()
                };
                connection.services.vnc = true;
                connection
            })
            .collect();
        let catalog = Catalog { connections, ..Catalog::default() };
        let dir = std::env::temp_dir().join(format!("trinect-grid-visible-{}", std::process::id()));
        let mut gallery = Gallery::new(Some(dir));
        let mut view = CatalogView { home: Home::Grid, ..CatalogView::default() };
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                view.show(ui, &catalog, &mut gallery, &|_| RowState::Closed, true, |_| {});
            });
            output.textures_delta.clear();
        }
        let asked = gallery.asked();
        assert!((1..=20).contains(&asked), "{asked} of 300 tiles asked");
    }
}
