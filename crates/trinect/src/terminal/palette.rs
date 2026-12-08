//! Terminal colors: the theme's 16 colors and xterm's 240 others, with the
//! colors a program sets by OSC 4, 10 and 11 taking precedence.

use std::sync::{PoisonError, RwLock};

use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use eframe::egui::Color32;

/// The colors of the terminal theme chosen in the preferences.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerminalColors {
    pub ansi: [Rgb; 16],
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    pub selection: Color32,
}

pub const MATCH: Color32 = Color32::from_rgb(0x8a, 0x6d, 0x1f);
pub const CURRENT_MATCH: Color32 = Color32::from_rgb(0xe0, 0x9a, 0x2a);
pub const CURRENT_MATCH_TEXT: Color32 = Color32::BLACK;

/// Process-wide like the language: the emulator answers color queries from
/// the SSH tasks, outside the frame that knows the preferences.
static CURRENT: RwLock<Option<TerminalColors>> = RwLock::new(None);

pub fn set_current(colors: TerminalColors) {
    *CURRENT.write().unwrap_or_else(PoisonError::into_inner) = Some(colors);
}

/// The chosen theme, or Trinect's own before the preferences are read.
pub fn current() -> TerminalColors {
    let chosen = *CURRENT.read().unwrap_or_else(PoisonError::into_inner);
    chosen.unwrap_or_else(|| crate::theme::TerminalTheme::builtin()[0].colors())
}

const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

impl TerminalColors {
    /// The default color of palette entry `index`, as `Colors` numbers
    /// them: 0..=255 indexed, then foreground, background, cursor, dim
    /// colors, bright and dim foreground.
    pub fn default_rgb(&self, index: usize) -> Rgb {
        const CUBE: [u8; 6] = [0, 95, 135, 175, 215, 255];
        match index {
            0..=15 => self.ansi[index],
            16..=231 => {
                let cube = index - 16;
                rgb(CUBE[cube / 36], CUBE[cube / 6 % 6], CUBE[cube % 6])
            }
            232..=255 => {
                let level = 8 + 10 * (index - 232) as u8;
                rgb(level, level, level)
            }
            _ if index == NamedColor::Background as usize => self.background,
            _ if index == NamedColor::Foreground as usize => self.foreground,
            _ if index == NamedColor::Cursor as usize => self.cursor,
            _ if index == NamedColor::BrightForeground as usize => self.ansi[15],
            _ if index == NamedColor::DimForeground as usize => dim(self.foreground),
            // DimBlack..=DimWhite follow Cursor.
            _ => match index.checked_sub(NamedColor::DimBlack as usize) {
                Some(offset) if offset < 8 => dim(self.ansi[offset]),
                _ => self.foreground,
            },
        }
    }

    pub fn lookup(&self, colors: &Colors, index: usize) -> Rgb {
        colors[index].unwrap_or_else(|| self.default_rgb(index))
    }

    /// The color a cell is drawn with; bold makes the eight basic colors
    /// bright and dim darkens them, as xterm does.
    pub fn resolve(&self, colors: &Colors, color: Color, flags: Flags) -> Color32 {
        let index = match color {
            Color::Spec(spec) => return to_color32(spec),
            Color::Named(named) => named as usize,
            Color::Indexed(index) => usize::from(index),
        };
        let index = match index {
            0..=7 if flags.contains(Flags::DIM) => NamedColor::DimBlack as usize + index,
            0..=7 if flags.contains(Flags::BOLD) => index + 8,
            _ if index == NamedColor::Foreground as usize && flags.contains(Flags::DIM) => {
                NamedColor::DimForeground as usize
            }
            _ => index,
        };
        to_color32(self.lookup(colors, index))
    }
}

/// The contrast WCAG asks of normal text (AA).
const MIN_CONTRAST: f32 = 4.5;

/// `fg`, moved toward black or white just enough to reach
/// [`MIN_CONTRAST`] on `bg`. A program picks ANSI pairs, such as `ls`
/// with blue on green for a folder open to all, without knowing the theme,
/// and a dark theme may leave them unreadable.
pub fn readable(fg: Color32, bg: Color32) -> Color32 {
    if contrast(fg, bg) >= MIN_CONTRAST {
        return fg;
    }
    let target = if contrast(Color32::WHITE, bg) >= contrast(Color32::BLACK, bg) {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    // The least blend that reaches the contrast keeps the hue in sight.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..12 {
        let middle = (low + high) / 2.0;
        if contrast(fg.lerp_to_gamma(target, middle), bg) >= MIN_CONTRAST {
            high = middle;
        } else {
            low = middle;
        }
    }
    fg.lerp_to_gamma(target, high)
}

fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Relative luminance as WCAG defines it.
fn luminance(color: Color32) -> f32 {
    let linear = |channel: u8| {
        let value = f32::from(channel) / 255.0;
        if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
}

fn dim(color: Rgb) -> Rgb {
    let scale = |channel: u8| (u16::from(channel) * 2 / 3) as u8;
    rgb(scale(color.r), scale(color.g), scale(color.b))
}

pub fn to_color32(color: Rgb) -> Color32 {
    Color32::from_rgb(color.r, color.g, color.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme() -> TerminalColors {
        crate::theme::TerminalTheme::builtin()[0].colors()
    }

    #[test]
    fn indexed_palette_matches_xterm() {
        let theme = theme();
        assert_eq!(theme.default_rgb(16), rgb(0, 0, 0));
        assert_eq!(theme.default_rgb(196), rgb(255, 0, 0));
        assert_eq!(theme.default_rgb(231), rgb(255, 255, 255));
        assert_eq!(theme.default_rgb(232), rgb(8, 8, 8));
        assert_eq!(theme.default_rgb(255), rgb(238, 238, 238));
    }

    #[test]
    fn bold_brightens_and_programs_override() {
        let theme = theme();
        let mut colors = Colors::default();
        let red = Color::Named(NamedColor::Red);
        assert_eq!(theme.resolve(&colors, red, Flags::BOLD), to_color32(theme.ansi[9]));
        assert_eq!(theme.resolve(&colors, red, Flags::DIM), to_color32(dim(theme.ansi[1])));
        colors[NamedColor::Background] = Some(rgb(1, 2, 3));
        assert_eq!(
            theme.resolve(&colors, Color::Named(NamedColor::Background), Flags::empty()),
            Color32::from_rgb(1, 2, 3)
        );
    }

    #[test]
    fn unreadable_pairs_get_enough_contrast() {
        // `ls` on a folder open to all: blue on green.
        let (blue, green) = (Color32::from_rgb(0x00, 0x37, 0xda), Color32::from_rgb(0x13, 0xa1, 0x0e));
        assert!(contrast(blue, green) < MIN_CONTRAST);
        let fixed = readable(blue, green);
        assert!(contrast(fixed, green) >= MIN_CONTRAST, "{fixed:?}");
        // Dark text on a light background goes darker, not lighter.
        let yellow = Color32::from_rgb(0xf9, 0xf1, 0xa5);
        let gray = Color32::from_rgb(0x9a, 0x9a, 0x9a);
        let fixed = readable(gray, yellow);
        assert!(contrast(fixed, yellow) >= MIN_CONTRAST);
        assert!(fixed.r() < gray.r());
        // A readable pair is left as the program chose it.
        let white = Color32::from_rgb(0xcc, 0xcc, 0xcc);
        assert_eq!(readable(white, Color32::BLACK), white);
    }
}
