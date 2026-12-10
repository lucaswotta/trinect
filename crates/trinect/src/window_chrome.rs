//! The windows open without the system's title bar, which would stack a
//! second bar over the tab bar. The tab bar takes its place: minimize,
//! maximize and close at its right, the window moves when its empty part is
//! dragged and maximizes on a double click there, and the edges resize it.
//! Moving and resizing are left to the system (`StartDrag`, `BeginResize`),
//! so snapping to a screen edge keeps working on Windows, X11 and Wayland.

use eframe::egui::{
    self, Color32, CursorIcon, Order, Pos2, Rect, ResizeDirection, Role, Sense, UiBuilder, Vec2,
    ViewportCommand, WidgetInfo,
};

use crate::i18n::t;
use crate::icons::{self, Icon};
use crate::style;
use crate::theme;

/// Width of each button, as on Windows.
const BUTTON_WIDTH: f32 = 46.0;
const BUTTONS: f32 = 3.0;
/// Band along each edge that resizes the window.
const EDGE: f32 = 5.0;
/// Band at each corner that resizes it in both directions.
const CORNER: f32 = 12.0;

/// Lays out a window's top bar: `content` gets the bar without the room of
/// the buttons, and what it leaves empty moves the window.
pub fn title_bar<R>(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let bar = ui.max_rect();
    let rest = bar.with_max_x(bar.right() - BUTTON_WIDTH * BUTTONS);
    // Registered before `content`, so its widgets lie above and keep their
    // clicks and drags.
    let empty = ui.interact(rest, ui.scope_id().with("window-move"), Sense::click_and_drag());
    if empty.double_clicked() {
        toggle_maximized(ui.ctx());
    } else if empty.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    let inner = ui.scope_builder(UiBuilder::new().max_rect(rest), content).inner;
    buttons(ui, bar);
    inner
}

fn maximized(ctx: &egui::Context) -> bool {
    ctx.input(|input| input.viewport().maximized.unwrap_or(false))
}

fn toggle_maximized(ctx: &egui::Context) {
    let maximized = maximized(ctx);
    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
}

fn buttons(ui: &mut egui::Ui, bar: Rect) {
    let ctx = ui.ctx().clone();
    let theme = theme::current(&ctx);
    let maximized = maximized(&ctx);
    let size = if maximized {
        (Icon::Copy, t!("window-restore"), ViewportCommand::Maximized(false))
    } else {
        (Icon::Square, t!("window-maximize"), ViewportCommand::Maximized(true))
    };
    let buttons = [
        (Icon::Minus, t!("window-minimize"), ViewportCommand::Minimized(true)),
        size,
        (Icon::X, t!("window-close"), ViewportCommand::Close),
    ];
    let last = buttons.len() - 1;
    for (index, (icon, hint, command)) in buttons.into_iter().enumerate() {
        let left = bar.right() - BUTTON_WIDTH * (BUTTONS - index as f32);
        let cell = Rect::from_min_size(Pos2::new(left, bar.top()), Vec2::new(BUTTON_WIDTH, bar.height()));
        let response = ui.interact(cell, ui.scope_id().with(("window-button", index)), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &hint));
        let (fill, color) = match (response.hovered(), index == last) {
            (true, true) => (theme.danger.color32(), Color32::WHITE),
            (true, false) => (theme.hover.color32(), theme.text_strong.color32()),
            (false, _) => (Color32::TRANSPARENT, theme.text.color32()),
        };
        ui.painter().rect_filled(cell, 0.0, fill);
        let mark = Rect::from_center_size(cell.center(), Vec2::splat(style::ICON_SIZE));
        icons::paint(ui.painter(), mark, icon, color);
        if response.on_hover_text(hint).clicked() {
            ctx.send_viewport_cmd(command);
        }
    }
}

/// The edges of the current window resize it. Call once a frame, after the
/// window's widgets: the bands lie above them.
pub fn resize_edges(ctx: &egui::Context) {
    let (maximized, fullscreen) =
        ctx.input(|input| (input.viewport().maximized, input.viewport().fullscreen));
    if maximized.unwrap_or(false) || fullscreen.unwrap_or(false) {
        return;
    }
    let window = ctx.content_rect();
    egui::Area::new(egui::Id::unique("window-edges"))
        .order(Order::Foreground)
        .fixed_pos(window.min)
        .interactable(true)
        .show(ctx, |ui| {
            for (index, (rect, direction)) in bands(window).into_iter().enumerate() {
                let response = ui
                    .interact(rect, ui.scope_id().with(("window-edge", index)), Sense::drag())
                    .on_hover_cursor(cursor(direction));
                if response.hovered() && ui.input(|input| input.pointer.primary_pressed()) {
                    ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(direction));
                }
            }
        });
}

/// The bands of `window` that resize it, corners last: egui gives an
/// overlap to the widget registered last, so a corner wins over its edges.
fn bands(window: Rect) -> [(Rect, ResizeDirection); 8] {
    let Rect { min, max } = window;
    let corner = |x: f32, y: f32| Rect::from_min_size(Pos2::new(x, y), Vec2::splat(CORNER));
    [
        (Rect::from_x_y_ranges(min.x..=max.x, min.y..=min.y + EDGE), ResizeDirection::North),
        (Rect::from_x_y_ranges(min.x..=max.x, max.y - EDGE..=max.y), ResizeDirection::South),
        (Rect::from_x_y_ranges(min.x..=min.x + EDGE, min.y..=max.y), ResizeDirection::West),
        (Rect::from_x_y_ranges(max.x - EDGE..=max.x, min.y..=max.y), ResizeDirection::East),
        (corner(min.x, min.y), ResizeDirection::NorthWest),
        (corner(max.x - CORNER, min.y), ResizeDirection::NorthEast),
        (corner(min.x, max.y - CORNER), ResizeDirection::SouthWest),
        (corner(max.x - CORNER, max.y - CORNER), ResizeDirection::SouthEast),
    ]
}

fn cursor(direction: ResizeDirection) -> CursorIcon {
    match direction {
        ResizeDirection::North => CursorIcon::ResizeNorth,
        ResizeDirection::South => CursorIcon::ResizeSouth,
        ResizeDirection::East => CursorIcon::ResizeEast,
        ResizeDirection::West => CursorIcon::ResizeWest,
        ResizeDirection::NorthEast => CursorIcon::ResizeNorthEast,
        ResizeDirection::SouthEast => CursorIcon::ResizeSouthEast,
        ResizeDirection::NorthWest => CursorIcon::ResizeNorthWest,
        ResizeDirection::SouthWest => CursorIcon::ResizeSouthWest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The band egui would pick: the last one registered under the point.
    fn direction_at(window: Rect, point: Pos2) -> Option<ResizeDirection> {
        bands(window).into_iter().rev().find(|(rect, _)| rect.contains(point)).map(|(_, direction)| direction)
    }

    #[test]
    fn corners_win_over_edges() {
        let window = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        assert_eq!(direction_at(window, Pos2::new(1.0, 1.0)), Some(ResizeDirection::NorthWest));
        assert_eq!(direction_at(window, Pos2::new(799.0, 8.0)), Some(ResizeDirection::NorthEast));
        assert_eq!(direction_at(window, Pos2::new(400.0, 2.0)), Some(ResizeDirection::North));
        assert_eq!(direction_at(window, Pos2::new(2.0, 300.0)), Some(ResizeDirection::West));
        assert_eq!(direction_at(window, Pos2::new(400.0, 300.0)), None);
    }
}
