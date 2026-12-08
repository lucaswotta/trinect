//! Mouse reports for programs that ask for them (modes 1000, 1002 and
//! 1003, in the 1006 SGR, 1005 UTF-8 or the original encoding), as xterm
//! sends them.

use alacritty_terminal::term::TermMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    /// Motion with no button held, in mode 1003.
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Press,
    Release,
    Motion,
}

/// Ctrl and Alt go to the program; Shift never reaches here, since it keeps
/// the selection local.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
}

/// Whether the program asked for the mouse at all.
pub fn wanted(mode: TermMode) -> bool {
    mode.intersects(TermMode::MOUSE_MODE)
}

/// Whether a motion is reported: with a button held in mode 1002, any
/// motion in mode 1003.
pub fn reports_motion(mode: TermMode, held: bool) -> bool {
    mode.contains(TermMode::MOUSE_MOTION) || (held && mode.contains(TermMode::MOUSE_DRAG))
}

/// The bytes of one event at the 0-based `column` and `line` of the
/// screen; `None` where the encoding cannot carry it, as a release of the
/// wheel or a column past 222 in the original encoding.
pub fn report(
    button: Button,
    kind: Kind,
    column: usize,
    line: usize,
    mods: Mods,
    mode: TermMode,
) -> Option<Vec<u8>> {
    let wheel = matches!(button, Button::WheelUp | Button::WheelDown);
    if wheel && kind == Kind::Release {
        return None;
    }
    let base = match button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
        Button::None => 3,
        Button::WheelUp => 64,
        Button::WheelDown => 65,
    };
    let motion = if kind == Kind::Motion { 32 } else { 0 };
    let mods = usize::from(mods.alt) * 8 + usize::from(mods.ctrl) * 16;
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if kind == Kind::Release { 'm' } else { 'M' };
        let code = base + motion + mods;
        return Some(format!("\x1b[<{code};{};{}{end}", column + 1, line + 1).into_bytes());
    }
    // The original encoding has one release for every button.
    let base = if kind == Kind::Release { 3 } else { base };
    let utf8 = mode.contains(TermMode::UTF8_MOUSE);
    let mut bytes = b"\x1b[M".to_vec();
    for value in [base + motion + mods, column + 1, line + 1] {
        let value = 32 + value;
        match (utf8, value) {
            (false, 0..=255) | (true, 0..=127) => bytes.push(value as u8),
            // Two UTF-8 bytes reach 2047, as in xterm.
            (true, 128..=2047) => bytes.extend(char::from_u32(value as u32)?.to_string().bytes()),
            _ => return None,
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLICK: TermMode = TermMode::MOUSE_REPORT_CLICK;

    #[test]
    fn sgr_reports_press_release_wheel_and_modifiers() {
        let sgr = CLICK.union(TermMode::SGR_MOUSE);
        let none = Mods::default();
        let report = |button, kind, mods| report(button, kind, 4, 9, mods, sgr).map(String::from_utf8);
        assert_eq!(report(Button::Left, Kind::Press, none), Some(Ok("\x1b[<0;5;10M".into())));
        assert_eq!(report(Button::Left, Kind::Release, none), Some(Ok("\x1b[<0;5;10m".into())));
        assert_eq!(
            report(Button::Right, Kind::Press, Mods { ctrl: true, alt: false }),
            Some(Ok("\x1b[<18;5;10M".into()))
        );
        assert_eq!(report(Button::WheelDown, Kind::Press, none), Some(Ok("\x1b[<65;5;10M".into())));
        assert_eq!(
            report(Button::Left, Kind::Motion, Mods { ctrl: false, alt: true }),
            Some(Ok("\x1b[<40;5;10M".into()))
        );
        assert_eq!(report(Button::None, Kind::Motion, none), Some(Ok("\x1b[<35;5;10M".into())));
        assert_eq!(report(Button::WheelUp, Kind::Release, none), None);
    }

    #[test]
    fn the_original_encoding_adds_32_and_releases_as_button_3() {
        assert_eq!(
            report(Button::Middle, Kind::Press, 0, 0, Mods::default(), CLICK),
            Some(b"\x1b[M!!!".to_vec())
        );
        assert_eq!(
            report(Button::Middle, Kind::Release, 1, 2, Mods::default(), CLICK),
            Some(b"\x1b[M#\"#".to_vec())
        );
        assert_eq!(
            report(Button::Left, Kind::Press, 222, 0, Mods::default(), CLICK),
            Some(b"\x1b[M \xff!".to_vec())
        );
        assert_eq!(report(Button::Left, Kind::Press, 223, 0, Mods::default(), CLICK), None);
        let utf8 = CLICK.union(TermMode::UTF8_MOUSE);
        assert_eq!(
            report(Button::Left, Kind::Press, 223, 0, Mods::default(), utf8),
            Some([b"\x1b[M ".as_slice(), "\u{100}".as_bytes(), b"!"].concat())
        );
    }

    #[test]
    fn motion_follows_the_mode() {
        assert!(!wanted(TermMode::empty()) && wanted(CLICK));
        assert!(!reports_motion(CLICK, true));
        assert!(reports_motion(TermMode::MOUSE_DRAG, true) && !reports_motion(TermMode::MOUSE_DRAG, false));
        assert!(reports_motion(TermMode::MOUSE_MOTION, false));
    }
}
