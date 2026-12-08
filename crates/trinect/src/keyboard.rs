use eframe::egui::{Event, Key, Modifiers};
use trinect_rfb::keysym;

/// Keysym for keys that produce no text event: navigation, editing,
/// function and Super keys.
pub fn special_keysym(key: Key) -> Option<u32> {
    Some(match key {
        Key::Enter => keysym::RETURN,
        Key::Backspace => keysym::BACKSPACE,
        Key::Tab => keysym::TAB,
        Key::Escape => keysym::ESCAPE,
        Key::Delete => keysym::DELETE,
        Key::Insert => keysym::INSERT,
        Key::Home => keysym::HOME,
        Key::End => keysym::END,
        Key::PageUp => keysym::PAGE_UP,
        Key::PageDown => keysym::PAGE_DOWN,
        Key::ArrowLeft => keysym::LEFT,
        Key::ArrowRight => keysym::RIGHT,
        Key::ArrowUp => keysym::UP,
        Key::ArrowDown => keysym::DOWN,
        Key::F1 => keysym::function_key(1),
        Key::F2 => keysym::function_key(2),
        Key::F3 => keysym::function_key(3),
        Key::F4 => keysym::function_key(4),
        Key::F5 => keysym::function_key(5),
        Key::F6 => keysym::function_key(6),
        Key::F7 => keysym::function_key(7),
        Key::F8 => keysym::function_key(8),
        Key::F9 => keysym::function_key(9),
        Key::F10 => keysym::function_key(10),
        Key::F11 => keysym::function_key(11),
        Key::F12 => keysym::function_key(12),
        // egui tracks no Super modifier outside macOS, but reports the keys.
        Key::SuperLeft => keysym::SUPER_L,
        Key::SuperRight => keysym::SUPER_R,
        _ => return None,
    })
}

/// With Ctrl or Alt held the platform sends no text event, so shortcuts like
/// Ctrl+C need the keysym of the key itself.
pub fn shortcut_keysym(key: Key) -> Option<u32> {
    let name = key.name();
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => Some(keysym::from_char(c.to_ascii_lowercase())),
        _ => None,
    }
}

/// Modifier key transitions between two frames, as (keysym, pressed).
pub fn modifier_changes(before: Modifiers, now: Modifiers) -> Vec<(u32, bool)> {
    [
        (keysym::SHIFT_L, before.shift, now.shift),
        (keysym::CONTROL_L, before.ctrl, now.ctrl),
        (keysym::ALT_L, before.alt, now.alt),
    ]
    .into_iter()
    .filter(|(_, was, is)| was != is)
    .map(|(sym, _, is)| (sym, is))
    .collect()
}

/// Splits off what a frame must leave for the next one, so that a click,
/// Tab or shortcut that moves the focus shares no frame with typing: from that
/// event on when keys or text come before it, or else the events after
/// it when keys or text follow. A field takes the text of a frame only
/// while it holds the focus as it is laid out; with typing on both sides
/// of a click, a field above the one being typed in took the focus before
/// the latter read its letters, and letters vanished or went to the
/// previous field.
pub fn defer_after_focus_move(events: &mut Vec<Event>) -> Vec<Event> {
    // A shortcut such as Ctrl+K or Ctrl+Shift+T may open or focus a field
    // that exists only from the next frame on.
    let moves_focus = |event: &Event| match event {
        Event::PointerButton { pressed, .. } => *pressed,
        Event::Key { key: Key::Tab, pressed, .. } => *pressed,
        Event::Key { pressed: true, modifiers, .. } => modifiers.ctrl || modifiers.command || modifiers.alt,
        _ => false,
    };
    // Accents composed by an input method arrive as Ime events, not Text.
    let typed =
        |event: &Event| matches!(event, Event::Text(_) | Event::Key { .. } | Event::Paste(_) | Event::Ime(_));
    let Some(at) = events.iter().position(moves_focus) else { return Vec::new() };
    if events[..at].iter().any(typed) {
        return events.split_off(at);
    }
    if !events[at + 1..].iter().any(typed) {
        return Vec::new();
    }
    events.split_off(at + 1)
}

/// Tells when the release key asks for the keyboard back. A function key
/// counts on press; right Ctrl counts when let go with nothing typed since it
/// went down, so it still works as Ctrl in shortcuts.
#[derive(Debug, Default, Clone, Copy)]
pub struct ReleaseTap {
    armed: bool,
}

impl ReleaseTap {
    pub fn fires(&mut self, release_key: Key, event: &Event) -> bool {
        let tapped = matches!(release_key, Key::ControlRight);
        match event {
            Event::Key { key, pressed, repeat, .. } if *key == release_key => {
                if !tapped {
                    return *pressed;
                }
                if *pressed {
                    self.armed |= !repeat;
                    false
                } else {
                    std::mem::take(&mut self.armed)
                }
            }
            Event::Key { pressed: true, .. }
            | Event::Text(_)
            | Event::Copy
            | Event::Cut
            | Event::Paste(_) => {
                self.armed = false;
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui;

    #[test]
    fn shortcut_uses_lowercase_letter() {
        assert_eq!(shortcut_keysym(Key::C), Some(u32::from('c')));
        assert_eq!(shortcut_keysym(Key::Num5), Some(u32::from('5')));
        assert_eq!(shortcut_keysym(Key::Enter), None);
    }

    #[test]
    fn reports_only_changed_modifiers() {
        let ctrl = Modifiers { ctrl: true, ..Modifiers::NONE };
        assert_eq!(modifier_changes(Modifiers::NONE, ctrl), vec![(keysym::CONTROL_L, true)]);
        assert_eq!(modifier_changes(ctrl, ctrl), vec![]);
    }

    fn click(pressed: bool) -> Event {
        Event::PointerButton {
            pos: egui::pos2(10.0, 10.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn keys_after_a_click_wait_for_the_next_frame() {
        let text = |text: &str| Event::Text(text.into());
        let mut events = vec![text("a"), click(true), click(false), text("b")];
        assert_eq!(defer_after_focus_move(&mut events), vec![click(true), click(false), text("b")]);
        assert_eq!(events, vec![text("a")]);
        let mut events = vec![click(true), click(false), text("b")];
        assert_eq!(defer_after_focus_move(&mut events), vec![click(false), text("b")]);
        assert_eq!(events, vec![click(true)]);
        let mut tab = vec![key(Key::Tab, true), text("c"), key(Key::Tab, false)];
        assert_eq!(defer_after_focus_move(&mut tab), vec![text("c"), key(Key::Tab, false)]);
        let composed = Event::Ime(egui::ImeEvent::Commit("ç".into()));
        let mut ime = vec![click(true), click(false), composed.clone()];
        assert_eq!(defer_after_focus_move(&mut ime), vec![click(false), composed]);
        let ctrl_shift_t = Event::Key {
            key: Key::T,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND | Modifiers::SHIFT,
        };
        let mut shortcut = vec![ctrl_shift_t.clone(), text("srv")];
        assert_eq!(defer_after_focus_move(&mut shortcut), vec![text("srv")]);
        assert_eq!(shortcut, vec![ctrl_shift_t]);
        let mut alone = vec![click(true), click(false)];
        assert!(defer_after_focus_move(&mut alone).is_empty());
        assert_eq!(alone.len(), 2);
    }

    /// As `xdotool type` then `click` then `type` across the fields of the
    /// connection editor: text, a click on a field above, and more text,
    /// all in one frame, then the same down to a field below.
    #[test]
    fn fast_typing_across_clicks_loses_no_letter() {
        let ctx = egui::Context::default();
        let mut fields = [String::new(), String::new(), String::new()];
        let mut pending: Vec<Event> = Vec::new();
        let mut frame = |events: Vec<Event>, focus: Option<usize>| {
            let mut events = [std::mem::take(&mut pending), events].concat();
            pending = defer_after_focus_move(&mut events);
            let input = egui::RawInput { events, ..Default::default() };
            let mut places = [egui::Rect::NOTHING; 3];
            let mut output = ctx.run_ui(input, |ui| {
                for (index, field) in fields.iter_mut().enumerate() {
                    let response = ui.text_edit_singleline(field);
                    if focus == Some(index) {
                        response.request_focus();
                    }
                    places[index] = response.rect;
                }
            });
            output.textures_delta.clear();
            places
        };
        frame(vec![], None);
        let places = frame(vec![], Some(1));
        let click = |index: usize| {
            let at = places[index].center();
            let press = |pressed| Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            vec![Event::PointerMoved(at), press(true), press(false)]
        };
        let text = |text: &str| vec![Event::Text(text.into())];
        frame([text("tag"), click(0), text("192"), click(2), text("obs")].concat(), None);
        for _ in 0..4 {
            frame(vec![], None);
        }
        assert_eq!(fields, ["192", "tag", "obs"]);
    }

    /// Two fields, the first focused; a click on the second and a letter
    /// in the same frame put the letter in the first one.
    #[test]
    fn letter_typed_with_the_click_goes_to_the_clicked_field() {
        let ctx = egui::Context::default();
        let (mut first, mut second) = (String::new(), String::new());
        let mut pending: Vec<Event> = Vec::new();
        let mut frame = |events: Vec<Event>, focus_first: bool| {
            let mut events = [std::mem::take(&mut pending), events].concat();
            pending = defer_after_focus_move(&mut events);
            let input = egui::RawInput { events, ..Default::default() };
            let mut places = (egui::Rect::NOTHING, egui::Rect::NOTHING);
            let mut output = ctx.run_ui(input, |ui| {
                let a = ui.text_edit_singleline(&mut first);
                let b = ui.text_edit_singleline(&mut second);
                if focus_first {
                    a.request_focus();
                }
                places = (a.rect, b.rect);
            });
            output.textures_delta.clear();
            places
        };
        frame(vec![], true);
        let at = frame(vec![], false).1.center();
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(at), press(true), press(false), Event::Text("x".into())], false);
        frame(vec![], false);
        frame(vec![], false);
        assert_eq!((first.as_str(), second.as_str()), ("", "x"));
    }

    fn key(key: Key, pressed: bool) -> Event {
        Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Modifiers::NONE }
    }

    #[test]
    fn right_ctrl_releases_on_a_lone_tap() {
        let mut tap = ReleaseTap::default();
        assert!(!tap.fires(Key::ControlRight, &key(Key::ControlRight, true)));
        assert!(tap.fires(Key::ControlRight, &key(Key::ControlRight, false)));

        assert!(!tap.fires(Key::ControlRight, &key(Key::ControlRight, true)));
        assert!(!tap.fires(Key::ControlRight, &Event::Copy));
        assert!(!tap.fires(Key::ControlRight, &key(Key::ControlRight, false)));
    }

    #[test]
    fn function_key_releases_on_press() {
        let mut tap = ReleaseTap::default();
        assert!(tap.fires(Key::F9, &key(Key::F9, true)));
        assert!(!tap.fires(Key::F9, &key(Key::F9, false)));
        assert!(!tap.fires(Key::F9, &key(Key::ControlRight, false)));
    }
}
