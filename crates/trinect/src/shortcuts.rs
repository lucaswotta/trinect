//! Shortcuts the user can change in the settings: each action has a
//! default, and the preferences keep only the ones changed, as text like
//! "Ctrl+Shift+K".

use std::collections::BTreeMap;
use std::sync::Arc;

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};

use crate::i18n::t;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Action {
    Search,
    New,
    /// "Open a connection", over any tab.
    Open,
    Sidebar,
    Undo,
    SelectAll,
    Edit,
    Cycle,
    Settings,
    /// The shown session tab into a window of its own.
    Detach,
}

impl Action {
    pub const ALL: [Action; 10] = [
        Self::Search,
        Self::New,
        Self::Open,
        Self::Sidebar,
        Self::Undo,
        Self::SelectAll,
        Self::Edit,
        Self::Cycle,
        Self::Settings,
        Self::Detach,
    ];

    /// Name of the action in the preferences file.
    pub fn id(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::New => "new",
            Self::Open => "open",
            Self::Sidebar => "sidebar",
            Self::Undo => "undo",
            Self::SelectAll => "select-all",
            Self::Edit => "edit",
            Self::Cycle => "cycle",
            Self::Settings => "settings",
            Self::Detach => "detach",
        }
    }

    pub fn default_combo(self) -> KeyboardShortcut {
        let ctrl = |key| KeyboardShortcut::new(Modifiers::COMMAND, key);
        match self {
            Self::Search => ctrl(Key::K),
            Self::New => ctrl(Key::N),
            // As the new tab of a terminal: Ctrl+T alone belongs to the
            // remote shell.
            Self::Open => KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::T),
            Self::Sidebar => ctrl(Key::B),
            Self::Undo => ctrl(Key::Z),
            Self::SelectAll => ctrl(Key::A),
            Self::Edit => KeyboardShortcut::new(Modifiers::NONE, Key::F2),
            Self::Cycle => KeyboardShortcut::new(Modifiers::NONE, Key::F6),
            Self::Settings => KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::ALT, Key::S),
            // Ctrl+N alone is "New connection".
            Self::Detach => KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::N),
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Search => t!("shortcut-search"),
            Self::New => t!("shortcut-new"),
            Self::Open => t!("shortcut-open"),
            Self::Sidebar => t!("shortcut-sidebar"),
            Self::Undo => t!("shortcut-undo"),
            Self::SelectAll => t!("shortcut-select-all"),
            Self::Edit => t!("shortcut-edit"),
            Self::Cycle => t!("shortcut-cycle"),
            Self::Settings => t!("shortcut-settings"),
            Self::Detach => t!("shortcut-detach"),
        }
    }

    pub fn group(self) -> String {
        match self {
            Self::Search | Self::New | Self::Open | Self::Sidebar | Self::Undo | Self::Settings => {
                t!("shortcut-group-general")
            }
            Self::SelectAll | Self::Edit => t!("shortcut-group-catalog"),
            Self::Cycle | Self::Detach => t!("shortcut-group-sessions"),
        }
    }
}

/// "Ctrl+Shift+K": Ctrl, Alt and Shift in that order, then the key as
/// `egui::Key::name` writes it.
pub fn format(combo: KeyboardShortcut) -> String {
    let mods = combo.modifiers;
    let mut parts = Vec::new();
    if mods.command || mods.ctrl {
        parts.push("Ctrl");
    }
    if mods.alt {
        parts.push("Alt");
    }
    if mods.shift {
        parts.push("Shift");
    }
    // "Ctrl+," as the mockup writes it; Plus keeps its name, the
    // separator being "+".
    let key = combo.logical_key;
    parts.push(if key == Key::Plus { key.name() } else { key.symbol_or_name() });
    parts.join("+")
}

pub fn parse(text: &str) -> Option<KeyboardShortcut> {
    let (mods, key) = text.rsplit_once('+').unwrap_or(("", text));
    let mut modifiers = Modifiers::NONE;
    for part in mods.split('+').filter(|part| !part.is_empty()) {
        match part {
            "Ctrl" => modifiers |= Modifiers::COMMAND,
            "Alt" => modifiers |= Modifiers::ALT,
            "Shift" => modifiers |= Modifiers::SHIFT,
            _ => return None,
        }
    }
    Some(KeyboardShortcut::new(modifiers, Key::from_name(key)?))
}

/// The shortcut of each action, the defaults overlaid by the changed ones.
#[derive(Debug, Clone, PartialEq)]
pub struct Shortcuts(BTreeMap<Action, KeyboardShortcut>);

impl Shortcuts {
    /// A changed one that does not parse, or that another action already
    /// has, keeps its default.
    pub fn from_prefs(changed: &BTreeMap<String, String>) -> Self {
        let mut map: BTreeMap<Action, KeyboardShortcut> = Action::ALL
            .into_iter()
            .map(|action| {
                let combo = changed.get(action.id()).and_then(|text| parse(text));
                (action, combo.unwrap_or_else(|| action.default_combo()))
            })
            .collect();
        for action in Action::ALL {
            let doubled = map.iter().any(|(other, used)| *other != action && same(*used, map[&action]));
            if doubled && changed.contains_key(action.id()) {
                map.insert(action, action.default_combo());
            }
        }
        Self(map)
    }

    pub fn get(&self, action: Action) -> KeyboardShortcut {
        self.0[&action]
    }

    /// The key of `action` as the hints write it, "Ctrl+K".
    pub fn text(&self, action: Action) -> String {
        format(self.get(action))
    }

    /// The other action that already answers to `combo`.
    pub fn owner(&self, combo: KeyboardShortcut, except: Action) -> Option<Action> {
        self.0
            .iter()
            .find(|(action, used)| **action != except && same(**used, combo))
            .map(|(action, _)| *action)
    }
}

fn same(a: KeyboardShortcut, b: KeyboardShortcut) -> bool {
    format(a) == format(b)
}

/// Why a combination cannot be, or should not be, a shortcut.
#[derive(Debug, Clone, PartialEq)]
pub enum Check {
    Free,
    /// Another action has it; the user may swap the two.
    Conflict(Action),
    /// The key that gives the keyboard back to this machine.
    ReleaseKey,
    /// Typing, moving around or a fixed key of the app; refused.
    Fixed,
    /// Kept, with a warning: the system takes it first.
    System,
    /// Kept, with a warning: with the remote screen captured it goes there.
    CtrlAlt,
}

/// Taken by the desktop before any app sees them.
const SYSTEM: [&str; 8] = [
    "Alt+Tab",
    "Alt+F4",
    "Ctrl+Alt+Delete",
    "Ctrl+Alt+T",
    "Ctrl+Alt+L",
    "Alt+F2",
    "Ctrl+Alt+F1",
    "Ctrl+Alt+F2",
];

pub fn check(shortcuts: &Shortcuts, action: Action, combo: KeyboardShortcut, release_key: Key) -> Check {
    let mods = combo.modifiers;
    let key = combo.logical_key;
    let function_key = format!("{key:?}").strip_prefix('F').is_some_and(|n| n.parse::<u8>().is_ok());
    let ctrl = mods.command || mods.ctrl;
    if mods.is_none() && key == release_key {
        return Check::ReleaseKey;
    }
    // Without Ctrl or Alt a letter or a navigation key would stop typing
    // and moving through lists; Ctrl+1 to 9 pick the session.
    let digit = matches!(
        key,
        Key::Num1
            | Key::Num2
            | Key::Num3
            | Key::Num4
            | Key::Num5
            | Key::Num6
            | Key::Num7
            | Key::Num8
            | Key::Num9
    );
    let fixed_key = matches!(
        key,
        Key::Escape
            | Key::Enter
            | Key::Tab
            | Key::Delete
            | Key::Backspace
            | Key::ArrowUp
            | Key::ArrowDown
            | Key::ArrowLeft
            | Key::ArrowRight
            | Key::Home
            | Key::End
            | Key::Space
    );
    if fixed_key || (!function_key && !ctrl && !mods.alt) || (digit && ctrl && !mods.alt && !mods.shift) {
        return Check::Fixed;
    }
    if let Some(other) = shortcuts.owner(combo, action) {
        return Check::Conflict(other);
    }
    let text = format(combo);
    if SYSTEM.contains(&text.as_str()) {
        Check::System
    } else if ctrl && mods.alt {
        Check::CtrlAlt
    } else {
        Check::Free
    }
}

/// Gives `action` the combination, and in a swap the old one of `action`
/// to the other; defaults are not written to the file.
pub fn assign(changed: &mut BTreeMap<String, String>, action: Action, combo: KeyboardShortcut) {
    let current = Shortcuts::from_prefs(changed);
    if let Some(other) = current.owner(combo, action) {
        set(changed, other, current.get(action));
    }
    set(changed, action, combo);
}

fn set(changed: &mut BTreeMap<String, String>, action: Action, combo: KeyboardShortcut) {
    if same(combo, action.default_combo()) {
        changed.remove(action.id());
    } else {
        changed.insert(action.id().to_string(), format(combo));
    }
}

/// Makes `shortcuts` the ones `pressed` answers to.
pub fn set_current(ctx: &egui::Context, shortcuts: Shortcuts) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique("shortcuts"), Arc::new(shortcuts)));
}

/// The shortcuts in use; the defaults before the app sets them.
pub fn current(ctx: &egui::Context) -> Arc<Shortcuts> {
    ctx.data(|data| data.get_temp::<Arc<Shortcuts>>(egui::Id::unique("shortcuts")))
        .unwrap_or_else(|| Arc::new(Shortcuts::from_prefs(&BTreeMap::new())))
}

impl Shortcuts {
    /// Consumes the key press of `action`, if it came this frame.
    pub fn pressed(&self, input: &mut egui::InputState, action: Action) -> bool {
        input.consume_shortcut(&self.get(action))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn combo(text: &str) -> KeyboardShortcut {
        parse(text).unwrap_or_else(|| panic!("{text} parses"))
    }

    #[test]
    fn hints_write_the_changed_key() {
        let changed = BTreeMap::from([("search".to_string(), "Ctrl+J".to_string())]);
        let shortcuts = Shortcuts::from_prefs(&changed);
        assert_eq!(shortcuts.text(Action::Search), "Ctrl+J");
        assert_eq!(shortcuts.text(Action::Edit), "F2");
    }

    #[test]
    fn text_goes_and_comes_back() {
        for text in ["Ctrl+K", "Ctrl+Alt+Shift+F5", "F6", "Alt+,", "Ctrl+Plus", "Ctrl+Shift+PageUp"] {
            assert_eq!(format(combo(text)), text);
        }
        assert_eq!(parse("Hyper+K"), None);
        assert_eq!(parse("Ctrl+Nothing"), None);
        assert_eq!(parse("Alt+Comma"), parse("Alt+,"), "files written before keep their key");
    }

    #[test]
    fn a_taken_combination_is_a_conflict_and_assign_swaps() {
        let mut changed = BTreeMap::new();
        let shortcuts = Shortcuts::from_prefs(&changed);
        assert_eq!(
            check(&shortcuts, Action::Search, combo("Ctrl+N"), Key::ControlRight),
            Check::Conflict(Action::New)
        );
        assign(&mut changed, Action::Search, combo("Ctrl+N"));
        let swapped = Shortcuts::from_prefs(&changed);
        assert_eq!(format(swapped.get(Action::Search)), "Ctrl+N");
        assert_eq!(format(swapped.get(Action::New)), "Ctrl+K");
        // Back to the defaults, nothing is left in the file.
        assign(&mut changed, Action::Search, combo("Ctrl+K"));
        assert!(changed.is_empty(), "{changed:?}");
    }

    #[test]
    fn fixed_reserved_and_release_keys() {
        let shortcuts = Shortcuts::from_prefs(&BTreeMap::new());
        let of = |text| check(&shortcuts, Action::Search, combo(text), Key::F9);
        assert_eq!(of("Escape"), Check::Fixed);
        assert_eq!(of("K"), Check::Fixed);
        assert_eq!(of("Ctrl+3"), Check::Fixed);
        assert_eq!(of("Ctrl+ArrowUp"), Check::Fixed);
        assert_eq!(of("F9"), Check::ReleaseKey);
        assert_eq!(of("Alt+F4"), Check::System);
        assert_eq!(of("Ctrl+Alt+K"), Check::CtrlAlt);
        assert_eq!(of("F7"), Check::Free);
        assert_eq!(of("Ctrl+Shift+K"), Check::Free);
    }

    #[test]
    fn a_broken_or_doubled_file_keeps_the_defaults() {
        let changed = BTreeMap::from([
            ("search".to_string(), "Ctrl+Nope".to_string()),
            ("undo".to_string(), "Ctrl+B".to_string()),
        ]);
        let shortcuts = Shortcuts::from_prefs(&changed);
        assert_eq!(format(shortcuts.get(Action::Search)), "Ctrl+K");
        assert_eq!(format(shortcuts.get(Action::Undo)), "Ctrl+Z");
    }
}
