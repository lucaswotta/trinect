//! The screen tools: the image of a tab's VNC screen, the mouse and the
//! keyboard on it, and the tasks that let the AI work without asking at
//! each step.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};
use trinect_rfb::{Framebuffer, Input, Session, keysym};

use super::tools;
use crate::i18n::t;

pub const CAPTURE: &str = "tela_capturar";
pub const CLICK: &str = "tela_clicar";
pub const DRAG: &str = "tela_arrastar";
pub const SCROLL: &str = "tela_rolar";
pub const TYPE: &str = "tela_digitar";
pub const KEY: &str = "tela_tecla";

/// Width of the image when the AI gives none: enough to read a form.
pub const DEFAULT_WIDTH: u64 = 1280;
const MIN_WIDTH: u64 = 320;
/// Captures of one tab come at most this often: each costs the AI time
/// and tokens, and a loop of them would only repeat the screen.
pub const CAPTURE_GAP: Duration = Duration::from_secs(1);
const LEFT: u8 = 1;
const MIDDLE: u8 = 1 << 1;
const RIGHT: u8 = 1 << 2;
const WHEEL_UP: u8 = 1 << 3;
const WHEEL_DOWN: u8 = 1 << 4;
const DRAG_STEPS: u16 = 8;
const MAX_SCROLL: u64 = 20;

/// The screen of a tab the user let the AI see.
#[derive(Debug, Clone, Copy)]
pub struct Grant {
    /// Screen pixels per pixel of the last image: the AI points in the
    /// image it saw.
    pub scale: u16,
    pub last_capture: Option<Instant>,
}

impl Default for Grant {
    fn default() -> Self {
        Self { scale: 1, last_capture: None }
    }
}

/// The mouse or keyboard on the screen, in screen pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    Click { x: u16, y: u16, button: u8, double: bool },
    Drag { from: (u16, u16), to: (u16, u16) },
    Scroll { x: u16, y: u16, down: bool, times: u8 },
    Type(String),
    Keys { named: String, keysyms: Vec<u32> },
}

impl Control {
    /// The action as the question and the log show it.
    pub fn shown(&self) -> String {
        match self {
            Control::Click { x, y, double: false, .. } => t!("mcp-control-click", x = *x, y = *y),
            Control::Click { x, y, double: true, .. } => t!("mcp-control-double", x = *x, y = *y),
            Control::Drag { from, to } => {
                t!("mcp-control-drag", x = from.0, y = from.1, to_x = to.0, to_y = to.1)
            }
            Control::Scroll { x, y, down: true, times } => {
                t!("mcp-control-scroll-down", x = *x, y = *y, times = *times)
            }
            Control::Scroll { x, y, down: false, times } => {
                t!("mcp-control-scroll-up", x = *x, y = *y, times = *times)
            }
            Control::Type(text) => text.clone(),
            Control::Keys { named, .. } => named.clone(),
        }
    }

    pub fn send(&self, session: &Session) {
        let pointer = |x, y, buttons| session.send(Input::Pointer { x, y, buttons });
        match self {
            Control::Click { x, y, button, double } => {
                pointer(*x, *y, 0);
                for _ in 0..if *double { 2 } else { 1 } {
                    pointer(*x, *y, *button);
                    pointer(*x, *y, 0);
                }
            }
            Control::Drag { from, to } => {
                pointer(from.0, from.1, 0);
                pointer(from.0, from.1, LEFT);
                // Steps in between, as a hand moves: some apps start a drag
                // only after the pointer travels with the button down.
                for step in 1..=DRAG_STEPS {
                    let along = |a: u16, b: u16| {
                        let a = i32::from(a);
                        (a + (i32::from(b) - a) * i32::from(step) / i32::from(DRAG_STEPS)) as u16
                    };
                    pointer(along(from.0, to.0), along(from.1, to.1), LEFT);
                }
                pointer(to.0, to.1, 0);
            }
            Control::Scroll { x, y, down, times } => {
                let wheel = if *down { WHEEL_DOWN } else { WHEEL_UP };
                for _ in 0..*times {
                    pointer(*x, *y, wheel);
                    pointer(*x, *y, 0);
                }
            }
            Control::Type(text) => {
                for c in text.chars() {
                    let sym = if c == '\n' { keysym::RETURN } else { keysym::from_char(c) };
                    session.send(Input::Key { keysym: sym, down: true });
                    session.send(Input::Key { keysym: sym, down: false });
                }
            }
            Control::Keys { keysyms, .. } => {
                for &sym in keysyms {
                    session.send(Input::Key { keysym: sym, down: true });
                }
                for &sym in keysyms.iter().rev() {
                    session.send(Input::Key { keysym: sym, down: false });
                }
            }
        }
    }
}

/// The control a `tela_*` call asks for; `scale` turns the coordinates of
/// the last image into screen pixels, within `size`.
pub fn control(tool: &str, arguments: &Value, scale: u16, size: (u16, u16)) -> Result<Control, String> {
    let point = |x: &str, y: &str| -> Result<(u16, u16), String> {
        let coordinate = |name: &str, side: u16| {
            let value = arguments.get(name).and_then(Value::as_u64).ok_or_else(|| t!("mcp-screen-point"))?;
            let screen = value.saturating_mul(u64::from(scale));
            if screen >= u64::from(side) {
                return Err(t!("mcp-screen-outside", width = size.0 / scale, height = size.1 / scale));
            }
            Ok(screen as u16)
        };
        Ok((coordinate(x, size.0)?, coordinate(y, size.1)?))
    };
    Ok(match tool {
        CLICK => {
            let (x, y) = point("x", "y")?;
            let button = match tools::string_arg(arguments, "botao").unwrap_or("esquerdo") {
                "direito" => RIGHT,
                "meio" => MIDDLE,
                _ => LEFT,
            };
            let double = arguments.get("duplo").and_then(Value::as_bool).unwrap_or(false);
            Control::Click { x, y, button, double }
        }
        DRAG => Control::Drag { from: point("x", "y")?, to: point("ate_x", "ate_y")? },
        SCROLL => {
            let (x, y) = point("x", "y")?;
            let down = tools::string_arg(arguments, "direcao") != Some("cima");
            let times = arguments.get("vezes").and_then(Value::as_u64).unwrap_or(3).clamp(1, MAX_SCROLL);
            Control::Scroll { x, y, down, times: times as u8 }
        }
        TYPE => {
            let text = arguments.get("texto").and_then(Value::as_str).unwrap_or_default();
            if text.is_empty() {
                return Err(t!("mcp-text-missing"));
            }
            Control::Type(text.to_owned())
        }
        _ => {
            let named = tools::string_arg(arguments, "tecla").unwrap_or_default();
            let keysyms = key_combo(named).ok_or_else(|| t!("mcp-screen-key", key = named))?;
            Control::Keys { named: named.to_owned(), keysyms }
        }
    })
}

/// The keysyms of a combination such as `Ctrl+Alt+Del`, `F5` or `Enter`,
/// pressed in that order.
pub fn key_combo(text: &str) -> Option<Vec<u32>> {
    let keys: Option<Vec<u32>> = text.split('+').map(|key| named_key(key.trim())).collect();
    keys.filter(|keys| !keys.is_empty())
}

fn named_key(name: &str) -> Option<u32> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return Some(keysym::from_char(c));
    }
    let lower = name.to_ascii_lowercase();
    if let Some(number) = lower.strip_prefix('f').and_then(|number| number.parse::<u8>().ok()) {
        return (1..=24).contains(&number).then(|| keysym::function_key(number));
    }
    Some(match lower.as_str() {
        "ctrl" | "control" => keysym::CONTROL_L,
        "alt" => keysym::ALT_L,
        "shift" => keysym::SHIFT_L,
        "super" | "win" | "windows" | "meta" => keysym::SUPER_L,
        "enter" | "return" => keysym::RETURN,
        "tab" => keysym::TAB,
        "esc" | "escape" => keysym::ESCAPE,
        "backspace" => keysym::BACKSPACE,
        "del" | "delete" => keysym::DELETE,
        "ins" | "insert" => keysym::INSERT,
        "home" => keysym::HOME,
        "end" => keysym::END,
        "pageup" | "pgup" => keysym::PAGE_UP,
        "pagedown" | "pgdn" => keysym::PAGE_DOWN,
        "up" => keysym::UP,
        "down" => keysym::DOWN,
        "left" => keysym::LEFT,
        "right" => keysym::RIGHT,
        "space" => keysym::from_char(' '),
        "print" | "printscreen" => keysym::PRINT,
        "menu" => keysym::MENU,
        _ => return None,
    })
}

/// `largura_max` of a capture, within the image the AI can still read.
pub fn width_arg(arguments: &Value) -> u64 {
    arguments.get("largura_max").and_then(Value::as_u64).unwrap_or(DEFAULT_WIDTH).max(MIN_WIDTH)
}

/// The side of the square of screen pixels each image pixel averages,
/// for an image no wider than `max_width`.
pub fn step(screen_width: u16, max_width: u64) -> u16 {
    u64::from(screen_width).div_ceil(max_width.max(1)).clamp(1, u64::from(u16::MAX)) as u16
}

/// The screen as a PNG no wider than `max_width`, each pixel the average
/// of a square of the screen, and the side of that square.
pub fn capture(framebuffer: &Mutex<Framebuffer>, max_width: u64) -> Result<(Value, u16), String> {
    let (width, height, rgba) = {
        let fb = framebuffer.lock().unwrap_or_else(PoisonError::into_inner);
        (usize::from(fb.width()), usize::from(fb.height()), fb.rgba().to_vec())
    };
    if width == 0 || height == 0 {
        return Err(t!("mcp-screen-empty"));
    }
    let step = usize::from(step(width as u16, max_width));
    let (out_width, out_height) = (width.div_ceil(step), height.div_ceil(step));
    let mut rgb = Vec::with_capacity(out_width * out_height * 3);
    for block_y in 0..out_height {
        let rows = block_y * step..((block_y + 1) * step).min(height);
        for block_x in 0..out_width {
            let columns = block_x * step..((block_x + 1) * step).min(width);
            let mut sum = [0u32; 3];
            for row in rows.clone() {
                let line = &rgba[(row * width + columns.start) * 4..(row * width + columns.end) * 4];
                for pixel in line.as_chunks::<4>().0 {
                    for (total, &value) in sum.iter_mut().zip(pixel) {
                        *total += u32::from(value);
                    }
                }
            }
            let count = (rows.len() * columns.len()) as u32;
            rgb.extend(sum.map(|total| ((total + count / 2) / count) as u8));
        }
    }
    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, out_width as u32, out_height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
        writer.write_image_data(&rgb).map_err(|error| error.to_string())?;
        writer.finish().map_err(|error| error.to_string())?;
    }
    let sizes = json!({
        "largura": out_width,
        "altura": out_height,
        "largura_tela": width,
        "altura_tela": height,
    });
    let result = json!({ "content": [
        {
            "type": "image",
            "data": base64::engine::general_purpose::STANDARD.encode(&png_bytes),
            "mimeType": "image/png",
        },
        { "type": "text", "text": serde_json::to_string_pretty(&sizes).expect("plain JSON") },
    ]});
    Ok((result, step as u16))
}

/// What a task may use without asking at each step.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Uses {
    pub screen: bool,
    pub commands: bool,
    pub files: bool,
}

impl Uses {
    /// `usa` of `iniciar_tarefa`: some of `tela`, `comandos` and `arquivos`.
    pub fn from_arg(arguments: &Value) -> Result<Self, String> {
        let mut uses = Uses::default();
        for name in arguments.get("usa").and_then(Value::as_array).into_iter().flatten() {
            match name.as_str() {
                Some("tela") => uses.screen = true,
                Some("comandos") => uses.commands = true,
                Some("arquivos") => uses.files = true,
                _ => return Err(t!("mcp-task-uses")),
            }
        }
        if uses == Uses::default() {
            return Err(t!("mcp-task-uses"));
        }
        Ok(uses)
    }

    pub fn shown(self) -> String {
        let mut names = Vec::new();
        if self.screen {
            names.push(t!("mcp-task-uses-screen"));
        }
        if self.commands {
            names.push(t!("mcp-task-uses-commands"));
        }
        if self.files {
            names.push(t!("mcp-task-uses-files"));
        }
        names.join(", ")
    }
}

/// A piece of work the user let in once, whole.
#[derive(Debug, Clone)]
pub struct Task {
    pub description: String,
    pub uses: Uses,
    pub until: Instant,
    /// The user clicked or typed on the screen; "Continuar" gives control back.
    pub paused: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combinations_name_their_keys_in_order() {
        let keys = key_combo("Ctrl+Alt+Del").unwrap();
        assert_eq!(keys, vec![keysym::CONTROL_L, keysym::ALT_L, keysym::DELETE]);
        assert_eq!(key_combo("F5").unwrap(), vec![keysym::function_key(5)]);
        assert_eq!(key_combo("enter").unwrap(), vec![keysym::RETURN]);
        assert_eq!(key_combo("ctrl+c").unwrap(), vec![keysym::CONTROL_L, u32::from('c')]);
        assert_eq!(key_combo("Ctrl+Nada"), None);
        assert_eq!(key_combo(""), None);
    }

    #[test]
    fn points_come_in_image_pixels_and_stay_on_the_screen() {
        let click = control(CLICK, &json!({ "x": 100, "y": 50 }), 2, (1920, 1080)).unwrap();
        assert_eq!(click, Control::Click { x: 200, y: 100, button: LEFT, double: false });
        assert!(control(CLICK, &json!({ "x": 960, "y": 10 }), 2, (1920, 1080)).is_err(), "past the edge");
        assert!(control(CLICK, &json!({ "x": 10 }), 1, (1920, 1080)).is_err(), "no y");
        let right = control(CLICK, &json!({ "x": 1, "y": 1, "botao": "direito" }), 1, (10, 10)).unwrap();
        assert!(matches!(right, Control::Click { button: RIGHT, .. }));
    }

    #[test]
    fn a_capture_fits_the_width_asked() {
        let (result, step) = capture(&Mutex::new(Framebuffer::new(1920, 1080)), 1280).unwrap();
        assert_eq!(step, 2);
        let sizes: Value = serde_json::from_str(result["content"][1]["text"].as_str().unwrap()).unwrap();
        assert_eq!((sizes["largura"].as_u64(), sizes["altura"].as_u64()), (Some(960), Some(540)));
        assert_eq!(result["content"][0]["mimeType"], "image/png");
        assert!(capture(&Mutex::new(Framebuffer::new(0, 0)), 1280).is_err());
    }

    #[test]
    fn a_task_names_what_it_uses() {
        let uses = Uses::from_arg(&json!({ "usa": ["tela", "comandos"] })).unwrap();
        assert_eq!(uses, Uses { screen: true, commands: true, files: false });
        assert!(Uses::from_arg(&json!({ "usa": [] })).is_err());
        assert!(Uses::from_arg(&json!({ "usa": ["tudo"] })).is_err());
    }
}
