use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use eframe::egui::{
    self, Color32, ColorImage, CursorIcon, EventFilter, Key, Modifiers, PointerButton, Pos2, Rect, Sense,
    TextureHandle, TextureOptions, Vec2, ViewportCommand, ViewportId,
};
use trinect_rfb::{Changes, Framebuffer, Input, Screen, Session, keysym};

use crate::grab::KeyboardGrab;
use crate::keyboard::{ReleaseTap, modifier_changes, shortcut_keysym, special_keysym};
use crate::vnc_files::VncFiles;

const WHEEL_UP: u8 = 1 << 3;
const WHEEL_DOWN: u8 = 1 << 4;

struct RemoteCursor {
    texture: TextureHandle,
    hotspot: Vec2,
}

/// Whether an RGBA cursor shape has at least one pixel that is not fully
/// transparent.
fn shows_anything(rgba: &[u8]) -> bool {
    rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0)
}

/// The pass and window that last drew a screen, shared with the session
/// task: a new frame repaints only a screen someone sees, so tabs in the
/// background and minimized columns cost no repaint. The texture catches
/// up from the framebuffer's accumulated changes when it is drawn again.
#[derive(Clone, Default)]
pub struct Shown(Arc<Mutex<Option<(ViewportId, u64)>>>);

impl Shown {
    fn mark(&self, ctx: &egui::Context) {
        let drawn = (ctx.viewport_id(), ctx.cumulative_pass_nr());
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(drawn);
    }

    /// The window that drew the screen in its last finished pass, or in
    /// the one running now.
    pub fn viewport(&self, ctx: &egui::Context) -> Option<ViewportId> {
        let (viewport, pass) = (*self.0.lock().unwrap_or_else(PoisonError::into_inner))?;
        (pass + 1 >= ctx.cumulative_pass_nr_for(viewport)).then_some(viewport)
    }
}

/// Remote screen widget: keeps the texture in sync with the framebuffer,
/// draws the remote cursor and forwards pointer, keyboard and clipboard
/// while focused.
pub struct VncView {
    texture: Option<TextureHandle>,
    /// Size of the remote desktop in framebuffer pixels, which the texture
    /// has only when `texture_step` is 1.
    desktop: Vec2,
    /// Framebuffer pixels per texture pixel along each side.
    texture_step: usize,
    pub actual_size: bool,
    /// Id of the remote monitor shown alone; `None` shows the whole desktop.
    pub monitor: Option<u32>,
    /// Monitors of the remote desktop, from ExtendedDesktopSize.
    screens: Vec<Screen>,
    /// Gives the keyboard back to this machine.
    release_key: Key,
    release_tap: ReleaseTap,
    /// Why the connection dropped, while it reconnects or after it gave up.
    pub status: Option<String>,
    /// The attempt that comes next and when it starts.
    pub retry: Option<(u32, std::time::Instant)>,
    /// The client stopped reconnecting; the status gets a retry button.
    pub gave_up: bool,
    /// "View only": no pointer, key or clipboard event reaches the server.
    pub view_only: bool,
    /// The clipboard is exchanged with the server in both directions.
    pub clipboard_sync: bool,
    last_pointer: Option<(u16, u16, u8)>,
    /// The buttons pressed on the screen and not yet released, as the RFB
    /// mask (1 left, 2 middle, 4 right).
    buttons: u8,
    last_modifiers: Modifiers,
    /// Keysyms pressed and not yet released, released when focus leaves.
    held_keys: BTreeSet<u32>,
    remote_cursor_changed: bool,
    /// The server's cursor shape, drawn in place of the local cursor.
    /// `None` until the server sends one, and when it sends an empty or
    /// fully transparent shape (kiosk and touch screens hide the pointer):
    /// then the local cursor stays, so the pointer is never invisible.
    remote_cursor: Option<RemoteCursor>,
    /// Last text exchanged in either direction, so a copy is not echoed back.
    clipboard: String,
    /// Frames left in which a Paste event answers our own clipboard read.
    clipboard_probe: u8,
    /// Files moved to and from the server, and their panel.
    pub files: VncFiles,
    /// A V press reached the screen, or Ctrl+V brought text, since the last
    /// V release. Without either, egui took Ctrl+V on a clipboard with no
    /// text, which may hold copied files.
    v_seen: bool,
    /// Reads the files copied on this machine; tests read none.
    clipboard_files: fn() -> Vec<PathBuf>,
    /// Files pasted with Ctrl+V this frame, sent after the input.
    pasted: Vec<PathBuf>,
    was_focused: bool,
    window_was_focused: bool,
    /// Shared with the session task, which repaints on a new frame only
    /// while this view is drawn.
    pub shown: Shown,
}

impl VncView {
    pub fn new(release_key: Key) -> Self {
        Self {
            texture: None,
            desktop: Vec2::ZERO,
            texture_step: 1,
            actual_size: false,
            monitor: None,
            screens: Vec::new(),
            release_key,
            release_tap: ReleaseTap::default(),
            status: None,
            retry: None,
            gave_up: false,
            view_only: false,
            clipboard_sync: true,
            last_pointer: None,
            buttons: 0,
            last_modifiers: Modifiers::NONE,
            held_keys: BTreeSet::new(),
            remote_cursor_changed: false,
            remote_cursor: None,
            clipboard: String::new(),
            clipboard_probe: 0,
            files: VncFiles::new(),
            v_seen: false,
            clipboard_files: crate::vnc_files::clipboard_files,
            pasted: Vec::new(),
            was_focused: false,
            window_was_focused: false,
            shown: Shown::default(),
        }
    }

    /// Remote monitors, when the server reports more than one.
    /// The remote screen as last drawn, for the preview of a dragged tab.
    pub fn texture(&self) -> Option<&TextureHandle> {
        self.texture.as_ref()
    }

    pub fn screens(&self) -> &[Screen] {
        if self.screens.len() > 1 { &self.screens } else { &[] }
    }

    pub fn cursor_changed(&mut self) {
        self.remote_cursor_changed = true;
    }

    /// Text the remote machine copied.
    pub fn remote_clipboard(&mut self, ctx: &egui::Context, text: String) {
        if self.clipboard_sync && text != self.clipboard {
            ctx.copy_text(text.clone());
            self.clipboard = text;
        }
    }

    /// Height over width of the remote screen shown, once a frame arrived.
    pub fn aspect(&self) -> Option<f32> {
        self.texture.as_ref()?;
        let area = visible_area(&self.screens, self.monitor, self.desktop);
        (area.width() >= 1.0).then(|| area.height() / area.width())
    }

    pub fn show(&mut self, ui: &mut egui::Ui, session: &Session, grab: &mut KeyboardGrab) {
        self.shown.mark(ui.ctx());
        self.sync_texture(ui.ctx(), session);
        self.sync_cursor(ui.ctx(), session);
        // Black in every theme around the remote screen, as `.viewport` of the mockup.
        ui.painter().rect_filled(ui.available_rect_before_wrap(), 0.0, Color32::BLACK);
        let Some(texture) = &self.texture else { return };
        let (texture_id, desktop) = (texture.id(), self.desktop);
        let area = visible_area(&self.screens, self.monitor, desktop);
        let uv = Rect::from_min_max(
            (area.min.to_vec2() / desktop).to_pos2(),
            (area.max.to_vec2() / desktop).to_pos2(),
        );

        let focused = if self.actual_size {
            egui::ScrollArea::both()
                .show(ui, |ui| {
                    let (rect, response) = ui.allocate_exact_size(area.size(), Sense::click_and_drag());
                    ui.painter().image(texture_id, rect, uv, Color32::WHITE);
                    self.handle_input(ui, &response, rect, area, session)
                })
                .inner
        } else {
            let available = ui.available_rect_before_wrap();
            let scale = (available.width() / area.width()).min(available.height() / area.height());
            let rect = Rect::from_center_size(available.center(), area.size() * scale.max(0.01));
            let response = ui.allocate_rect(available, Sense::click_and_drag());
            ui.painter().image(texture_id, rect, uv, Color32::WHITE);
            self.handle_input(ui, &response, rect, area, session)
        };

        let window_focused = ui.input(|input| input.focused);
        grab.set_active(focused && window_focused);
        for (keysym, down) in grab.take_keys() {
            session.send(Input::Key { keysym, down });
        }
        // Whatever was copied on this machine while the screen was not in
        // use goes to the remote clipboard when it is used again.
        if focused && window_focused && !(self.was_focused && self.window_was_focused) {
            ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
            self.clipboard_probe = 2;
        }
        self.was_focused = focused;
        self.window_was_focused = window_focused;
        let pasted = std::mem::take(&mut self.pasted);
        if !pasted.is_empty() {
            self.files.send(session, pasted);
        }
    }

    fn sync_texture(&mut self, ctx: &egui::Context, session: &Session) {
        // A panic in the session task poisons the lock; it ends that session
        // with an event and must not take the other tabs down with it.
        let mut fb = session.framebuffer.lock().unwrap_or_else(PoisonError::into_inner);
        let size = [usize::from(fb.width()), usize::from(fb.height())];
        if fb.screens() != self.screens.as_slice() {
            self.screens = fb.screens().to_vec();
            // A monitor that went away gives the whole desktop back.
            if !self.screens.iter().any(|screen| Some(screen.id) == self.monitor) {
                self.monitor = None;
            }
        }
        match (fb.take_changes(), &mut self.texture) {
            // wgpu panics on a texture with a zero side, which a server can
            // ask for with an empty ServerInit or DesktopSize.
            (Changes::Full, _) | (_, None) if size[0] == 0 || size[1] == 0 => self.texture = None,
            (Changes::Full, _) | (_, None) => {
                self.desktop = Vec2::new(size[0] as f32, size[1] as f32);
                // egui checks the GPU's texture limit (8192 px with wgpu)
                // only in debug builds, and wgpu panics past it, so a wider
                // desktop goes to the GPU downsampled.
                let max_side = ctx.input(|input| input.max_texture_side);
                self.texture_step = size[0].max(size[1]).div_ceil(max_side.max(1)).max(1);
                let whole = trinect_rfb::Rect { x: 0, y: 0, width: fb.width(), height: fb.height() };
                let (_, image) = texture_patch(&fb, whole, self.texture_step);
                self.texture = Some(ctx.load_texture("vnc-screen", image, TextureOptions::LINEAR));
            }
            (Changes::Region(rect), Some(texture)) => {
                let (origin, image) = texture_patch(&fb, rect, self.texture_step);
                texture.set_partial(origin, image, TextureOptions::LINEAR);
            }
            (Changes::None, Some(_)) => {}
        }
    }

    fn sync_cursor(&mut self, ctx: &egui::Context, session: &Session) {
        if !std::mem::take(&mut self.remote_cursor_changed) {
            return;
        }
        let cursor = session.cursor.lock().unwrap_or_else(PoisonError::into_inner);
        self.remote_cursor = cursor.as_ref().filter(|cursor| shows_anything(&cursor.rgba)).map(|cursor| {
            let size = [usize::from(cursor.width), usize::from(cursor.height)];
            let image = ColorImage::from_rgba_unmultiplied(size, &cursor.rgba);
            RemoteCursor {
                texture: ctx.load_texture("vnc-cursor", image, TextureOptions::NEAREST),
                hotspot: Vec2::new(f32::from(cursor.hotspot_x), f32::from(cursor.hotspot_y)),
            }
        });
    }

    /// Returns whether the screen has keyboard focus.
    fn handle_input(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        rect: Rect,
        area: Rect,
        session: &Session,
    ) -> bool {
        if self.view_only {
            if response.has_focus() {
                response.surrender_focus();
            }
            self.release_keys(session);
            return false;
        }
        if response.clicked() || response.drag_started() {
            response.request_focus();
        }
        if response.has_focus() {
            // Without this, Tab, arrows and Esc would move egui's focus instead
            // of reaching the remote machine.
            let filter =
                EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
        }

        let (events, modifiers, pointer_pos) =
            ui.input(|input| (input.events.clone(), input.modifiers, input.pointer.latest_pos()));

        if response.hovered() || response.dragged() || self.buttons != 0 {
            if let Some(pos) = pointer_pos.filter(|pos| rect.contains(*pos)) {
                self.draw_cursor(ui, pos, rect.width() / area.width());
            }
            // Buttons follow the event order: a quick click or a touchpad
            // tap presses and releases within one frame, which the frame's
            // final state misses.
            for event in &events {
                let egui::Event::PointerButton { pos, button, pressed, .. } = event else { continue };
                let Some(bit) = button_bit(*button) else { continue };
                let at = to_remote(*pos, rect, area);
                if *pressed && at.is_some() {
                    self.buttons |= bit;
                } else if !*pressed && self.buttons & bit != 0 {
                    self.buttons &= !bit;
                } else {
                    continue;
                }
                // A release past the edge lands on the nearest remote pixel.
                let (x, y) = at.unwrap_or_else(|| {
                    to_remote(pos.clamp(rect.min, rect.max - Vec2::splat(0.5)), rect, area)
                        .unwrap_or_default()
                });
                session.send(Input::Pointer { x, y, buttons: self.buttons });
                self.last_pointer = Some((x, y, self.buttons));
            }
            if let Some(pos) = pointer_pos.and_then(|pos| to_remote(pos, rect, area)) {
                let buttons = self.buttons;
                let state = (pos.0, pos.1, buttons);
                if self.last_pointer != Some(state) {
                    session.send(Input::Pointer { x: pos.0, y: pos.1, buttons });
                    self.last_pointer = Some(state);
                }
                for event in &events {
                    if let egui::Event::MouseWheel { delta, .. } = event
                        && delta.y != 0.0
                    {
                        let wheel = if delta.y > 0.0 { WHEEL_UP } else { WHEEL_DOWN };
                        session.send(Input::Pointer { x: pos.0, y: pos.1, buttons: buttons | wheel });
                        session.send(Input::Pointer { x: pos.0, y: pos.1, buttons });
                    }
                }
            }
        }

        if !response.has_focus() {
            self.release_keys(session);
            return false;
        }
        let answers_probe = self.clipboard_probe > 0;
        self.clipboard_probe = self.clipboard_probe.saturating_sub(1);
        // Modifiers follow the event order: a quick Ctrl+C presses and
        // releases Ctrl within one frame, so the frame's final state misses it.
        for event in events {
            // egui turns Ctrl+C, Ctrl+X and Ctrl+V into Copy, Cut and Paste
            // and drops the key press, so the key is sent from those events.
            let (copy_key, cut_key, paste_key) = if self.last_modifiers.command {
                (u32::from('c'), u32::from('x'), u32::from('v'))
            } else {
                (keysym::INSERT, keysym::DELETE, keysym::INSERT)
            };
            match event {
                egui::Event::ModifiersChanged(modifiers) => self.sync_modifiers(session, modifiers),
                event if self.release_tap.fires(self.release_key, &event) => {
                    response.surrender_focus();
                    self.release_keys(session);
                    return false;
                }
                egui::Event::Key { key: Key::V, pressed: false, modifiers, .. }
                    if !self.v_seen && modifiers.command =>
                {
                    self.sync_modifiers(session, modifiers);
                    let files = (self.clipboard_files)();
                    if !files.is_empty() {
                        self.pasted = files;
                    } else if modifiers.command {
                        // Nothing to paste here: the server pastes what it has.
                        tap(session, u32::from('v'));
                    }
                }
                egui::Event::Key { key, pressed, modifiers, .. } => {
                    self.sync_modifiers(session, modifiers);
                    if key == Key::V {
                        self.v_seen = pressed;
                    }
                    if let Some(sym) = special_keysym(key) {
                        self.send_key(session, sym, pressed);
                    } else if pressed
                        && (modifiers.ctrl || modifiers.alt)
                        && let Some(sym) = shortcut_keysym(key)
                    {
                        // The release may come after Ctrl is up, when egui no
                        // longer reports it as a shortcut, so tap the key now.
                        tap(session, sym);
                    }
                }
                egui::Event::Text(text) => {
                    for c in text.chars() {
                        tap(session, keysym::from_char(c));
                    }
                }
                egui::Event::Copy => tap(session, copy_key),
                egui::Event::Cut => tap(session, cut_key),
                egui::Event::PasteImage(_) => {
                    self.v_seen = true;
                    tap(session, paste_key);
                }
                egui::Event::Paste(text) => {
                    if self.last_modifiers.command && !answers_probe {
                        self.v_seen = true;
                    }
                    if self.clipboard_sync && text != self.clipboard {
                        session.send(Input::CutText(text.clone()));
                        self.clipboard = text;
                    }
                    if !(answers_probe && !self.last_modifiers.command) {
                        tap(session, paste_key);
                    }
                }
                _ => {}
            }
        }
        self.sync_modifiers(session, modifiers);
        true
    }

    fn sync_modifiers(&mut self, session: &Session, modifiers: Modifiers) {
        for (sym, down) in modifier_changes(self.last_modifiers, modifiers) {
            session.send(Input::Key { keysym: sym, down });
        }
        self.last_modifiers = modifiers;
    }

    fn draw_cursor(&self, ui: &egui::Ui, pos: Pos2, scale: f32) {
        let Some(cursor) = &self.remote_cursor else {
            return;
        };
        ui.ctx().set_cursor_icon(CursorIcon::None);
        let rect = Rect::from_min_size(pos - cursor.hotspot * scale, cursor.texture.size_vec2() * scale);
        ui.painter().image(cursor.texture.id(), rect, uv_full(), Color32::WHITE);
    }

    fn send_key(&mut self, session: &Session, keysym: u32, down: bool) {
        if down {
            self.held_keys.insert(keysym);
        } else {
            self.held_keys.remove(&keysym);
        }
        session.send(Input::Key { keysym, down });
    }

    fn release_keys(&mut self, session: &Session) {
        for keysym in std::mem::take(&mut self.held_keys) {
            session.send(Input::Key { keysym, down: false });
        }
        for (sym, down) in modifier_changes(self.last_modifiers, Modifiers::NONE) {
            session.send(Input::Key { keysym: sym, down });
        }
        self.last_modifiers = Modifiers::NONE;
    }
}

fn tap(session: &Session, keysym: u32) {
    session.send(Input::Key { keysym, down: true });
    session.send(Input::Key { keysym, down: false });
}

/// The combinations of the "Teclas" menu, which this machine would keep
/// for itself when typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialKeys {
    CtrlAltDel,
    /// Ctrl+Alt+F1 to F7, to change the console.
    Console(u8),
    AltTab,
    Super,
    Print,
}

impl SpecialKeys {
    pub fn keysyms(self) -> Vec<u32> {
        match self {
            Self::CtrlAltDel => vec![keysym::CONTROL_L, keysym::ALT_L, keysym::DELETE],
            Self::Console(number) => {
                vec![keysym::CONTROL_L, keysym::ALT_L, keysym::F1 + u32::from(number.clamp(1, 12)) - 1]
            }
            Self::AltTab => vec![keysym::ALT_L, keysym::TAB],
            Self::Super => vec![keysym::SUPER_L],
            Self::Print => vec![keysym::PRINT],
        }
    }
}

/// Presses the keys of `combo` in order and releases them backwards.
pub fn send_combo(session: &Session, combo: SpecialKeys) {
    let keys = combo.keysyms();
    for &sym in &keys {
        session.send(Input::Key { keysym: sym, down: true });
    }
    for &sym in keys.iter().rev() {
        session.send(Input::Key { keysym: sym, down: false });
    }
}

/// Writes the whole remote screen, at its size, as a PNG in `dir`.
pub fn save_screen(
    session: &Session,
    dir: &std::path::Path,
    name: &str,
) -> std::io::Result<std::path::PathBuf> {
    let (width, height, rgba) = {
        let fb = session.framebuffer.lock().unwrap_or_else(PoisonError::into_inner);
        (u32::from(fb.width()), u32::from(fb.height()), fb.rgba().to_vec())
    };
    std::fs::create_dir_all(dir)?;
    // As "Estação 301 2026-11-29 08-14-22.png".
    let now = chrono::Local::now();
    let stamp = format!("{} {}", now.format("%Y-%m-%d"), now.format("%H-%M-%S"));
    let safe: String = name.chars().map(|c| if c == '/' || c == '\\' { '-' } else { c }).collect();
    let path = dir.join(format!("{safe} {stamp}.png"));
    let invalid = |error: png::EncodingError| std::io::Error::other(error.to_string());
    let file = std::io::BufWriter::new(std::fs::File::create(&path)?);
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(invalid)?;
    writer.write_image_data(&rgba).map_err(invalid)?;
    writer.finish().map_err(invalid)?;
    Ok(path)
}

/// Pixels of the texture that show `rect` of the framebuffer, each the
/// average of a `step` x `step` block, and where they go in the texture.
fn texture_patch(fb: &Framebuffer, rect: trinect_rfb::Rect, step: usize) -> ([usize; 2], ColorImage) {
    let (x, y) = (usize::from(rect.x), usize::from(rect.y));
    if step == 1 {
        let size = [usize::from(rect.width), usize::from(rect.height)];
        return ([x, y], ColorImage::from_rgba_unmultiplied(size, &fb.region_rgba(rect)));
    }
    let (width, height) = (usize::from(fb.width()), usize::from(fb.height()));
    let (left, top) = (x / step, y / step);
    let right = (x + usize::from(rect.width)).div_ceil(step);
    let bottom = (y + usize::from(rect.height)).div_ceil(step);
    let rgba = fb.rgba();
    let mut out = Vec::with_capacity((right - left) * (bottom - top) * 4);
    for block_y in top..bottom {
        let rows = block_y * step..((block_y + 1) * step).min(height);
        for block_x in left..right {
            let columns = block_x * step..((block_x + 1) * step).min(width);
            let mut sum = [0u32; 4];
            for row in rows.clone() {
                let line = &rgba[(row * width + columns.start) * 4..(row * width + columns.end) * 4];
                for pixel in line.as_chunks::<4>().0 {
                    for (total, &value) in sum.iter_mut().zip(pixel) {
                        *total += u32::from(value);
                    }
                }
            }
            let count = (rows.len() * columns.len()) as u32;
            out.extend(sum.map(|total| ((total + count / 2) / count) as u8));
        }
    }
    ([left, top], ColorImage::from_rgba_unmultiplied([right - left, bottom - top], &out))
}

fn uv_full() -> Rect {
    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))
}

/// The part of the desktop drawn, in framebuffer pixels: the chosen
/// monitor cut to the desktop, or the whole desktop.
fn visible_area(screens: &[Screen], monitor: Option<u32>, desktop: Vec2) -> Rect {
    let whole = Rect::from_min_size(Pos2::ZERO, desktop);
    let Some(screen) = monitor.and_then(|id| screens.iter().find(|screen| screen.id == id)) else {
        return whole;
    };
    let r = screen.rect;
    let area = Rect::from_min_size(
        Pos2::new(f32::from(r.x), f32::from(r.y)),
        Vec2::new(f32::from(r.width), f32::from(r.height)),
    )
    .intersect(whole);
    if area.width() >= 1.0 && area.height() >= 1.0 { area } else { whole }
}

/// The RFB mask bit of a mouse button: 1 left, 2 middle, 4 right.
fn button_bit(button: PointerButton) -> Option<u8> {
    match button {
        PointerButton::Primary => Some(1),
        PointerButton::Middle => Some(2),
        PointerButton::Secondary => Some(4),
        _ => None,
    }
}

/// Where `pos`, inside `rect` on this screen, falls on the remote desktop
/// when `rect` shows `area` of it.
fn to_remote(pos: Pos2, rect: Rect, area: Rect) -> Option<(u16, u16)> {
    if !rect.contains(pos) {
        return None;
    }
    let relative = (pos - rect.min) / rect.size();
    let x = area.min.x + (relative.x * area.width()).clamp(0.0, area.width() - 1.0);
    let y = area.min.y + (relative.y * area.height()).clamp(0.0, area.height() - 1.0);
    Some((x as u16, y as u16))
}

#[cfg(test)]
mod tests {
    //! Feeds the view the events egui-winit 0.37 produces and checks the RFB
    //! messages that reach the server. egui-winit turns the press of
    //! Ctrl+C, Ctrl+X and Ctrl+V into `Copy`, `Cut` and `Paste` without a
    //! `Key` event, while the release still arrives as `Key`.

    use eframe::egui::{Event, RawInput};
    use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};

    use super::*;

    #[derive(Debug, PartialEq)]
    enum Sent {
        Key(u32, bool),
        CutText(String),
        Pointer(u8),
    }

    struct Frame {
        modifiers: Modifiers,
        events: Vec<Event>,
    }

    fn frame(modifiers: Modifiers, events: Vec<Event>) -> Frame {
        Frame { modifiers, events }
    }

    fn key(key: Key, pressed: bool, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers }
    }

    /// Like `play_from_focus`, after letting the clipboard read that focusing
    /// asks for go unanswered, as with an empty clipboard.
    fn play(frames: Vec<Frame>) -> Vec<Sent> {
        let mut all = vec![frame(Modifiers::NONE, vec![]), frame(Modifiers::NONE, vec![])];
        all.extend(frames);
        play_from_focus(all)
    }

    /// Focuses the view with a click, plays `frames` and returns the key and
    /// clipboard messages the client sent.
    fn play_from_focus(frames: Vec<Frame>) -> Vec<Sent> {
        play_view(false, frames).into_iter().filter(|sent| !matches!(sent, Sent::Pointer(_))).collect()
    }

    /// Clicks the view, plays `frames` and returns every input message the
    /// client sent, pointer events included.
    fn play_view(view_only: bool, frames: Vec<Frame>) -> Vec<Sent> {
        run_view(view_only, Vec::new, frames).0
    }

    /// `play_view` with `copied` as the files on this machine's clipboard;
    /// returns the view too, with what it has to say.
    fn run_view(view_only: bool, copied: fn() -> Vec<PathBuf>, frames: Vec<Frame>) -> (Vec<Sent>, VncView) {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (client_io, mut server) = duplex(1 << 16);
        let server_task = runtime.spawn(async move {
            server.write_all(b"RFB 003.008\n").await.unwrap();
            server.read_exact(&mut [0u8; 12]).await.unwrap();
            server.write_all(&[1, 1]).await.unwrap();
            server.read_u8().await.unwrap();
            server.write_all(&0u32.to_be_bytes()).await.unwrap();
            server.read_u8().await.unwrap();
            let mut init = vec![0, 8, 0, 8, 32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0];
            init.extend_from_slice(&[0, 0, 0, 0]);
            server.write_all(&init).await.unwrap();
            let mut sent = Vec::new();
            server.read_to_end(&mut sent).await.unwrap();
            sent
        });
        let session = runtime
            .block_on(trinect_rfb::connect(client_io, trinect_rfb::Config::default(), |_| {}))
            .unwrap();

        let ctx = egui::Context::default();
        let mut view = VncView::new(Key::ControlRight);
        view.view_only = view_only;
        view.clipboard_files = copied;
        let mut grab = KeyboardGrab::unavailable();
        let center = Pos2::new(400.0, 300.0);
        let click = vec![
            frame(Modifiers::NONE, vec![Event::PointerMoved(center)]),
            frame(
                Modifiers::NONE,
                vec![Event::PointerButton {
                    pos: center,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                }],
            ),
            frame(
                Modifiers::NONE,
                vec![Event::PointerButton {
                    pos: center,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                }],
            ),
        ];
        for Frame { modifiers, events } in click.into_iter().chain(frames) {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
                events: std::iter::once(Event::ModifiersChanged(modifiers)).chain(events).collect(),
                ..RawInput::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| view.show(ui, &session, &mut grab));
            });
            output.textures_delta.clear();
        }
        drop(session);
        let bytes = runtime.block_on(server_task).unwrap();
        (parse_client_messages(&bytes), view)
    }

    fn parse_client_messages(bytes: &[u8]) -> Vec<Sent> {
        let mut sent = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            at += match bytes[at] {
                0 => 20,
                2 => 4 + 4 * usize::from(u16::from_be_bytes([bytes[at + 2], bytes[at + 3]])),
                3 => 10,
                4 => {
                    let keysym = u32::from_be_bytes(bytes[at + 4..at + 8].try_into().unwrap());
                    sent.push(Sent::Key(keysym, bytes[at + 1] == 1));
                    8
                }
                5 => {
                    sent.push(Sent::Pointer(bytes[at + 1]));
                    6
                }
                6 => {
                    let length = u32::from_be_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
                    let text = bytes[at + 8..at + 8 + length].iter().map(|&b| char::from(b)).collect();
                    sent.push(Sent::CutText(text));
                    8 + length
                }
                other => panic!("unexpected message {other}"),
            };
        }
        sent
    }

    const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };

    #[test]
    fn view_only_sends_no_input() {
        let sent = play_view(
            true,
            vec![
                frame(Modifiers::NONE, vec![Event::PointerMoved(Pos2::new(420.0, 310.0))]),
                frame(CTRL, vec![Event::Copy, key(Key::C, false, CTRL)]),
                frame(Modifiers::NONE, vec![key(Key::Enter, true, Modifiers::NONE), Event::Text("a".into())]),
                frame(Modifiers::NONE, vec![Event::Paste("texto".into())]),
            ],
        );
        assert_eq!(sent, vec![]);
    }

    #[test]
    fn pointer_reaches_the_server_without_view_only() {
        let sent = play_view(
            false,
            vec![frame(Modifiers::NONE, vec![Event::PointerMoved(Pos2::new(420.0, 310.0))])],
        );
        assert!(sent.iter().any(|sent| matches!(sent, Sent::Pointer(_))));
    }

    #[test]
    fn a_click_within_one_frame_reaches_the_server() {
        let at = Pos2::new(420.0, 310.0);
        let button =
            |button, pressed| Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE };
        let sent = play_view(
            false,
            vec![
                frame(Modifiers::NONE, vec![Event::PointerMoved(at)]),
                frame(
                    Modifiers::NONE,
                    vec![button(PointerButton::Primary, true), button(PointerButton::Primary, false)],
                ),
                frame(
                    Modifiers::NONE,
                    vec![button(PointerButton::Secondary, true), button(PointerButton::Secondary, false)],
                ),
            ],
        );
        let masks: Vec<u8> = sent
            .iter()
            .filter_map(|sent| if let Sent::Pointer(mask) = sent { Some(*mask) } else { None })
            .collect();
        // After the focusing click of `play_view`: left down and up, then
        // right down and up, each in its own message.
        assert!(masks.ends_with(&[1, 0, 4, 0]), "{masks:?}");
    }

    #[test]
    fn ctrl_c_sends_one_press_and_one_release() {
        let sent = play(vec![
            frame(CTRL, vec![Event::Copy]),
            frame(CTRL, vec![key(Key::C, false, CTRL)]),
            frame(Modifiers::NONE, vec![]),
        ]);
        let c = u32::from('c');
        assert_eq!(
            sent,
            vec![
                Sent::Key(keysym::CONTROL_L, true),
                Sent::Key(c, true),
                Sent::Key(c, false),
                Sent::Key(keysym::CONTROL_L, false),
            ]
        );
    }

    #[test]
    fn ctrl_pressed_and_released_within_one_frame_still_reaches_the_server() {
        let sent = play(vec![frame(
            Modifiers::NONE,
            vec![
                Event::ModifiersChanged(CTRL),
                Event::Copy,
                key(Key::C, false, CTRL),
                Event::ModifiersChanged(Modifiers::NONE),
                Event::ModifiersChanged(CTRL),
                key(Key::A, true, CTRL),
                Event::ModifiersChanged(Modifiers::NONE),
                key(Key::A, false, Modifiers::NONE),
            ],
        )]);
        let (a, c) = (u32::from('a'), u32::from('c'));
        assert_eq!(
            sent,
            vec![
                Sent::Key(keysym::CONTROL_L, true),
                Sent::Key(c, true),
                Sent::Key(c, false),
                Sent::Key(keysym::CONTROL_L, false),
                Sent::Key(keysym::CONTROL_L, true),
                Sent::Key(a, true),
                Sent::Key(a, false),
                Sent::Key(keysym::CONTROL_L, false),
            ]
        );
    }

    #[test]
    fn ctrl_v_syncs_clipboard_before_the_keystroke() {
        let sent = play(vec![
            frame(CTRL, vec![Event::Paste("olá".into())]),
            frame(CTRL, vec![key(Key::V, false, CTRL)]),
            frame(Modifiers::NONE, vec![]),
        ]);
        let v = u32::from('v');
        assert_eq!(
            sent,
            vec![
                Sent::Key(keysym::CONTROL_L, true),
                Sent::CutText("olá".into()),
                Sent::Key(v, true),
                Sent::Key(v, false),
                Sent::Key(keysym::CONTROL_L, false),
            ]
        );
    }

    /// egui takes Ctrl+V without a key event when the clipboard has no
    /// text; only the release of V arrives.
    fn ctrl_v_without_text() -> Vec<Frame> {
        vec![
            frame(Modifiers::NONE, vec![]),
            frame(Modifiers::NONE, vec![]),
            frame(CTRL, vec![]),
            frame(CTRL, vec![key(Key::V, false, CTRL)]),
            frame(Modifiers::NONE, vec![]),
        ]
    }

    #[test]
    fn ctrl_v_of_copied_files_sends_files_not_the_key() {
        let copied = || vec![PathBuf::from("relatorio.pdf")];
        let (sent, mut view) = run_view(false, copied, ctrl_v_without_text());
        let keys: Vec<Sent> = sent.into_iter().filter(|sent| !matches!(sent, Sent::Pointer(_))).collect();
        let ctrl = |down| Sent::Key(keysym::CONTROL_L, down);
        assert_eq!(keys, vec![ctrl(true), ctrl(false)]);
        // The scripted server has no file extension, which the app says.
        let notices = view.files.take_notices();
        assert_eq!(notices, vec![(crate::notices::Kind::Warn, crate::i18n::t!("vnc-files-unsupported"))]);
    }

    #[test]
    fn ctrl_v_of_nothing_lets_the_server_paste() {
        let (sent, _) = run_view(false, Vec::new, ctrl_v_without_text());
        let keys: Vec<Sent> = sent.into_iter().filter(|sent| !matches!(sent, Sent::Pointer(_))).collect();
        let v = u32::from('v');
        assert_eq!(
            keys,
            vec![
                Sent::Key(keysym::CONTROL_L, true),
                Sent::Key(v, true),
                Sent::Key(v, false),
                Sent::Key(keysym::CONTROL_L, false),
            ]
        );
    }

    #[test]
    fn shortcut_released_after_ctrl_does_not_stick() {
        let sent = play(vec![
            frame(CTRL, vec![key(Key::A, true, CTRL)]),
            frame(Modifiers::NONE, vec![key(Key::A, false, Modifiers::NONE)]),
        ]);
        let a = u32::from('a');
        assert_eq!(
            sent,
            vec![
                Sent::Key(keysym::CONTROL_L, true),
                Sent::Key(a, true),
                Sent::Key(a, false),
                Sent::Key(keysym::CONTROL_L, false),
            ]
        );
    }

    #[test]
    fn super_key_is_forwarded_and_released_on_right_ctrl() {
        let sent = play(vec![
            frame(Modifiers::NONE, vec![key(Key::SuperLeft, true, Modifiers::NONE)]),
            frame(CTRL, vec![key(Key::ControlRight, true, CTRL)]),
            frame(Modifiers::NONE, vec![key(Key::ControlRight, false, Modifiers::NONE)]),
            frame(Modifiers::NONE, vec![Event::Text("x".into())]),
        ]);
        // Ctrl reaches the screen while held and is let go with it; once
        // released, typing stays on this machine.
        assert_eq!(
            sent,
            vec![
                Sent::Key(keysym::SUPER_L, true),
                Sent::Key(keysym::CONTROL_L, true),
                Sent::Key(keysym::CONTROL_L, false),
                Sent::Key(keysym::SUPER_L, false),
            ]
        );
    }

    #[test]
    fn right_ctrl_in_a_shortcut_keeps_the_keyboard() {
        let sent = play(vec![
            frame(CTRL, vec![key(Key::ControlRight, true, CTRL), key(Key::A, true, CTRL)]),
            frame(Modifiers::NONE, vec![key(Key::ControlRight, false, Modifiers::NONE)]),
            frame(Modifiers::NONE, vec![Event::Text("x".into())]),
        ]);
        let (a, x) = (u32::from('a'), u32::from('x'));
        assert_eq!(
            sent,
            vec![
                Sent::Key(keysym::CONTROL_L, true),
                Sent::Key(a, true),
                Sent::Key(a, false),
                Sent::Key(keysym::CONTROL_L, false),
                Sent::Key(x, true),
                Sent::Key(x, false),
            ]
        );
    }

    #[test]
    fn f8_reaches_the_screen() {
        let sent = play(vec![
            frame(Modifiers::NONE, vec![key(Key::F8, true, Modifiers::NONE)]),
            frame(Modifiers::NONE, vec![key(Key::F8, false, Modifiers::NONE)]),
        ]);
        let f8 = keysym::function_key(8);
        assert_eq!(sent, vec![Sent::Key(f8, true), Sent::Key(f8, false)]);
    }

    #[test]
    fn clipboard_read_on_focus_sends_text_without_keystroke() {
        // The frame right after the click answers the clipboard read.
        let sent = play_from_focus(vec![frame(Modifiers::NONE, vec![Event::Paste("copiado aqui".into())])]);
        assert_eq!(sent, vec![Sent::CutText("copiado aqui".into())]);
    }

    fn screen(id: u32, x: u16, y: u16, width: u16, height: u16) -> Screen {
        Screen { id, rect: trinect_rfb::Rect { x, y, width, height } }
    }

    #[test]
    fn chosen_monitor_is_cut_from_the_desktop() {
        let desktop = Vec2::new(3840.0, 1080.0);
        let screens = [screen(10, 0, 0, 1920, 1080), screen(11, 1920, 0, 1920, 1080)];
        let whole = Rect::from_min_size(Pos2::ZERO, desktop);
        assert_eq!(visible_area(&screens, None, desktop), whole);
        assert_eq!(
            visible_area(&screens, Some(11), desktop),
            Rect::from_min_size(Pos2::new(1920.0, 0.0), Vec2::new(1920.0, 1080.0))
        );
        // An unknown id, or a monitor outside the desktop, shows it all.
        assert_eq!(visible_area(&screens, Some(99), desktop), whole);
        assert_eq!(visible_area(&[screen(1, 4000, 0, 800, 600)], Some(1), desktop), whole);
        // A monitor reaching past the edge is cut to it.
        let past = visible_area(&[screen(1, 3000, 500, 1920, 1080)], Some(1), desktop);
        assert_eq!(past, Rect::from_min_max(Pos2::new(3000.0, 500.0), Pos2::new(3840.0, 1080.0)));
    }

    #[test]
    fn pointer_on_a_scaled_monitor_lands_on_that_monitor() {
        // The right monitor of 3840x1080 drawn at half size at (100, 50).
        let area = Rect::from_min_size(Pos2::new(1920.0, 0.0), Vec2::new(1920.0, 1080.0));
        let rect = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(960.0, 540.0));
        assert_eq!(to_remote(Pos2::new(100.0, 50.0), rect, area), Some((1920, 0)));
        assert_eq!(to_remote(Pos2::new(580.0, 320.0), rect, area), Some((2880, 540)));
        assert_eq!(to_remote(Pos2::new(1060.0, 590.0), rect, area), Some((3839, 1079)));
        assert_eq!(to_remote(Pos2::new(99.0, 50.0), rect, area), None);
    }

    /// The sizes of the textures a view loads for a desktop of `width` x
    /// `height`, and the aspect it reports.
    fn textures_for_desktop(width: u16, height: u16) -> (Vec<[usize; 2]>, Option<f32>) {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (client_io, mut server) = duplex(1 << 16);
        runtime.spawn(async move {
            server.write_all(b"RFB 003.008\n").await.unwrap();
            server.read_exact(&mut [0u8; 12]).await.unwrap();
            server.write_all(&[1, 1]).await.unwrap();
            server.read_u8().await.unwrap();
            server.write_all(&0u32.to_be_bytes()).await.unwrap();
            server.read_u8().await.unwrap();
            let mut init = [width.to_be_bytes(), height.to_be_bytes()].concat();
            init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0, 0, 0, 0, 0]);
            server.write_all(&init).await.unwrap();
            let _ = server.read_to_end(&mut Vec::new()).await;
        });
        let session = runtime
            .block_on(trinect_rfb::connect(client_io, trinect_rfb::Config::default(), |_| {}))
            .unwrap();

        let ctx = egui::Context::default();
        let mut view = VncView::new(Key::ControlRight);
        let mut grab = KeyboardGrab::unavailable();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
            max_texture_side: Some(8192),
            ..RawInput::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| view.show(ui, &session, &mut grab));
        });
        let sizes: Vec<[usize; 2]> = output
            .textures_delta
            .set
            .values()
            .flat_map(|deltas| deltas.iter().map(|delta| delta.image.size()))
            .collect();
        output.textures_delta.clear();
        (sizes, view.aspect())
    }

    /// wgpu panics on a texture past its 8192 px limit, which a 10240 px
    /// wide desktop of five monitors used to reach.
    #[test]
    fn desktop_wider_than_the_texture_limit_is_downsampled() {
        let (sizes, aspect) = textures_for_desktop(10240, 1080);
        assert!(sizes.contains(&[5120, 540]), "{sizes:?}");
        assert!(sizes.iter().all(|size| size[0] <= 8192 && size[1] <= 8192), "{sizes:?}");
        assert_eq!(aspect, Some(1080.0 / 10240.0));
    }

    /// wgpu panics on a texture with a zero side.
    #[test]
    fn empty_desktop_loads_no_texture() {
        let (sizes, aspect) = textures_for_desktop(0, 1080);
        assert!(sizes.iter().all(|size| size[0] > 0 && size[1] > 0), "{sizes:?}");
        assert_eq!(aspect, None);
    }

    #[test]
    fn changed_region_maps_to_the_blocks_that_cover_it() {
        let fb = trinect_rfb::Framebuffer::new(10, 3);
        let rect = trinect_rfb::Rect { x: 5, y: 1, width: 3, height: 2 };
        let (origin, image) = texture_patch(&fb, rect, 4);
        assert_eq!((origin, image.size), ([1, 0], [1, 1]));
        let (origin, image) = texture_patch(&fb, rect, 1);
        assert_eq!((origin, image.size), ([5, 1], [3, 2]));
    }

    #[test]
    fn only_a_screen_drawn_in_the_last_pass_asks_for_repaint() {
        let ctx = egui::Context::default();
        let shown = Shown::default();
        assert_eq!(shown.viewport(&ctx), None, "never drawn");
        ctx.run_ui(RawInput::default(), |ui| shown.mark(ui.ctx())).textures_delta.clear();
        assert_eq!(shown.viewport(&ctx), Some(ViewportId::ROOT));
        // Idle: no pass ran since, the screen is still the one in sight.
        assert_eq!(shown.viewport(&ctx), Some(ViewportId::ROOT));
        // Another tab drawn in its place.
        ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
        assert_eq!(shown.viewport(&ctx), None);
    }

    #[test]
    fn transparent_cursor_keeps_the_local_one() {
        assert!(!shows_anything(&[]), "empty shape");
        assert!(!shows_anything(&[255, 255, 255, 0].repeat(16)), "fully transparent");
        assert!(shows_anything(&[[0, 0, 0, 0].repeat(15), vec![0, 0, 0, 255]].concat()), "one opaque pixel");
    }
}
