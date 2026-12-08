//! Items of a popup menu, `.menu` of the mockup: rows of 28 points with a
//! 12 point icon, the label in 13 points and the shortcut at the right in
//! a `kbd` box; the head line `.mh` and the check items.

use eframe::egui::{
    self, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, vec2,
};

use crate::icons::{self, Icon};
use crate::style;
use crate::theme;

/// Narrowest menu, `min-width: 208px` of `.menu`.
pub const MIN_WIDTH: f32 = 208.0;

const ICON: f32 = 12.0;
const KBD_PADDING: f32 = 5.0;
const KBD_HEIGHT: f32 = 18.0;

/// What a menu row shows besides its label.
#[derive(Default)]
pub struct Item<'a> {
    pub icon: Option<Icon>,
    pub shortcut: Option<&'a str>,
    /// In `danger`, as "Excluir…".
    pub danger: bool,
    pub enabled: bool,
}

impl Item<'_> {
    pub fn new(icon: Icon) -> Self {
        Self { icon: Some(icon), enabled: true, ..Self::default() }
    }
}

impl<'a> Item<'a> {
    pub fn shortcut(mut self, shortcut: &'a str) -> Self {
        self.shortcut = Some(shortcut);
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// A menu row; clicking it closes the menu.
pub fn item(ui: &mut Ui, label: &str, item: Item<'_>) -> Response {
    let response = row(ui, label, item);
    if response.clicked() {
        ui.close();
    }
    response
}

/// A check row (`menuitemcheckbox`): a check or an empty square before the
/// label. Clicking it leaves the menu open, so several can change.
pub fn check(ui: &mut Ui, label: &str, on: bool) -> Response {
    let response = row(ui, label, Item::new(if on { Icon::Check } else { Icon::Square }));
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label));
    response
}

fn row(ui: &mut Ui, label: &str, item: Item<'_>) -> Response {
    let theme = theme::current(ui.ctx());
    let width = row_width(ui, label, &item);
    let sense = if item.enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(width, style::ROW_HEIGHT), sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, item.enabled, label));
    let hovered = item.enabled && (response.hovered() || response.has_focus());
    let painter = ui.painter();
    if hovered {
        painter.rect_filled(rect, CornerRadius::same(style::RADIUS_M), theme.hover.color32());
    }
    let color = if !item.enabled {
        theme.text_weak
    } else if item.danger {
        theme.danger
    } else if hovered {
        theme.text_strong
    } else {
        theme.text
    };
    let mut x = rect.left() + style::SPACE_2;
    if let Some(icon) = item.icon {
        let icon_rect =
            Rect::from_min_size(Pos2::new(x, rect.center().y - ICON / 2.0), egui::Vec2::splat(ICON));
        icons::paint(painter, icon_rect, icon, color.color32());
        x += ICON + style::SPACE_2;
    }
    let galley =
        painter.layout_no_wrap(label.to_owned(), style::proportional(style::TEXT_BODY), color.color32());
    painter.galley(Pos2::new(x, rect.center().y - galley.size().y / 2.0), galley, color.color32());
    if let Some(shortcut) = item.shortcut {
        kbd(painter, &theme, Pos2::new(rect.right() - style::SPACE_2, rect.center().y), shortcut);
    }
    response
}

/// The menu's width once it is laid out; in the sizing pass, what the
/// row needs, so the menu takes the width of its widest row.
fn row_width(ui: &Ui, label: &str, item: &Item<'_>) -> f32 {
    let least = MIN_WIDTH - 2.0 * style::SPACE_1;
    if !ui.is_sizing_pass() {
        return ui.available_width().max(least);
    }
    let measure = |text: &str, font: FontId| {
        ui.painter().layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER).size().x
    };
    let icon = if item.icon.is_some() { ICON + style::SPACE_2 } else { 0.0 };
    let shortcut = item.shortcut.map_or(0.0, |text| {
        style::SPACE_3 + measure(text, FontId::monospace(style::TEXT_CAPTION)) + 2.0 * KBD_PADDING
    });
    (2.0 * style::SPACE_2 + icon + measure(label, style::proportional(style::TEXT_BODY)) + shortcut)
        .max(least)
}

/// `.mh`: the weak 11 point head line in capitals, with an icon when given.
pub fn head(ui: &mut Ui, icon: Option<Icon>, text: &str) {
    head_as_written(ui, icon, &text.to_uppercase());
}

/// [`head`] with a file name, kept as written: `APP.LOG` would name another
/// file on a server where case matters.
pub fn head_as_written(ui: &mut Ui, icon: Option<Icon>, text: &str) {
    let theme = theme::current(ui.ctx());
    let color = theme.text_weak.color32();
    let font = FontId::new(11.0, style::semibold());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, color);
    let height = style::SPACE_2 + galley.size().y + style::SPACE_1;
    let natural = galley.size().x + 2.0 * style::SPACE_2;
    let width = if ui.is_sizing_pass() { natural } else { ui.available_width().max(natural) };
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let mut x = rect.left() + style::SPACE_2;
    let center = rect.top() + style::SPACE_2 + galley.size().y / 2.0;
    if let Some(icon) = icon {
        let icon_rect = Rect::from_min_size(Pos2::new(x, center - ICON / 2.0), egui::Vec2::splat(ICON));
        icons::paint(ui.painter(), icon_rect, icon, color);
        x += ICON + 6.0;
    }
    ui.painter().galley(Pos2::new(x, rect.top() + style::SPACE_2), galley, color);
}

/// `.menu hr`: a line in `border` with 4 points above and below.
pub fn separator(ui: &mut Ui) {
    let theme = theme::current(ui.ctx());
    let width = if ui.is_sizing_pass() { 0.0 } else { ui.available_width() };
    let (rect, _) = ui.allocate_exact_size(vec2(width, 2.0 * style::SPACE_1 + 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(style::STROKE_THIN, theme.border.color32()),
    );
}

/// A weak note inside a menu, as the `.hint` lines of the mockup.
pub fn note(ui: &mut Ui, text: &str) {
    let theme = theme::current(ui.ctx());
    ui.horizontal(|ui| {
        ui.add_space(style::SPACE_2);
        ui.label(egui::RichText::new(text).size(style::TEXT_CAPTION).color(theme.text_weak.color32()));
    });
}

/// A `kbd` box whose right edge and vertical center are at `anchor`.
pub fn kbd(painter: &egui::Painter, theme: &theme::AppTheme, anchor: Pos2, text: &str) -> Rect {
    let galley =
        painter.layout_no_wrap(text.to_owned(), FontId::monospace(style::TEXT_CAPTION), theme.text.color32());
    let size = vec2(galley.size().x + 2.0 * KBD_PADDING, KBD_HEIGHT);
    let rect = Rect::from_min_size(Pos2::new(anchor.x - size.x, anchor.y - size.y / 2.0), size);
    let radius = CornerRadius::same(style::RADIUS_M);
    painter.rect_filled(rect, radius, theme.panel.color32());
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(style::STROKE_THIN, theme.border_strong.color32()),
        StrokeKind::Inside,
    );
    painter.galley(rect.center() - galley.size() / 2.0, galley, Color32::PLACEHOLDER);
    rect
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text the heads paint.
    fn painted(show: impl Fn(&mut Ui)) -> Vec<String> {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| show(ui));
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_string()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_file_name_keeps_its_case() {
        assert_eq!(painted(|ui| head(ui, None, "Colunas")), ["COLUNAS"]);
        assert_eq!(painted(|ui| head_as_written(ui, None, "app.log.gz")), ["app.log.gz"]);
    }
}
