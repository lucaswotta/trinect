//! Widgets with the states of docs/ux/avaliacao-ux-ui.md, 5.6, drawn from
//! the tokens of `theme::current`: buttons, fields, tabs and sidebar items,
//! the focus ring and the dashed outline of a disabled control.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, Response, Role, Sense, Shape,
    Stroke, StrokeKind, TextEdit, TextWrapMode, Ui, Vec2, Widget, WidgetInfo, WidgetText, vec2,
};
use tokio::runtime::Handle;

use crate::icons::{self, Icon};
use crate::style;
use crate::theme::{self, AppTheme};

const DASH: f32 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Normal,
    /// The one main action of a bar or window.
    Primary,
    /// Without fill until the pointer is over it.
    Ghost,
    /// Text and outline in `danger`, for the action that ends a session.
    Danger,
}

/// A push button; `on` marks a pressed toggle.
#[must_use = "add it with `ui.add`"]
pub struct Button {
    kind: Kind,
    text: Option<WidgetText>,
    icon: Option<Icon>,
    on: bool,
    small: bool,
    /// Set for the shorter buttons of the status bar.
    height: Option<f32>,
}

pub fn button(text: impl Into<WidgetText>) -> Button {
    Button { kind: Kind::Normal, text: Some(text.into()), icon: None, on: false, small: false, height: None }
}

pub fn primary(text: impl Into<WidgetText>) -> Button {
    Button { kind: Kind::Primary, ..button(text) }
}

pub fn danger(text: impl Into<WidgetText>) -> Button {
    Button { kind: Kind::Danger, ..button(text) }
}

pub fn ghost(text: impl Into<WidgetText>) -> Button {
    Button { kind: Kind::Ghost, ..button(text) }
}

/// Square ghost button with an icon alone, for the universal actions of
/// 5.5; `hint` names the action for the pointer and the screen reader.
pub fn icon_button(ui: &mut Ui, icon: Icon, hint: impl Into<String>) -> Response {
    icon_toggle(ui, icon, false, hint)
}

/// An `icon_button` that shows whether what it switches is on.
pub fn icon_toggle(ui: &mut Ui, icon: Icon, on: bool, hint: impl Into<String>) -> Response {
    let hint = hint.into();
    let button = Button { kind: Kind::Ghost, text: None, icon: Some(icon), on, small: true, height: None };
    let response = ui.add(button);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &hint));
    response.on_hover_text(hint)
}

impl Button {
    /// Draws `icon` before the text.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    /// A button of `CONTROL_HEIGHT_SMALL`.
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// A small button of the status bar.
    pub fn status_bar(mut self) -> Self {
        self.small = true;
        self.height = Some(style::STATUS_BUTTON_HEIGHT);
        self
    }
}

impl Button {
    /// Height, side padding and font of the label.
    fn metrics(&self) -> (f32, f32, FontId) {
        let (height, padding, size) = if self.small {
            (style::CONTROL_HEIGHT_SMALL, style::SPACE_2, style::TEXT_CAPTION)
        } else {
            (style::CONTROL_HEIGHT, style::BUTTON_PADDING, style::TEXT_BODY)
        };
        let font = match self.kind {
            Kind::Primary => style::strong(size),
            Kind::Normal | Kind::Ghost | Kind::Danger => FontId::new(size, style::medium()),
        };
        (self.height.unwrap_or(height), padding, font)
    }

    /// Width around a label `label_width` wide.
    fn width_around(&self, label_width: f32) -> f32 {
        let (_, padding, _) = self.metrics();
        let icon = if self.icon.is_some() { style::ICON_SIZE + style::BUTTON_GAP } else { 0.0 };
        2.0 * (padding + style::STROKE_THIN) + icon + label_width
    }

    /// Width the button takes, for laying out what comes before it.
    fn width(&self, ui: &Ui) -> f32 {
        let (height, _, font) = self.metrics();
        match &self.text {
            Some(text) => {
                let galley = text.clone().into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, font);
                self.width_around(galley.size().x)
            }
            None => height,
        }
    }
}

impl Widget for Button {
    fn ui(mut self, ui: &mut Ui) -> Response {
        let theme = theme::current(ui.ctx());
        let (height, padding, font) = self.metrics();
        let galley = self.text.take().map(|text| {
            let label = text.text().to_string();
            (label, text.into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, font))
        });
        let icon_width = if self.icon.is_some() { style::ICON_SIZE } else { 0.0 };
        let width = match &galley {
            Some((_, galley)) => self.width_around(galley.size().x),
            None => height,
        };
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| match &galley {
            Some((label, _)) => WidgetInfo::selected(Role::Button, enabled, self.on, label),
            None => WidgetInfo::new(Role::Button),
        });
        if !ui.is_rect_visible(rect) {
            return response;
        }

        let c = |hex: theme::Hex| hex.color32();
        let hovered = response.hovered() && enabled;
        let high_contrast = theme.is_high_contrast();
        let (fill, border, text) = if !enabled {
            let border = if self.kind == Kind::Ghost { Color32::TRANSPARENT } else { c(theme.border_strong) };
            (Color32::TRANSPARENT, border, c(theme.text_weak))
        } else {
            match self.kind {
                Kind::Normal if self.on => (c(theme.selection), c(theme.accent), c(theme.text_strong)),
                Kind::Normal => (
                    c(if hovered { theme.hover } else { theme.raised }),
                    c(theme.border),
                    c(theme.text_strong),
                ),
                Kind::Primary => {
                    let border = if hovered { theme.text_strong } else { theme.accent_fill };
                    (c(theme.accent_fill), c(border), c(theme.on_accent))
                }
                Kind::Danger => {
                    let fill = if hovered { c(theme.danger_bg) } else { Color32::TRANSPARENT };
                    (fill, c(theme.danger), c(theme.danger))
                }
                Kind::Ghost => {
                    let fill = if self.on {
                        c(theme.selection)
                    } else if hovered {
                        c(theme.hover)
                    } else {
                        Color32::TRANSPARENT
                    };
                    let border = if high_contrast { c(theme.border) } else { Color32::TRANSPARENT };
                    let text = if hovered || self.on { theme.text_strong } else { theme.text };
                    (fill, border, c(text))
                }
            }
        };
        let painter = ui.painter();
        let radius = CornerRadius::same(style::RADIUS_M);
        painter.rect_filled(rect, radius, fill);
        let outline = Stroke::new(style::STROKE_THIN, border);
        if enabled {
            painter.rect_stroke(rect, radius, outline, StrokeKind::Inside);
        } else {
            dashed_outline(ui, rect, outline);
        }
        let mut x = rect.left() + padding + style::STROKE_THIN;
        if let Some(icon) = self.icon {
            let icon_rect = if galley.is_some() {
                Rect::from_min_size(Pos2::new(x, rect.center().y - icon_width / 2.0), Vec2::splat(icon_width))
            } else {
                Rect::from_center_size(rect.center(), Vec2::splat(style::ICON_SIZE))
            };
            icons::paint(painter, icon_rect, icon, text);
            x += icon_width + style::BUTTON_GAP;
        }
        if let Some((_, galley)) = galley {
            let top = rect.center().y - galley.size().y / 2.0;
            painter.galley(Pos2::new(x, top), galley, text);
        }
        focus_ring(ui, &response, style::FOCUS_OFFSET);
        response
    }
}

/// Buttons of one choice inside a single `border_strong` outline, as `.seg`
/// of the mockup: the chosen one on `selection` with a 2 point `accent`
/// line at the bottom. An empty label leaves the icon alone. Returns the
/// option clicked this frame.
/// Without an icon an option shows only its label, as `.seg` in the mockup.
pub fn segmented(
    ui: &mut Ui,
    options: &[(Option<Icon>, String)],
    chosen: usize,
    hint: &str,
) -> Option<usize> {
    segmented_sized(ui, options, chosen, hint, style::CONTROL_HEIGHT, style::TEXT_BODY)
}

/// `.seg.sm`: a `segmented` of `CONTROL_HEIGHT_SMALL` with 12 px labels.
pub fn segmented_small(
    ui: &mut Ui,
    options: &[(Option<Icon>, String)],
    chosen: usize,
    hint: &str,
) -> Option<usize> {
    segmented_sized(ui, options, chosen, hint, style::CONTROL_HEIGHT_SMALL, style::TEXT_CAPTION)
}

fn segmented_sized(
    ui: &mut Ui,
    options: &[(Option<Icon>, String)],
    chosen: usize,
    hint: &str,
    height: f32,
    size: f32,
) -> Option<usize> {
    let theme = theme::current(ui.ctx());
    let c = |hex: theme::Hex| hex.color32();
    let mut clicked = None;
    let mut rects = Vec::with_capacity(options.len());
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (index, (icon, label)) in options.iter().enumerate() {
            let on = index == chosen;
            let font = if on { style::strong(size) } else { FontId::new(size, style::medium()) };
            let galley = (!label.is_empty()).then(|| {
                WidgetText::from(label.as_str()).into_galley(
                    ui,
                    Some(TextWrapMode::Extend),
                    f32::INFINITY,
                    font,
                )
            });
            let width = match &galley {
                Some(galley) => {
                    let icon_width = if icon.is_some() { style::ICON_SIZE + style::BUTTON_GAP } else { 0.0 };
                    2.0 * style::BUTTON_PADDING + icon_width + galley.size().x
                }
                None => height,
            };
            let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
            response.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), on, label));
            let response = response.on_hover_text(hint);
            let hovered = response.hovered();
            let first = index == 0;
            let last = index + 1 == options.len();
            let outer = style::RADIUS_M;
            let radius = CornerRadius {
                nw: if first { outer } else { 0 },
                sw: if first { outer } else { 0 },
                ne: if last { outer } else { 0 },
                se: if last { outer } else { 0 },
            };
            let painter = ui.painter();
            if on || hovered {
                painter.rect_filled(rect, radius, c(if on { theme.selection } else { theme.hover }));
            }
            if on {
                let line =
                    Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 2.0), rect.right_bottom());
                painter.rect_filled(line, CornerRadius::ZERO, c(theme.accent));
            }
            let text = c(if on || hovered { theme.text_strong } else { theme.text });
            let mut text_left = rect.left() + style::BUTTON_PADDING;
            if let Some(icon) = icon {
                let icon_rect = match &galley {
                    Some(_) => Rect::from_min_size(
                        Pos2::new(
                            rect.left() + style::BUTTON_PADDING,
                            rect.center().y - style::ICON_SIZE / 2.0,
                        ),
                        Vec2::splat(style::ICON_SIZE),
                    ),
                    None => Rect::from_center_size(rect.center(), Vec2::splat(style::ICON_SIZE)),
                };
                icons::paint(painter, icon_rect, *icon, text);
                text_left = icon_rect.right() + style::BUTTON_GAP;
            }
            if let Some(galley) = galley {
                let top = rect.center().y - galley.size().y / 2.0;
                painter.galley(Pos2::new(text_left, top), galley, text);
            }
            focus_ring(ui, &response, -style::STROKE_FOCUS);
            if response.clicked() {
                clicked = Some(index);
            }
            rects.push(rect);
        }
    });
    let border = Stroke::new(style::STROKE_THIN, c(theme.border_strong));
    let painter = ui.painter();
    for rect in rects.iter().skip(1) {
        painter.vline(rect.left() + style::STROKE_THIN / 2.0, rect.y_range(), border);
    }
    if let (Some(first), Some(last)) = (rects.first(), rects.last()) {
        let outline = first.union(*last);
        painter.rect_stroke(outline, CornerRadius::same(style::RADIUS_M), border, StrokeKind::Inside);
    }
    clicked
}

/// The session's column switch, `.colsw` in the mockup: one frame of
/// `border_strong` around toggles that are on or off on their own, each
/// `(label, present, on, hint)`. One that is not present is struck out;
/// clicking it asks why. Returns the index clicked.
pub fn column_switch(ui: &mut Ui, items: &[(&str, bool, bool, String)]) -> Option<usize> {
    let theme = theme::current(ui.ctx());
    let c = |hex: theme::Hex| hex.color32();
    let galleys: Vec<_> = items
        .iter()
        .map(|(label, _, on, _)| {
            let font = if *on {
                style::strong(style::TEXT_CAPTION)
            } else {
                FontId::new(style::TEXT_CAPTION, style::medium())
            };
            WidgetText::from(*label).into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, font)
        })
        .collect();
    let widths: Vec<f32> =
        galleys.iter().map(|galley| galley.size().x + 2.0 * style::BUTTON_PADDING).collect();
    let (outline, _) =
        ui.allocate_exact_size(vec2(widths.iter().sum(), style::CONTROL_HEIGHT), Sense::hover());
    let border = Stroke::new(style::STROKE_THIN, c(theme.border_strong));
    let mut clicked = None;
    let mut left = outline.left();
    for (index, ((label, present, on, hint), galley)) in items.iter().zip(galleys).enumerate() {
        let rect = Rect::from_x_y_ranges(left..=left + widths[index], outline.y_range());
        left = rect.right();
        let response = ui.interact(rect, ui.make_persistent_id(("column-switch", index)), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::Button, *present, *on, *label));
        let response = response.on_hover_text(hint);
        let first = index == 0;
        let last = index + 1 == items.len();
        let outer = style::RADIUS_M;
        let radius = CornerRadius {
            nw: if first { outer } else { 0 },
            sw: if first { outer } else { 0 },
            ne: if last { outer } else { 0 },
            se: if last { outer } else { 0 },
        };
        let painter = ui.painter();
        let hovered = response.hovered();
        if *on || hovered {
            painter.rect_filled(rect, radius, c(if *on { theme.selection } else { theme.hover }));
        }
        if *on {
            let line = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 2.0), rect.right_bottom());
            painter.rect_filled(line, CornerRadius::ZERO, c(theme.accent));
        }
        let text = c(match (*present, *on || hovered) {
            (false, _) => theme.text_weak,
            (true, true) => theme.text_strong,
            (true, false) => theme.text,
        });
        let at = rect.center() - galley.size() / 2.0;
        let width = galley.size().x;
        painter.galley(at, galley, text);
        if !*present {
            let y = rect.center().y;
            painter.hline(at.x..=at.x + width, y, Stroke::new(style::STROKE_THIN, text));
        }
        if !first {
            painter.vline(rect.left() + style::STROKE_THIN / 2.0, rect.y_range(), border);
        }
        focus_ring(ui, &response, -style::STROKE_FOCUS);
        if response.clicked() {
            clicked = Some(index);
        }
    }
    ui.painter().rect_stroke(outline, CornerRadius::same(style::RADIUS_M), border, StrokeKind::Inside);
    clicked
}

/// One line text field with the outline of 5.6: `border_strong` at rest,
/// `accent` while editing, `danger` when `error` is set, dashed when
/// disabled. The error message goes under the field. The field keeps its
/// id with or without the message, so typing that clears the error does
/// not take the focus away.
pub fn field(ui: &mut Ui, edit: TextEdit<'_>, error: Option<&str>) -> Response {
    let edit = edit.id(ui.next_auto_id().with("field"));
    let Some(error) = error else {
        return field_box(ui, edit, false, Margin::symmetric(style::SPACE_2 as i8, 0));
    };
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = style::SPACE_1;
        let response = field_box(ui, edit, true, Margin::symmetric(style::SPACE_2 as i8, 0));
        field_error(ui, error);
        response
    })
    .inner
}

/// `textarea.field`: a multiline `field` at least `height` tall, with the
/// 6 px top and bottom margin of the mockup.
pub fn text_area(ui: &mut Ui, edit: TextEdit<'_>, height: f32) -> Response {
    let edit = edit.id(ui.next_auto_id().with("field"));
    field_box_sized(ui, edit, false, Margin::symmetric(style::SPACE_2 as i8, 6), height)
}

/// A 24 px field with 12 px text and a fixed `width`, as the color
/// picker's `.cp-fields`.
pub fn small_field(ui: &mut Ui, edit: TextEdit<'_>, width: f32) -> Response {
    let edit = edit.id(ui.next_auto_id().with("field")).desired_width(width);
    field_box_sized(ui, edit, false, Margin::symmetric(6, 0), style::CONTROL_HEIGHT_SMALL)
}

/// A `field` of a form grid, whose error takes a row of its own
/// (`field_error`), so the label stays level with the field.
pub fn form_field(ui: &mut Ui, edit: TextEdit<'_>, invalid: bool) -> Response {
    let edit = edit.id(ui.next_auto_id().with("field"));
    field_box(ui, edit, invalid, Margin::symmetric(style::SPACE_2 as i8, 0))
}

/// `.err`: the 12 px `danger` message under a field.
pub fn field_error(ui: &mut Ui, error: &str) {
    let color = theme::current(ui.ctx()).danger.color32();
    ui.label(egui::RichText::new(error).size(style::TEXT_CAPTION).color(color));
}

/// What a `browse` button asks the system window for. The extensions,
/// without the dot, are the files offered; none offers every file.
#[derive(Debug, Clone, Copy)]
pub enum PathPick {
    File(&'static [&'static str]),
    /// A file to write, suggested under the name the field holds.
    Save(&'static [&'static str]),
    Folder,
}

/// A system window of a `browse` button: `None` while it is open, then
/// the path chosen, or `None` again when it was cancelled.
type Picked = Arc<Mutex<Option<Option<PathBuf>>>>;

/// The system window a `browse` button opened and the last pass that drew
/// the button.
#[derive(Clone)]
struct Pending {
    window: Picked,
    drawn: u64,
}

/// `button`, which opens the system window for `pick` where `current`
/// points, on `runtime` so the frame does not wait; the path chosen, on
/// the frame it arrives. `id` keeps the windows of several buttons apart.
/// The system window is not modal: a pass that does not draw the button
/// means its field closed, and the answer is dropped so it cannot land in
/// another field that reuses `id`.
pub fn browse(
    ui: &mut Ui,
    button: Button,
    runtime: &Handle,
    id: &str,
    pick: PathPick,
    current: &str,
) -> Option<PathBuf> {
    let id = egui::Id::unique(("browse", id));
    let pass = ui.ctx().cumulative_pass_nr();
    let pending: Option<Pending> = ui.data_mut(|data| {
        let pending = data.get_temp(id);
        data.remove::<Pending>(id);
        pending
    });
    let window = pending.filter(|pending| pending.drawn + 1 >= pass).map(|pending| pending.window);
    let open = window.as_ref().is_some_and(|window| window.lock().expect("browse lock poisoned").is_none());
    let mut picked = None;
    if let Some(window) = window {
        if open {
            ui.data_mut(|data| data.insert_temp(id, Pending { window, drawn: pass }));
        } else {
            picked = window.lock().expect("browse lock poisoned").take().flatten();
        }
    }
    if ui.add_enabled(!open, button).clicked() {
        let window = Picked::default();
        ui.data_mut(|data| data.insert_temp(id, Pending { window: Arc::clone(&window), drawn: pass }));
        let dialog = system_dialog(pick, current);
        let ctx = ui.ctx().clone();
        runtime.spawn(async move {
            let chosen = match pick {
                PathPick::File(_) => dialog.pick_file().await,
                PathPick::Save(_) => dialog.save_file().await,
                PathPick::Folder => dialog.pick_folder().await,
            };
            *window.lock().expect("browse lock poisoned") =
                Some(chosen.map(|file| file.path().to_path_buf()));
            ctx.request_repaint();
        });
    }
    picked
}

/// The window of `browse`, in the folder of `current` and, to save,
/// suggesting its name.
fn system_dialog(pick: PathPick, current: &str) -> rfd::AsyncFileDialog {
    let title = match pick {
        PathPick::File(_) => crate::i18n::t!("browse-file-title"),
        PathPick::Save(_) => crate::i18n::t!("browse-save-title"),
        PathPick::Folder => crate::i18n::t!("browse-folder-title"),
    };
    let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
    let path = crate::catalog::expand_home(current);
    let folder = if path.is_dir() { Some(path.as_path()) } else { path.parent() };
    if let Some(folder) = folder.filter(|folder| !current.trim().is_empty() && folder.is_dir()) {
        dialog = dialog.set_directory(folder);
    }
    match pick {
        PathPick::File(extensions) | PathPick::Save(extensions) if !extensions.is_empty() => {
            dialog = dialog.add_filter(extensions.join(", ").to_uppercase(), extensions);
        }
        _ => {}
    }
    if let PathPick::Save(_) = pick
        && let Some(name) = path.file_name()
    {
        dialog = dialog.set_file_name(name.to_string_lossy());
    }
    dialog
}

/// A one line `form_field` for a path with "Procurar…" after it: the path
/// chosen in the system window replaces the text and marks the field
/// changed; cancelling leaves it. Typing or pasting a path still works.
pub fn path_field(
    ui: &mut Ui,
    runtime: &Handle,
    id: &str,
    path: &mut String,
    pick: PathPick,
    hint: Option<&str>,
    invalid: bool,
) -> Response {
    ui.horizontal(|ui| {
        let button = button(crate::i18n::t!("browse")).icon(Icon::FolderOpen);
        let room = ui.available_width() - button.width(ui) - ui.spacing().item_spacing.x;
        let mut edit =
            TextEdit::singleline(path).font(style::monospace(style::TEXT_BODY)).desired_width(room.max(0.0));
        if let Some(hint) = hint {
            edit = edit.hint_text(egui::RichText::new(hint).font(style::monospace(style::TEXT_BODY)));
        }
        let mut response = form_field(ui, edit, invalid);
        if let Some(picked) = browse(ui, button, runtime, id, pick, path) {
            *path = picked.display().to_string();
            response.mark_changed();
        }
        response
    })
    .inner
}

/// A search field: a magnifier on the left and `key`, the shortcut that
/// focuses it, on the right; `clear` sits left of the key while there is
/// text. Returns the field and whether `clear` was clicked.
pub fn search_field(
    ui: &mut Ui,
    edit: TextEdit<'_>,
    key: &str,
    clear: &str,
    has_text: bool,
) -> (Response, bool) {
    let theme = theme::current(ui.ctx());
    let key_width = key_size(ui, key).x;
    let right = SEARCH_KEY_INSET
        + key_width
        + style::SPACE_1
        + if has_text { style::CONTROL_HEIGHT_SMALL } else { 0.0 };
    let margin = Margin { left: SEARCH_TEXT_INSET as i8, right: right as i8, top: 0, bottom: 0 };
    let response = field_box(ui, edit, false, margin);
    let rect = response.rect;
    let y = rect.center().y;
    let lens = Rect::from_center_size(
        Pos2::new(rect.left() + style::SPACE_2 + style::ICON_SIZE_SMALL / 2.0, y),
        Vec2::splat(style::ICON_SIZE_SMALL),
    );
    icons::paint(ui.painter(), lens, Icon::Search, theme.text_weak.color32());
    let key_rect = Rect::from_min_size(
        Pos2::new(rect.right() - SEARCH_KEY_INSET - key_width, y - KEY_HEIGHT / 2.0),
        vec2(key_width, KEY_HEIGHT),
    );
    paint_key(ui, key_rect, key);
    if !has_text {
        return (response, false);
    }
    let size = style::CONTROL_HEIGHT_SMALL;
    let button = Rect::from_center_size(
        Pos2::new(key_rect.left() - style::SPACE_1 - size / 2.0, y),
        Vec2::splat(size),
    );
    let cleared = ui.interact(button, response.id.with("clear"), Sense::click());
    let color = if cleared.hovered() {
        ui.painter().rect_filled(button, CornerRadius::same(style::RADIUS_M), theme.hover.color32());
        theme.text_strong
    } else {
        theme.text_weak
    };
    icons::paint(ui.painter(), button.shrink(5.0), Icon::X, color.color32());
    let clicked = cleared.on_hover_text(clear).clicked();
    (response, clicked)
}

/// Space left of the search text, for the magnifier.
const SEARCH_TEXT_INSET: f32 = 30.0;
const SEARCH_KEY_INSET: f32 = 6.0;
pub const KEY_HEIGHT: f32 = 16.0;

pub fn key_size(ui: &Ui, key: &str) -> Vec2 {
    let galley =
        ui.painter().layout_no_wrap(key.to_string(), style::monospace(style::TEXT_CAPTION), Color32::WHITE);
    vec2(galley.size().x + 2.0 * KEY_PADDING, KEY_HEIGHT)
}

const KEY_PADDING: f32 = 6.0;

/// A key cap, as the `kbd` of the mockup.
pub fn paint_key(ui: &Ui, rect: Rect, key: &str) {
    let theme = theme::current(ui.ctx());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(style::RADIUS_M),
        theme.panel.color32(),
        Stroke::new(style::STROKE_THIN, theme.border_strong.color32()),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        key,
        style::monospace(style::TEXT_CAPTION),
        theme.text.color32(),
    );
}

fn field_box(ui: &mut Ui, edit: TextEdit<'_>, invalid: bool, margin: Margin) -> Response {
    field_box_sized(ui, edit, invalid, margin, style::CONTROL_HEIGHT)
}

fn field_box_sized(ui: &mut Ui, edit: TextEdit<'_>, invalid: bool, margin: Margin, height: f32) -> Response {
    // A taller field is a text area, whose text starts at the top.
    let align = if height > style::CONTROL_HEIGHT { Align2::LEFT_TOP } else { Align2::LEFT_CENTER };
    let theme = theme::current(ui.ctx());
    let enabled = ui.is_enabled();
    let background = ui.painter().add(Shape::Noop);
    let text_color = if enabled { theme.text_strong } else { theme.text_weak };
    let response = ui.add(
        edit.frame(Frame::NONE.inner_margin(margin))
            .min_size(vec2(0.0, height))
            .align(align)
            .text_color(text_color.color32()),
    );
    let rect = response.rect;
    let radius = CornerRadius::same(style::RADIUS_M);
    let fill = if enabled { theme.background.color32() } else { Color32::TRANSPARENT };
    ui.painter().set(background, Shape::rect_filled(rect, radius, fill));
    let outline = if invalid { theme.danger } else { theme.border_strong };
    let outline = Stroke::new(style::STROKE_THIN, outline.color32());
    if !enabled {
        dashed_outline(ui, rect, outline);
    } else if response.has_focus() {
        // A field in error keeps its `danger` color while it is being fixed.
        let ring = if invalid { theme.danger } else { theme.accent };
        let ring = Stroke::new(style::STROKE_FOCUS, ring.color32());
        // The 2 point ring straddles the edge, as `outline-offset: -1px`.
        ui.painter().rect_stroke(rect.expand(1.0), radius, ring, StrokeKind::Inside);
    } else {
        ui.painter().rect_stroke(rect, radius, outline, StrokeKind::Inside);
    }
    response
}

/// What a tab of the session bar shows before its title.
pub enum TabMark {
    Icon(Icon),
    /// The connection state dot, in the color of the state.
    Dot(Color32),
    /// The 12 point alert of a connection that did not open.
    Alert(Color32),
}

/// A tab of the session bar (36 points), as `.tab` of the mockup: the
/// `Ctrl+number` badge while `number` is set, the mark, the title cut at
/// 240 points and the close button when `close` names it.
pub struct BarTab<'a> {
    pub title: &'a str,
    pub active: bool,
    pub mark: TabMark,
    pub number: Option<usize>,
    pub close: Option<&'a str>,
    /// The tab can be held and dragged: to another place in the bar or
    /// out into a window of its own.
    pub drag: bool,
}

pub struct BarTabResponse {
    pub response: Response,
    /// The close button or the middle button was clicked.
    pub close: bool,
}

pub fn bar_tab(ui: &mut Ui, tab: BarTab<'_>) -> BarTabResponse {
    let theme = theme::current(ui.ctx());
    let c = |hex: theme::Hex| hex.color32();
    let font =
        if tab.active { style::strong(style::TEXT_BODY) } else { style::proportional(style::TEXT_BODY) };
    let number = tab.number.map(|number| {
        let font = FontId::monospace(style::TEXT_CAPTION);
        ui.painter().layout_no_wrap(number.to_string(), font, c(theme.text_strong))
    });
    let number_width =
        number.as_ref().map(|galley| (galley.size().x + 2.0 * BADGE_PADDING).max(style::TAB_NUMBER));
    let mark_width = match tab.mark {
        TabMark::Icon(_) => style::ICON_SIZE_SMALL,
        TabMark::Dot(_) => style::STATE_DOT,
        TabMark::Alert(_) => 12.0,
    };
    // Without the close button the text keeps the left padding on its right.
    let fixed = style::SPACE_3
        + number_width.map_or(0.0, |width| width + style::SPACE_2)
        + mark_width
        + style::SPACE_2
        + tab.close.map_or(style::SPACE_3, |_| style::SPACE_2 + style::TAB_CLOSE + style::SPACE_1);
    let galley = WidgetText::from(tab.title).into_galley(
        ui,
        Some(TextWrapMode::Truncate),
        style::TAB_MAX_WIDTH - fixed,
        font,
    );
    let height = ui.available_height().max(style::TAB_BAR_HEIGHT);
    let size = vec2(fixed + galley.size().x, height);
    let sense = if tab.drag { Sense::click_and_drag() } else { Sense::click() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| WidgetInfo::selected(Role::Tab, ui.is_enabled(), tab.active, tab.title));
    let close_rect = Rect::from_center_size(
        Pos2::new(rect.right() - style::SPACE_1 - style::TAB_CLOSE / 2.0, rect.center().y),
        Vec2::splat(style::TAB_CLOSE),
    );
    let close_button = tab
        .close
        .map(|hint| ui.interact(close_rect, response.id.with("close"), Sense::click()).on_hover_text(hint));
    let hovered = response.hovered() || close_button.as_ref().is_some_and(Response::hovered);
    let fill = if tab.active {
        c(theme.background)
    } else if hovered {
        c(theme.hover)
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, fill);
    painter.vline(rect.right() - 0.5, rect.y_range(), Stroke::new(style::STROKE_THIN, c(theme.border)));
    if tab.active {
        let top = Rect::from_min_size(rect.min, vec2(rect.width(), style::STROKE_FOCUS));
        painter.rect_filled(top, CornerRadius::ZERO, c(theme.accent));
    }
    high_contrast_outline(ui, &theme, rect, tab.active);

    let color = if tab.active || hovered { theme.text_strong } else { theme.text_weak };
    let mut x = rect.left() + style::SPACE_3;
    if let (Some(galley), Some(width)) = (number, number_width) {
        let badge = Rect::from_min_size(
            Pos2::new(x, rect.center().y - style::TAB_NUMBER / 2.0),
            vec2(width, style::TAB_NUMBER),
        );
        let outline = Stroke::new(style::STROKE_THIN, c(theme.border_strong));
        painter.rect_stroke(badge, CornerRadius::same(style::RADIUS_S), outline, StrokeKind::Inside);
        painter.galley(badge.center() - galley.size() / 2.0, galley, c(theme.text_strong));
        x += width + style::SPACE_2;
    }
    let mark = Rect::from_min_size(Pos2::new(x, rect.center().y - mark_width / 2.0), Vec2::splat(mark_width));
    match tab.mark {
        TabMark::Icon(icon) => icons::paint(painter, mark, icon, c(color)),
        TabMark::Dot(dot) => {
            painter.circle_filled(mark.center(), style::STATE_DOT / 2.0, dot);
        }
        TabMark::Alert(color) => icons::paint(painter, mark, Icon::Alert, color),
    }
    x += mark_width + style::SPACE_2;
    painter.galley(Pos2::new(x, rect.center().y - galley.size().y / 2.0), galley, c(color));
    let mut close = response.middle_clicked();
    if let Some(button) = close_button {
        let over = button.hovered();
        if over {
            painter.rect_filled(close_rect, CornerRadius::same(style::RADIUS_M), c(theme.raised));
        }
        let icon = Rect::from_center_size(close_rect.center(), Vec2::splat(style::TAB_CLOSE_ICON));
        icons::paint(painter, icon, Icon::X, c(if over { theme.text_strong } else { theme.text_weak }));
        close |= button.clicked();
    }
    focus_ring(ui, &response, -style::STROKE_FOCUS);
    BarTabResponse { response, close }
}

/// Padding on each side of the `Ctrl+number` digit.
const BADGE_PADDING: f32 = 3.0;

/// What the user did with the notice of the status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeClick {
    Action,
    Close,
}

/// The notice of the status bar, as `.toast` of the mockup: a strip in the
/// color of the kind on the left, its icon, the text cut to the width and
/// the action at the right end. An error has a close button and the
/// `danger_bg` fill.
pub fn notice(
    ui: &mut Ui,
    kind: crate::notices::Kind,
    text: &str,
    action: Option<&str>,
    close_hint: &str,
) -> Option<NoticeClick> {
    use crate::notices::Kind as K;
    let theme = theme::current(ui.ctx());
    let c = |hex: theme::Hex| hex.color32();
    let (accent, icon) = match kind {
        K::Info => (theme.info, Icon::Info),
        K::Ok => (theme.ok, Icon::Check),
        K::Warn => (theme.warn, Icon::Alert),
        K::Error => (theme.danger, Icon::Alert),
    };
    let fill = if kind == K::Error { theme.danger_bg } else { theme.surface };
    let caption = style::proportional(style::TEXT_CAPTION);
    let natural_width = |label: &str, font: FontId| {
        WidgetText::from(label).into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, font).size().x
    };
    let text_width = natural_width(text, caption.clone());
    let action_width = action.map(|label| {
        2.0 * style::SPACE_2 + natural_width(label, FontId::new(style::TEXT_CAPTION, style::medium()))
    });
    let close_width = (kind == K::Error).then_some(style::STATUS_BUTTON_HEIGHT);
    let width = notice_width(ui.available_width(), text_width, action_width, close_width);
    let size = vec2(width, style::NOTICE_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, c(fill));
    let strip = Rect::from_min_size(rect.min, vec2(style::STROKE_FOCUS, rect.height()));
    ui.painter().rect_filled(strip, CornerRadius::ZERO, c(accent));
    let inner = Rect::from_min_max(
        Pos2::new(rect.left() + style::SPACE_2, rect.top()),
        Pos2::new(rect.right() - 2.0, rect.bottom()),
    );
    let mut clicked = None;
    let mut content = ui.new_child(
        egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    content.spacing_mut().item_spacing.x = style::NOTICE_GAP;
    if kind == K::Error {
        let close = Button {
            kind: Kind::Ghost,
            text: None,
            icon: Some(Icon::X),
            on: false,
            small: true,
            height: None,
        }
        .status_bar();
        let response = content.add(close);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, close_hint));
        if response.on_hover_text(close_hint).clicked() {
            clicked = Some(NoticeClick::Close);
        }
    }
    if let Some(label) = action
        && content.add(ghost(label).status_bar()).clicked()
    {
        clicked = Some(NoticeClick::Action);
    }
    content.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(style::ICON_SIZE_SMALL), Sense::hover());
        icons::paint(ui.painter(), icon_rect, icon, c(accent));
        let galley = WidgetText::from(text).into_galley(
            ui,
            Some(TextWrapMode::Truncate),
            ui.available_width(),
            caption,
        );
        let (text_rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
        let elided = galley.elided;
        ui.painter().galley(text_rect.min, galley, c(theme.text_strong));
        if elided {
            response.on_hover_text(text);
        }
    });
    clicked
}

/// The notice hugs its content, as `.toast` does in the mockup: the action
/// sits right after the text, and only a text too long for the bar is cut.
fn notice_width(available: f32, text: f32, action: Option<f32>, close: Option<f32>) -> f32 {
    let buttons: f32 = [action, close].into_iter().flatten().map(|width| style::NOTICE_GAP + width).sum();
    let content = style::SPACE_2 + style::ICON_SIZE_SMALL + style::NOTICE_GAP + text + buttons + 2.0;
    content.ceil().min(available)
}

/// The high contrast theme outlines tabs and sidebar items, and the
/// selected one with a 2 point `accent` line inside.
pub fn high_contrast_outline(ui: &Ui, theme: &AppTheme, rect: Rect, selected: bool) {
    if !theme.is_high_contrast() {
        return;
    }
    let radius = CornerRadius::same(style::RADIUS_M);
    let stroke = if selected {
        Stroke::new(style::STROKE_FOCUS, theme.accent.color32())
    } else {
        Stroke::new(style::STROKE_THIN, theme.border.color32())
    };
    ui.painter().rect_stroke(rect, radius, stroke, StrokeKind::Inside);
}

/// The keyboard focus ring: 2 points of `accent` drawn `offset` points
/// outside the widget (inside when negative); 3 points, 2 away, in the
/// high contrast theme.
pub fn focus_ring(ui: &Ui, response: &Response, offset: f32) {
    if !response.has_focus() {
        return;
    }
    let theme = theme::current(ui.ctx());
    let (width, offset) = if theme.is_high_contrast() {
        let offset = if offset >= 0.0 { style::FOCUS_OFFSET_STRONG } else { offset };
        (style::STROKE_FOCUS_STRONG, offset)
    } else {
        (style::STROKE_FOCUS, offset)
    };
    let stroke = Stroke::new(width, theme.accent.color32());
    let radius = CornerRadius::same(style::RADIUS_M);
    if offset >= 0.0 {
        ui.painter().rect_stroke(response.rect.expand(offset), radius, stroke, StrokeKind::Outside);
    } else {
        ui.painter().rect_stroke(response.rect, radius, stroke, StrokeKind::Inside);
    }
}

/// The outline of a disabled control: dashed, so the control keeps its
/// contrast instead of fading.
fn dashed_outline(ui: &Ui, rect: Rect, stroke: Stroke) {
    if stroke.color == Color32::TRANSPARENT {
        return;
    }
    let mut points = icons::rounded_rect(rect.shrink(stroke.width / 2.0), f32::from(style::RADIUS_M));
    points.push(points[0]);
    ui.painter().extend(Shape::dashed_line(&points, stroke, DASH, DASH));
}

/// The swatch of "no group": a dashed square in place of a color.
pub fn dashed_swatch(painter: &egui::Painter, rect: Rect, color: Color32) {
    let stroke = Stroke::new(style::STROKE_THIN, color);
    let mut points = icons::rounded_rect(rect.shrink(stroke.width / 2.0), f32::from(style::RADIUS_S));
    points.push(points[0]);
    painter.extend(Shape::dashed_line(&points, stroke, SWATCH_DASH, SWATCH_DASH));
}

const SWATCH_DASH: f32 = 2.0;

/// A modal window over the `scrim` veil of the theme.
/// The 44 px title row of a dialog, `.dh` in the mockup: icon, title, an
/// optional weak subtitle and, with `close`, the X on the right. Returns
/// whether the X was clicked.
pub fn dialog_header(ui: &mut Ui, icon: Icon, title: &str, subtitle: Option<&str>, close: bool) -> bool {
    dialog_header_colored(ui, icon, None, title, subtitle, close)
}

/// `dialog_header` with the icon in `icon_color`, as the danger alert of a
/// changed host key.
pub fn dialog_header_colored(
    ui: &mut Ui,
    icon: Icon,
    icon_color: Option<Color32>,
    title: &str,
    subtitle: Option<&str>,
    close: bool,
) -> bool {
    let theme = theme::current(ui.ctx());
    let width = ui.max_rect().width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 44.0), Sense::hover());
    let painter = ui.painter();
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(style::STROKE_THIN, theme.border.color32()),
    );
    let icon_rect = Rect::from_min_size(
        Pos2::new(rect.left() + style::SPACE_4, rect.center().y - style::ICON_SIZE / 2.0),
        Vec2::splat(style::ICON_SIZE),
    );
    icons::paint(painter, icon_rect, icon, icon_color.unwrap_or(theme.text_weak.color32()));
    let title_galley = painter.layout_no_wrap(
        title.to_string(),
        style::strong(style::TEXT_EMPHASIS),
        theme.text_strong.color32(),
    );
    let title_pos =
        Pos2::new(icon_rect.right() + style::SPACE_2, rect.center().y - title_galley.size().y / 2.0);
    let title_width = title_galley.size().x;
    painter.galley(title_pos, title_galley, Color32::PLACEHOLDER);
    if let Some(subtitle) = subtitle {
        painter.text(
            Pos2::new(title_pos.x + title_width + style::SPACE_2, rect.center().y),
            egui::Align2::LEFT_CENTER,
            subtitle,
            FontId::proportional(style::TEXT_EMPHASIS),
            theme.text_weak.color32(),
        );
    }
    if !close {
        return false;
    }
    let button = Rect::from_center_size(
        Pos2::new(rect.right() - style::SPACE_2 - style::CONTROL_HEIGHT_SMALL / 2.0, rect.center().y),
        Vec2::splat(style::CONTROL_HEIGHT_SMALL),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button));
    icon_button(&mut child, Icon::X, crate::i18n::t!("editor-close")).clicked()
}

/// A `.dialog` of the mockup: `modal` with the surface, the strong border
/// and the window radius, `width` wide with the border inside, as
/// `box-sizing: border-box`, and with no inner margin, so the header,
/// `dialog_body` and `dialog_footer` reach the edges. The height follows
/// the content.
pub fn dialog<R>(
    ctx: &egui::Context,
    id: egui::Id,
    width: f32,
    content: impl FnOnce(&mut Ui) -> R,
) -> egui::ModalResponse<R> {
    dialog_window(ctx, id, width, None, content)
}

/// `.dialog.wide`: a `dialog` of fixed `size`, as the settings and the
/// connection editor; the height gives way to `max-height: 88vh` in a low
/// window. The content gets the inner height and never widens the window.
pub fn dialog_fixed<R>(
    ctx: &egui::Context,
    id: egui::Id,
    size: Vec2,
    content: impl FnOnce(&mut Ui) -> R,
) -> egui::ModalResponse<R> {
    let height = size.y.min(ctx.content_rect().height() * DIALOG_MAX_HEIGHT);
    dialog_window(ctx, id, size.x, Some(height), content)
}

/// Share of the window height a dialog may take, `max-height: 88vh`.
const DIALOG_MAX_HEIGHT: f32 = 0.88;

/// The window of `dialog` and `dialog_fixed`. The content is laid out in
/// exactly the inner width and clipped to it, so a long line never widens
/// the window. In an app window narrower than the dialog it sits at the
/// left edge and only its right side is cut, as the mockup's centered
/// layer does, so the title and the first controls stay reachable.
fn dialog_window<R>(
    ctx: &egui::Context,
    id: egui::Id,
    width: f32,
    height: Option<f32>,
    content: impl FnOnce(&mut Ui) -> R,
) -> egui::ModalResponse<R> {
    let theme = theme::current(ctx);
    let frame = Frame::new()
        .fill(theme.surface.color32())
        .stroke(Stroke::new(style::STROKE_THIN, theme.border_strong.color32()))
        .corner_radius(egui::CornerRadius::same(style::RADIUS_L));
    let border = 2.0 * style::STROKE_THIN;
    let inner_width = width - border;
    let anchor = if ctx.content_rect().width() < width { Align2::LEFT_CENTER } else { Align2::CENTER_CENTER };
    let area = egui::Modal::default_area(id).anchor(anchor, Vec2::ZERO);
    modal(ctx, id).area(area).frame(frame).show(ctx, |ui| {
        let top = ui.cursor().min;
        let bottom = height.map_or(f32::INFINITY, |height| top.y + height - border);
        let rect = Rect::from_min_max(top, Pos2::new(top.x + inner_width, bottom));
        let mut child = ui.new_child(
            egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        child.set_width(inner_width);
        if let Some(height) = height {
            child.set_height(height - border);
        }
        child.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let inner = content(&mut child);
        let used = height.map_or(child.min_rect().height(), |height| height - border);
        ui.allocate_exact_size(vec2(inner_width, used), Sense::hover());
        inner
    })
}

/// `.db`: 16 px above and below, 24 px at the sides, 12 px between blocks.
pub fn dialog_body<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::NONE
        .inner_margin(egui::Margin::symmetric(style::SPACE_6 as i8, style::SPACE_4 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(style::SPACE_2, style::SPACE_3);
            content(ui)
        })
        .inner
}

/// `.df`: the 48 px button row under a line. `left` holds what sits on
/// the left, as Copy details; `right` the buttons pushed to the right.
/// Both are laid out left to right, so Tab follows the reading order
/// (the right group is measured first in an invisible pass).
pub fn dialog_footer<R>(ui: &mut Ui, left: impl FnOnce(&mut Ui), mut right: impl FnMut(&mut Ui) -> R) -> R {
    let theme = theme::current(ui.ctx());
    let width = ui.max_rect().width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 48.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.top() + 0.5,
        Stroke::new(style::STROKE_THIN, theme.border.color32()),
    );
    let inner = rect.shrink2(vec2(style::SPACE_4, style::SPACE_2));
    let row = |ui: &mut Ui, rect: Rect| {
        let mut child = ui.new_child(
            egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        child.spacing_mut().item_spacing.x = style::SPACE_2;
        child
    };
    left(&mut row(ui, inner));
    let mut sizing = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center))
            .sizing_pass()
            .invisible(),
    );
    sizing.spacing_mut().item_spacing.x = style::SPACE_2;
    right(&mut sizing);
    let used = sizing.min_rect().width();
    let start = Rect::from_min_max(Pos2::new(inner.right() - used, inner.top()), inner.max);
    right(&mut row(ui, start))
}

/// A second row of `dialog_footer`, under the first and without its line,
/// for the button that wraps in a narrow dialog.
pub fn dialog_footer_row<R>(ui: &mut Ui, mut right: impl FnMut(&mut Ui) -> R) -> R {
    let width = ui.max_rect().width();
    let (rect, _) =
        ui.allocate_exact_size(vec2(width, style::CONTROL_HEIGHT + style::SPACE_2), Sense::hover());
    let inner = Rect::from_min_max(
        rect.min + vec2(style::SPACE_4, 0.0),
        rect.max - vec2(style::SPACE_4, style::SPACE_2),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    right(&mut child)
}

/// `.note-box` with an icon: 12 px text on the panel color, as the team
/// notes of the editor.
pub fn note_box(ui: &mut Ui, icon: Icon, text: &str) {
    let theme = theme::current(ui.ctx());
    Frame::new()
        .fill(theme.panel.color32())
        .stroke(Stroke::new(style::STROKE_THIN, theme.border.color32()))
        .corner_radius(egui::CornerRadius::same(style::RADIUS_M))
        .inner_margin(egui::Margin::symmetric(style::SPACE_3 as i8, style::SPACE_2 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = style::SPACE_2;
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(style::ICON_SIZE_SMALL), Sense::hover());
                icons::paint(ui.painter(), rect, icon, theme.text.color32());
                let text = egui::RichText::new(text).size(style::TEXT_CAPTION).color(theme.text.color32());
                ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Wrap));
            });
        });
}

/// `.fp`: a fingerprint in mono on the page color, wrapped anywhere.
pub fn fingerprint_box(ui: &mut Ui, fingerprint: &str) {
    let theme = theme::current(ui.ctx());
    Frame::new()
        .fill(theme.background.color32())
        .stroke(Stroke::new(style::STROKE_THIN, theme.border.color32()))
        .corner_radius(egui::CornerRadius::same(style::RADIUS_M))
        .inner_margin(egui::Margin::symmetric(style::SPACE_3 as i8, style::SPACE_2 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let text = egui::RichText::new(fingerprint)
                .font(FontId::monospace(style::TEXT_MONO))
                .color(theme.text_strong.color32());
            ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Wrap));
        });
}

/// `.pane-note`: a weak 12 px line.
pub fn note(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(style::TEXT_CAPTION).weak());
}

/// `.danger-box`: the alert icon and the text on `danger_bg` with a
/// `danger` border; `bold` opens the text in strong weight and `mono`, an
/// address, follows it in the mono font.
pub fn danger_box(ui: &mut Ui, bold: &str, mono: &str, text: &str) {
    let theme = theme::current(ui.ctx());
    Frame::new()
        .fill(theme.danger_bg.color32())
        .stroke(Stroke::new(style::STROKE_THIN, theme.danger.color32()))
        .corner_radius(egui::CornerRadius::same(style::RADIUS_M))
        .inner_margin(egui::Margin::symmetric(style::SPACE_3 as i8, style::SPACE_2 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = style::SPACE_2;
                let (icon, _) = ui.allocate_exact_size(Vec2::splat(style::ICON_SIZE_SMALL), Sense::hover());
                icons::paint(
                    ui.painter(),
                    icon.translate(vec2(0.0, 1.0)),
                    Icon::Alert,
                    theme.danger.color32(),
                );
                let mut job = egui::text::LayoutJob::default();
                let color = theme.text_strong.color32();
                job.append(bold, 0.0, egui::TextFormat::simple(style::strong(style::TEXT_CAPTION), color));
                job.append(mono, 0.0, egui::TextFormat::simple(style::monospace(style::TEXT_CAPTION), color));
                job.append(
                    text,
                    0.0,
                    egui::TextFormat::simple(FontId::proportional(style::TEXT_CAPTION), color),
                );
                job.wrap.max_width = ui.available_width();
                ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Wrap));
            });
        });
}

/// The section column of `.settings` in the mockup, filling `rect`: the
/// panel color, a line on the right and one `.nav-item` of 28 px per label,
/// the chosen one on `selection` in weight 600. Returns the index clicked.
pub fn side_nav(ui: &mut Ui, rect: Rect, labels: &[String], chosen: usize) -> Option<usize> {
    let theme = theme::current(ui.ctx());
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        CornerRadius { sw: style::RADIUS_L, ..CornerRadius::ZERO },
        theme.panel.color32(),
    );
    painter.vline(
        rect.right() - style::STROKE_THIN / 2.0,
        rect.y_range(),
        Stroke::new(style::STROKE_THIN, theme.border.color32()),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink(style::SPACE_2))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.spacing_mut().item_spacing.y = style::STROKE_THIN;
    let mut clicked = None;
    for (index, label) in labels.iter().enumerate() {
        let on = index == chosen;
        let width = rect.width() - 2.0 * style::SPACE_2;
        let (item, response) = child.allocate_exact_size(vec2(width, style::ROW_HEIGHT), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, label));
        let hovered = response.hovered();
        if on || hovered {
            let fill = if on { theme.selection } else { theme.hover };
            child.painter().rect_filled(item, CornerRadius::same(style::RADIUS_M), fill.color32());
        }
        high_contrast_outline(&child, &theme, item, on);
        let font = if on { style::strong(style::TEXT_BODY) } else { FontId::proportional(style::TEXT_BODY) };
        let color = if on || hovered { theme.text_strong } else { theme.text };
        child.painter().text(
            item.left_center() + vec2(style::SPACE_2, 0.0),
            Align2::LEFT_CENTER,
            label,
            font,
            color.color32(),
        );
        focus_ring(&child, &response, -style::STROKE_FOCUS);
        if response.clicked() {
            clicked = Some(index);
        }
    }
    clicked
}

/// `.form`: labels in a 136 px column, controls after a 12 px gap, rows
/// 8 px apart.
pub fn form_grid<R>(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    content: impl FnOnce(&mut Ui) -> R,
) -> R {
    egui::Grid::new(id)
        .num_columns(2)
        .min_col_width(style::FORM_LABEL)
        .min_row_height(0.0)
        .max_col_width(f32::INFINITY)
        .spacing(vec2(style::SPACE_3, style::SPACE_2))
        .show(ui, content)
        .inner
}

/// A label of `form_grid`, level with a 28 px control.
pub fn form_label(ui: &mut Ui, text: &str) {
    ui.allocate_ui_with_layout(
        vec2(style::FORM_LABEL, style::CONTROL_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| ui.label(egui::RichText::new(text).color(theme::current(ui.ctx()).text.color32())),
    );
}

/// `.form .hint`: a 12 px weak line under the control of the row above,
/// 4 px closer to it than a row, as its `margin-top: -4px`.
pub fn form_hint(ui: &mut Ui, text: &str) {
    ui.label("");
    let color = theme::current(ui.ctx()).text_weak.color32();
    let width = ui.available_width();
    let galley =
        ui.painter().layout(text.to_string(), FontId::proportional(style::TEXT_CAPTION), color, width);
    let (rect, _) =
        ui.allocate_exact_size(vec2(galley.size().x, galley.size().y - style::SPACE_1), Sense::hover());
    ui.painter().galley(rect.min - vec2(0.0, style::SPACE_1), galley, color);
    ui.end_row();
}

/// `.settings h4`: 13 px in weight 600, 8 px over what it names.
pub fn section_title(ui: &mut Ui, text: &str) {
    let color = theme::current(ui.ctx()).text_strong.color32();
    ui.label(egui::RichText::new(text).font(style::strong(style::TEXT_BODY)).color(color));
    ui.add_space(style::SPACE_2 - ui.spacing().item_spacing.y);
}

/// A check box as the mockup's `accent-color`: a 16 px box filled with
/// `accent_fill` and a dark mark when checked, the label in `text` 8 px
/// after it. Disabled, the box is dashed and the label weak. The label
/// wraps within the width left: an unwrapped one widens the parent `Ui`,
/// and every row after it, past the panel edge.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, label: impl Into<String>) -> Response {
    let label = label.into();
    let theme = theme::current(ui.ctx());
    let enabled = ui.is_enabled();
    let box_size = style::CHECK_SIZE;
    let galley = (!label.is_empty()).then(|| {
        WidgetText::from(label.as_str()).into_galley(
            ui,
            Some(TextWrapMode::Wrap),
            (ui.available_width() - box_size - style::SPACE_2).max(0.0),
            FontId::proportional(style::TEXT_BODY),
        )
    });
    let text_width = galley.as_ref().map_or(0.0, |galley| style::SPACE_2 + galley.size().x);
    let height = galley.as_ref().map_or(box_size, |galley| galley.size().y.max(box_size));
    let (rect, mut response) = ui.allocate_exact_size(vec2(box_size + text_width, height), Sense::click());
    if response.clicked() {
        *checked = !*checked;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, *checked, &label));
    let painter = ui.painter();
    let square =
        Rect::from_min_size(Pos2::new(rect.left(), rect.center().y - box_size / 2.0), Vec2::splat(box_size));
    let radius = CornerRadius::same(style::RADIUS_S);
    let border = Stroke::new(style::STROKE_THIN, theme.border_strong.color32());
    if !enabled {
        let mut points = icons::rounded_rect(square.shrink(0.5), f32::from(style::RADIUS_S));
        points.push(points[0]);
        painter.extend(Shape::dashed_line(&points, border, DASH, DASH));
        if *checked {
            icons::paint(painter, square.shrink(2.0), Icon::Check, theme.text_weak.color32());
        }
    } else if *checked {
        painter.rect_filled(square, radius, theme.accent_fill.color32());
        icons::paint(painter, square.shrink(2.0), Icon::Check, theme.on_accent.color32());
    } else {
        let fill = if response.hovered() { theme.hover } else { theme.background };
        painter.rect(square, radius, fill.color32(), border, StrokeKind::Inside);
    }
    if let Some(galley) = galley {
        let top = rect.center().y - galley.size().y / 2.0;
        let color = theme.text;
        painter.galley(Pos2::new(square.right() + style::SPACE_2, top), galley, color.color32());
    }
    if response.has_focus() {
        let stroke = Stroke::new(style::STROKE_FOCUS, theme.accent.color32());
        painter.rect_stroke(square.expand(style::FOCUS_OFFSET), radius, stroke, StrokeKind::Outside);
    }
    response
}

pub fn modal(ctx: &egui::Context, id: egui::Id) -> egui::Modal {
    egui::Modal::new(id).backdrop_color(theme::current(ctx).scrim_color())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One pass that draws the `path_field` "test" over `path`, or nothing
    /// when there is no `path`; whether the field changed.
    fn draw_path_field(ctx: &egui::Context, runtime: &Handle, mut path: Option<&mut String>) -> bool {
        let mut changed = false;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            if let Some(path) = path.as_deref_mut() {
                let pick = PathPick::File(&["toml"]);
                changed = path_field(ui, runtime, "test", path, pick, None, false).changed();
            }
        });
        output.textures_delta.clear();
        changed
    }

    /// A pass that draws the field "test" over `path` and the system window
    /// its button opens there.
    fn open_system_window(ctx: &egui::Context, runtime: &Handle, path: &mut String) -> Picked {
        draw_path_field(ctx, runtime, Some(path));
        let window = Picked::default();
        let pending = Pending { window: Arc::clone(&window), drawn: ctx.cumulative_pass_nr() - 1 };
        ctx.data_mut(|data| data.insert_temp(egui::Id::unique(("browse", "test")), pending));
        window
    }

    fn answer(window: &Picked, chosen: Option<PathBuf>) {
        *window.lock().unwrap() = Some(chosen);
    }

    /// The system window answers from another thread: the field takes the
    /// path on the next frame and keeps its text when it was cancelled.
    #[test]
    fn path_field_takes_the_chosen_path_and_keeps_its_text_on_cancel() {
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let ctx = egui::Context::default();
        let mut path = String::from("~/a.toml");
        let window = open_system_window(&ctx, runtime.handle(), &mut path);
        assert!(!draw_path_field(&ctx, runtime.handle(), Some(&mut path)));
        answer(&window, None);
        assert!(!draw_path_field(&ctx, runtime.handle(), Some(&mut path)));
        assert_eq!(path, "~/a.toml");

        let window = open_system_window(&ctx, runtime.handle(), &mut path);
        assert!(!draw_path_field(&ctx, runtime.handle(), Some(&mut path)));
        let chosen = PathBuf::from("b.toml");
        answer(&window, Some(chosen.clone()));
        assert!(draw_path_field(&ctx, runtime.handle(), Some(&mut path)));
        assert_eq!(path, chosen.display().to_string());
    }

    /// Exporting the catalog, closing the dialog and opening Import, both
    /// with the field "catalog-file", must not hand the import the path
    /// chosen for the export.
    #[test]
    fn path_field_drops_the_answer_of_a_field_that_closed() {
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let ctx = egui::Context::default();
        let mut path = String::from("~/export.toml");
        let window = open_system_window(&ctx, runtime.handle(), &mut path);
        draw_path_field(&ctx, runtime.handle(), None);
        answer(&window, Some(PathBuf::from("chosen.toml")));
        let mut path = String::from("~/import.toml");
        assert!(!draw_path_field(&ctx, runtime.handle(), Some(&mut path)));
        assert!(!draw_path_field(&ctx, runtime.handle(), Some(&mut path)));
        assert_eq!(path, "~/import.toml");
    }

    #[test]
    fn notice_hugs_its_content_and_is_cut_only_by_the_bar() {
        let with_action = notice_width(1400.0, 160.0, Some(56.0), None);
        assert_eq!(
            with_action,
            style::SPACE_2 + style::ICON_SIZE_SMALL + 2.0 * style::NOTICE_GAP + 160.0 + 56.0 + 2.0
        );
        assert!(notice_width(1400.0, 160.0, Some(56.0), Some(20.0)) > with_action);
        assert_eq!(notice_width(200.0, 160.0, Some(56.0), None), 200.0);
    }

    #[test]
    fn long_checkbox_label_stays_in_the_form() {
        let width = 420.0;
        let label = "show the name, uptime and disk in the header when opening over SSH ".repeat(3);
        let ctx = egui::Context::default();
        let mut right = 0.0;
        for _ in 0..3 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let max_rect = Rect::from_min_size(Pos2::ZERO, vec2(width, 600.0));
                let mut pane = ui.new_child(egui::UiBuilder::new().max_rect(max_rect));
                form_grid(&mut pane, "form", |ui| {
                    form_label(ui, "label");
                    checkbox(ui, &mut false, label.as_str());
                    ui.end_row();
                });
                right = pane.min_rect().right();
            });
            output.textures_delta.clear();
        }
        assert!(right <= width, "form ends at {right}, past {width}");
    }
}
