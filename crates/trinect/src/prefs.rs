//! App preferences, in their own TOML file next to the catalog.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::catalog::write_atomically;
use crate::i18n::t;
use crate::theme::{self, AppTheme, TerminalTheme};
use crate::{session_layout, style};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub language: Language,
    /// Name of the app theme: a built-in one or `theme::CUSTOM`.
    pub theme: String,
    pub terminal_theme: String,
    /// Name of the key that gives the keyboard back to this machine, as
    /// `egui::Key::name` writes it ("ControlRight", "Pause").
    pub release_key: String,
    /// Tight JPEG quality 0..=9; `None` keeps Tight lossless.
    pub jpeg_quality: Option<u8>,
    /// Tight and ZRLE compression 0..=9; `None` leaves it to the server.
    pub compress_level: Option<u8>,
    pub auto_reconnect: bool,
    /// Host name, uptime and disk read once after the SSH login, for the
    /// session header.
    pub machine_summary: bool,
    /// "Abrir todas" with more connections than this asks first; 0 never
    /// asks.
    pub open_many_ask_above: usize,
    /// Debug records of the connections in the log file, from the next
    /// start; `RUST_LOG` overrides it.
    pub verbose_log: bool,
    pub thumbnail_quality: ThumbnailQuality,
    /// `None` uses Trinect's own file in the config folder.
    pub known_hosts: Option<PathBuf>,
    /// What an SSH host key never seen does; a group of the catalog may
    /// say otherwise (`GroupCredential::host_keys`).
    pub host_keys: HostKeys,
    /// The one switch of `host_keys` to "accept-new", at the first start of
    /// 1.2.0, ran. Files of earlier versions lack it and wrote "ask" whether
    /// or not anyone chose it; "ask" chosen after the switch stays.
    #[serde(default)]
    pub host_keys_switched: bool,
    /// Where relative key files of the connections are taken from; `None`
    /// is `~/.ssh`.
    pub ssh_keys_dir: Option<PathBuf>,
    /// Family of an installed monospace font; `None` is egui's own.
    pub terminal_font: Option<String>,
    pub terminal_font_size: f32,
    /// Lines of terminal history kept above the screen.
    pub terminal_scrollback: usize,
    /// The colors of "Personalizado", always named `theme::CUSTOM`.
    pub custom_theme: AppTheme,
    /// The app themes of earlier versions, read once by `migrated`.
    #[serde(rename = "app_themes", skip_serializing)]
    pub legacy_app_themes: Vec<AppTheme>,
    pub terminal_themes: Vec<TerminalTheme>,
    /// Shortcuts changed from their defaults, by action id
    /// (`shortcuts::Action::id`), as "Ctrl+Shift+K".
    pub shortcuts: BTreeMap<String, String>,
    pub layout: Layout,
    /// Size of the interface in percent, one of `UI_SCALES`.
    pub ui_scale: u16,
    /// The layout a connection keeps ("Fixar layout desta conexão"), by
    /// connection id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pinned_layouts: BTreeMap<String, PinnedLayout>,
    /// The widths and heights a session of each connection had when it
    /// closed, by connection id, after a divider was moved; the next
    /// session of it opens with them.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub column_layouts: BTreeMap<String, Layout>,
    /// Where the session window of each connection was when it closed, by
    /// connection id; the next window of it opens there.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub window_places: BTreeMap<String, WindowPlace>,
    /// Ask GitHub for a newer release when the app opens, once a day.
    pub update_check: bool,
    pub update_channel: crate::update::Channel,
    /// Unix seconds of the last check at opening.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_checked: Option<u64>,
    pub mcp: McpPrefs,
}

/// "IA (MCP)": what an AI client may do through `trinect mcp`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpPrefs {
    /// Off, the window opens no channel and `trinect mcp` exits.
    pub enabled: bool,
    /// Ids of the teams whose connections the AI may see and open; the
    /// others stay out.
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub teams: std::collections::BTreeSet<String>,
    /// Commands `executar_comando` runs without asking, one per line as
    /// typed in the settings: the first words of a command that reads only.
    pub read_commands: Vec<String>,
    /// The AI may ask to see and control screens (VNC). Apart from the
    /// rest: a screen can show customers' personal data, and the image
    /// goes to the AI's provider.
    pub screen: bool,
    /// How long a task the user let in lasts, in minutes.
    pub task_minutes: u32,
}

impl Default for McpPrefs {
    fn default() -> Self {
        let read = [
            "df",
            "uptime",
            "ls",
            "cat",
            "head",
            "tail",
            "grep",
            "ps",
            "free",
            "journalctl",
            "systemctl status", // shell
        ];
        Self {
            enabled: false,
            teams: Default::default(),
            read_commands: read.map(str::to_owned).to_vec(),
            screen: false,
            task_minutes: 15,
        }
    }
}

/// A session window in interface points: its size, and its place on the
/// desktop when the platform tells (not on Wayland).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowPlace {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub width: f32,
    pub height: f32,
}

/// The columns a connection opens with when its layout is pinned.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PinnedLayout {
    /// SFTP, VNC and SSH minimized.
    pub minimized: [bool; 3],
    pub layout: Layout,
}

/// The columns every new session opens with: SFTP and SSH widths side by
/// side and their heights stacked; VNC takes the rest.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub sftp_width: f32,
    pub ssh_width: f32,
    pub sftp_height: f32,
    pub ssh_height: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            sftp_width: style::COLUMN_SIDE,
            ssh_width: style::COLUMN_TERMINAL,
            sftp_height: session_layout::ROW_DEFAULT[0],
            ssh_height: session_layout::ROW_DEFAULT[2],
        }
    }
}

/// `terminal_theme` that takes the colors of the app theme.
pub const FOLLOW_APP: &str = "follow";

/// Widest a side column may be set, which the window may still narrow.
pub const LAYOUT_WIDTH_MAX: f32 = 1200.0;

impl Layout {
    /// The widths, by position SFTP, VNC, SSH, within their useful minimum
    /// and `LAYOUT_WIDTH_MAX`; VNC is 0, the rest of the window.
    pub fn widths(&self) -> [f32; 3] {
        let width =
            |value: f32, position: usize| value.clamp(session_layout::COLUMN_MIN[position], LAYOUT_WIDTH_MAX);
        [width(self.sftp_width, 0), 0.0, width(self.ssh_width, 2)]
    }

    /// The stacked heights, by position, within `ROW_MIN..=ROW_MAX`.
    pub fn heights(&self) -> [f32; 3] {
        let height = |value: f32| value.clamp(session_layout::ROW_MIN, session_layout::ROW_MAX);
        [height(self.sftp_height), 0.0, height(self.ssh_height)]
    }
}

/// Sizes of the interface offered, in percent.
pub const UI_SCALES: [u16; 4] = [90, 100, 110, 125];

pub const FONT_SIZES: std::ops::RangeInclusive<f32> = 8.0..=32.0;
pub const SCROLLBACK_LINES: std::ops::RangeInclusive<usize> = 0..=100_000;
pub const OPEN_MANY_ASK: std::ops::RangeInclusive<usize> = 0..=1000;

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: Language::System,
            theme: theme::DARK.into(),
            terminal_theme: FOLLOW_APP.into(),
            release_key: egui::Key::ControlRight.name().to_string(),
            jpeg_quality: None,
            compress_level: None,
            auto_reconnect: true,
            machine_summary: true,
            open_many_ask_above: 10,
            verbose_log: false,
            thumbnail_quality: ThumbnailQuality::Low,
            known_hosts: None,
            host_keys: HostKeys::AcceptNew,
            host_keys_switched: true,
            ssh_keys_dir: None,
            terminal_font: None,
            terminal_font_size: 14.0,
            terminal_scrollback: 10_000,
            custom_theme: theme::custom_default(),
            legacy_app_themes: Vec::new(),
            terminal_themes: Vec::new(),
            shortcuts: BTreeMap::new(),
            layout: Layout::default(),
            ui_scale: 100,
            pinned_layouts: BTreeMap::new(),
            column_layouts: BTreeMap::new(),
            window_places: BTreeMap::new(),
            update_check: true,
            update_channel: crate::update::Channel::Stable,
            update_checked: None,
            mcp: McpPrefs::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    /// Portuguese on a Portuguese system, English on any other.
    #[serde(rename = "system")]
    System,
    #[serde(rename = "pt-BR")]
    PtBr,
    #[serde(rename = "en")]
    En,
}

impl Language {
    pub const ALL: [Language; 3] = [Language::System, Language::PtBr, Language::En];

    pub fn label(self) -> String {
        match self {
            Language::System => t!("language-system"),
            Language::PtBr => t!("language-pt-br"),
            Language::En => t!("language-en"),
        }
    }
}

/// "Chave de host nova": an SSH host key never seen is asked about or, as
/// `StrictHostKeyChecking=accept-new`, recorded without asking. A key
/// that differs from the recorded one is refused either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HostKeys {
    Ask,
    AcceptNew,
}

impl HostKeys {
    pub const ALL: [HostKeys; 2] = [HostKeys::Ask, HostKeys::AcceptNew];

    pub fn label(self) -> String {
        match self {
            HostKeys::Ask => t!("host-keys-ask"),
            HostKeys::AcceptNew => t!("host-keys-accept-new"),
        }
    }

    /// The group's choice, when it has one, over the preference.
    pub fn accept_new(preference: HostKeys, group: Option<HostKeys>) -> bool {
        group.unwrap_or(preference) == HostKeys::AcceptNew
    }
}

/// Picture quality of the grid thumbnails: what the server is asked for
/// and how far this client shrinks the screen before drawing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThumbnailQuality {
    Minimal,
    Low,
    Medium,
    High,
}

/// Server and client settings behind a [`ThumbnailQuality`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThumbnailParams {
    /// Tight JPEG quality 0..=9.
    pub jpeg_quality: u8,
    /// Tight and ZRLE compression 0..=9.
    pub compress_level: u8,
    /// Widest thumbnail kept in memory, in pixels.
    pub max_width: u16,
}

impl ThumbnailQuality {
    pub const ALL: [ThumbnailQuality; 4] =
        [ThumbnailQuality::Minimal, ThumbnailQuality::Low, ThumbnailQuality::Medium, ThumbnailQuality::High];

    pub fn label(self) -> String {
        match self {
            ThumbnailQuality::Minimal => t!("quality-minimal"),
            ThumbnailQuality::Low => t!("quality-low"),
            ThumbnailQuality::Medium => t!("quality-medium"),
            ThumbnailQuality::High => t!("quality-high"),
        }
    }

    pub fn params(self) -> ThumbnailParams {
        let (jpeg_quality, compress_level, max_width) = match self {
            ThumbnailQuality::Minimal => (0, 9, 240),
            ThumbnailQuality::Low => (2, 9, 360),
            ThumbnailQuality::Medium => (5, 6, 480),
            ThumbnailQuality::High => (8, 3, 800),
        };
        ThumbnailParams { jpeg_quality, compress_level, max_width }
    }
}

/// Keys offered for releasing the keyboard: ones remote desktops rarely
/// need. F8 is out: full-screen applications often bind
/// it to an action of their own, such as "Cancel".
pub const RELEASE_KEYS: [egui::Key; 6] = [
    egui::Key::ControlRight,
    egui::Key::F9,
    egui::Key::F10,
    egui::Key::F11,
    egui::Key::F12,
    egui::Key::Pause,
];

/// The name of a release key as the interface writes it.
pub fn release_key_label(key: egui::Key) -> String {
    match key {
        egui::Key::ControlRight => crate::i18n::t!("key-control-right"),
        key => key.name().to_string(),
    }
}

impl Preferences {
    /// Only one of `RELEASE_KEYS`: a letter edited into the file would
    /// stop reaching the remote screen, and the old default F8 becomes the
    /// right Ctrl.
    pub fn release_key(&self) -> egui::Key {
        egui::Key::from_name(&self.release_key)
            .filter(|key| RELEASE_KEYS.contains(key))
            .unwrap_or(egui::Key::ControlRight)
    }

    /// Size and history within their ranges, whatever the file says.
    pub fn terminal(&self) -> crate::terminal::TerminalSettings {
        let size = if self.terminal_font_size.is_finite() { self.terminal_font_size } else { 14.0 };
        crate::terminal::TerminalSettings {
            font_size: size.clamp(*FONT_SIZES.start(), *FONT_SIZES.end()),
            scrollback: self.terminal_scrollback.min(*SCROLLBACK_LINES.end()),
        }
    }

    /// The zoom of the interface, `ui_scale` within the sizes offered.
    pub fn zoom(&self) -> f32 {
        let scale = if UI_SCALES.contains(&self.ui_scale) { self.ui_scale } else { 100 };
        f32::from(scale) / 100.0
    }

    /// Built-in app themes, then the user's.
    /// The defaults, keeping the themes the user made, as "Restore
    /// default settings" does; the catalog, the vault and the known hosts
    /// live in other files.
    pub fn restored(&self) -> Self {
        Self {
            custom_theme: self.custom_theme.clone(),
            terminal_themes: self.terminal_themes.clone(),
            ..Self::default()
        }
    }

    /// The built-in app themes, then "Personalizado".
    pub fn app_themes(&self) -> Vec<AppTheme> {
        let custom = AppTheme { name: theme::CUSTOM.into(), ..self.custom_theme.clone() };
        AppTheme::builtin().into_iter().chain(std::iter::once(custom)).collect()
    }

    pub fn terminal_themes(&self) -> Vec<TerminalTheme> {
        TerminalTheme::builtin().into_iter().chain(self.terminal_themes.iter().cloned()).collect()
    }

    /// The chosen app theme; a name no theme has gives the dark one.
    pub fn app_theme(&self) -> AppTheme {
        let mut themes = self.app_themes();
        let chosen = themes.iter().position(|theme| theme.name == self.theme).unwrap_or(0);
        themes.swap_remove(chosen)
    }

    /// Preferences of earlier versions in the four app themes: "nord" and
    /// "system" become the dark theme; a saved theme in use, or the
    /// built-in "dracula" that "Personalizado" starts from, becomes
    /// "Personalizado". Saved themes not in use are dropped, unless
    /// "Personalizado" would otherwise keep its default colors: then the
    /// first one takes its place. Built-in terminal themes saved by the
    /// former name of the app take the new one. "Chave de host nova" turns
    /// to "Aceitar e gravar" once, in a file from before 1.2.0.
    pub fn migrated(mut self) -> Self {
        let legacy = std::mem::take(&mut self.legacy_app_themes);
        if let Some(saved) = legacy.iter().find(|saved| saved.name == self.theme) {
            self.custom_theme = saved.clone();
            self.theme = theme::CUSTOM.into();
        } else if self.theme == "dracula" {
            self.custom_theme = theme::custom_default();
            self.theme = theme::CUSTOM.into();
        } else if let Some(first) = legacy.first() {
            self.custom_theme = first.clone();
        }
        self.custom_theme.name = theme::CUSTOM.into();
        if !self.app_themes().iter().any(|known| known.name == self.theme) {
            self.theme = theme::DARK.into();
        }
        if let Some(renamed) = crate::migrate::terminal_theme(&self.terminal_theme) {
            self.terminal_theme = renamed.into();
        }
        if !self.host_keys_switched {
            self.host_keys = HostKeys::AcceptNew;
            self.host_keys_switched = true;
        }
        self
    }

    /// A name no theme has gives Trinect's own. `FOLLOW_APP` is the dark
    /// one here; `terminal_theme_for` resolves it against the app theme.
    pub fn terminal_theme(&self) -> TerminalTheme {
        let mut themes = self.terminal_themes();
        let chosen = themes.iter().position(|theme| theme.name == self.terminal_theme).unwrap_or(0);
        themes.swap_remove(chosen)
    }

    /// The terminal theme with the app showing `app`: the chosen one, or
    /// with `FOLLOW_APP` the one made from the colors of `app`.
    pub fn terminal_theme_for(&self, app: &AppTheme) -> TerminalTheme {
        if self.terminal_theme == FOLLOW_APP { TerminalTheme::from_app(app) } else { self.terminal_theme() }
    }

    pub fn known_hosts_path(&self) -> Option<PathBuf> {
        self.known_hosts.clone().or_else(trinect_ssh::known_hosts::default_path)
    }

    pub fn ssh_keys_dir(&self) -> Option<PathBuf> {
        self.ssh_keys_dir.clone().or_else(|| std::env::home_dir().map(|home| home.join(".ssh")))
    }

    /// A relative key file of a connection, found in the keys folder.
    pub fn resolve_key(&self, key_file: &Path) -> PathBuf {
        match self.ssh_keys_dir() {
            Some(dir) if key_file.is_relative() => dir.join(key_file),
            _ => key_file.to_path_buf(),
        }
    }

    /// A missing or unreadable file gives the defaults and the reason.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => match toml::from_str::<Self>(&text) {
                Ok(prefs) => {
                    let mut prefs = prefs.migrated();
                    // A key no longer offered, F8 among them, is written
                    // back as the one in use, so the next save keeps it.
                    prefs.release_key = prefs.release_key().name().to_string();
                    (prefs, None)
                }
                Err(error) => (Self::default(), Some(format!("{}: {error}", path.display()))),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (Self::default(), None),
            Err(error) => (Self::default(), Some(format!("{}: {error}", path.display()))),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        write_atomically(path, &toml::to_string_pretty(self).expect("preferences always serialize"))
    }
}

impl crate::catalog::Stored for Preferences {
    fn load(path: &Path) -> Result<Self, String> {
        match Preferences::load(path) {
            (prefs, None) => Ok(prefs),
            (_, Some(error)) => Err(error),
        }
    }

    fn save(&self, path: &Path) -> Result<(), String> {
        Preferences::save(self, path)
    }

    /// Merged key by key, tables included, through their TOML form.
    fn rebase(base: &Self, mine: &Self, theirs: &Self) -> Self {
        let value = |prefs: &Preferences| toml::Value::try_from(prefs).expect("preferences always serialize");
        rebase_value(&value(base), &value(mine), &value(theirs)).try_into().unwrap_or_else(|_| mine.clone())
    }
}

fn rebase_value(base: &toml::Value, mine: &toml::Value, theirs: &toml::Value) -> toml::Value {
    use toml::Value;
    match (base, mine, theirs) {
        (Value::Table(base), Value::Table(mine), Value::Table(theirs)) => Value::Table(
            mine.keys()
                .chain(theirs.keys())
                .filter_map(|key| {
                    let chosen = match (base.get(key), mine.get(key), theirs.get(key)) {
                        (Some(base), Some(mine), Some(theirs)) => Some(rebase_value(base, mine, theirs)),
                        (base, mine, theirs) => if mine == base { theirs } else { mine }.cloned(),
                    };
                    chosen.map(|value| (key.clone(), value))
                })
                .collect(),
        ),
        _ if mine == base => theirs.clone(),
        _ => mine.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Store;

    #[test]
    fn two_windows_changing_different_settings_keep_both() {
        let dir = std::env::temp_dir().join(format!("trinect-prefs-two-windows-{}", std::process::id()));
        let path = dir.join("preferences.toml");
        let _ = std::fs::remove_dir_all(&dir);
        Preferences::default().save(&path).unwrap();
        let (mut first, mut first_prefs, _) = Store::<Preferences>::open(path.clone());
        let (mut second, mut second_prefs, _) = Store::<Preferences>::open(path.clone());
        first_prefs.language = Language::En;
        first.save(&first_prefs).unwrap();
        second_prefs.auto_reconnect = !second_prefs.auto_reconnect;
        let merged = second.save(&second_prefs).unwrap().merged.expect("the other window wrote it");
        assert_eq!(merged.language, Language::En);
        assert_eq!(merged.auto_reconnect, second_prefs.auto_reconnect);
        assert_eq!(Preferences::load(&path).0, merged);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn preferences_that_did_not_load_are_copied_aside_before_the_defaults_replace_them() {
        let dir = std::env::temp_dir().join(format!("trinect-prefs-unreadable-{}", std::process::id()));
        let path = dir.join("preferences.toml");
        std::fs::create_dir_all(&dir).unwrap();
        let unknown = "language = \"klingon\"\ntheme = \"Meu\"\n";
        std::fs::write(&path, unknown).unwrap();
        let (mut store, prefs, error) = Store::<Preferences>::open(path.clone());
        assert!(error.is_some());
        let kept = store.save(&prefs).unwrap().kept.expect("the file is kept");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), unknown);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn toml_round_trip_and_defaults() {
        let prefs = Preferences {
            language: Language::En,
            theme: theme::DARK.into(),
            terminal_theme: "Meu".into(),
            release_key: "Pause".into(),
            jpeg_quality: Some(6),
            compress_level: Some(2),
            auto_reconnect: false,
            machine_summary: false,
            open_many_ask_above: 25,
            verbose_log: true,
            thumbnail_quality: ThumbnailQuality::High,
            known_hosts: Some("/tmp/kh".into()),
            host_keys: HostKeys::AcceptNew,
            host_keys_switched: true,
            ssh_keys_dir: None,
            terminal_font: Some("DejaVu Sans Mono".into()),
            terminal_font_size: 12.5,
            terminal_scrollback: 5000,
            custom_theme: AppTheme { name: theme::CUSTOM.into(), ..AppTheme::builtin()[2].clone() },
            legacy_app_themes: Vec::new(),
            terminal_themes: vec![TerminalTheme {
                name: "Meu".into(),
                ..TerminalTheme::builtin()[1].clone()
            }],
            shortcuts: BTreeMap::from([("search".into(), "Ctrl+Shift+K".into())]),
            layout: Layout { sftp_width: 300.0, ssh_width: 500.0, sftp_height: 250.0, ssh_height: 400.0 },
            ui_scale: 110,
            pinned_layouts: BTreeMap::from([(
                "web301".into(),
                PinnedLayout { minimized: [true, false, false], layout: Layout::default() },
            )]),
            column_layouts: BTreeMap::from([(
                "db117".into(),
                Layout { ssh_width: 900.0, ..Layout::default() },
            )]),
            window_places: BTreeMap::from([(
                "db117".into(),
                WindowPlace { x: Some(1940.0), y: None, width: 1100.0, height: 720.0 },
            )]),
            update_check: false,
            update_channel: crate::update::Channel::Pre,
            update_checked: Some(1_765_000_000),
            mcp: McpPrefs { enabled: true, teams: ["suporte".to_owned()].into(), ..McpPrefs::default() },
        };
        let text = toml::to_string_pretty(&prefs).unwrap();
        assert!(text.contains("host_keys = \"accept-new\""), "{text}");
        assert_eq!(toml::from_str::<Preferences>(&text).unwrap(), prefs);
        assert_eq!(prefs.release_key(), egui::Key::Pause);
        assert_eq!(prefs.zoom(), 1.1);
        assert_eq!(Preferences { ui_scale: 300, ..Preferences::default() }.zoom(), 1.0);
        assert_eq!(prefs.app_theme().name, theme::DARK);
        assert_eq!(prefs.terminal_theme(), prefs.terminal_themes[0]);

        let defaults: Preferences = toml::from_str::<Preferences>("theme = \"light\"").unwrap().migrated();
        assert_eq!(defaults, Preferences { theme: theme::LIGHT.into(), ..Preferences::default() });
        assert_eq!(defaults.host_keys, HostKeys::AcceptNew, "records a new key unless told otherwise");
        assert_eq!(Preferences::default().app_theme().name, theme::DARK);
        let unknown =
            Preferences { theme: "apagado".into(), terminal_theme: "apagado".into(), ..defaults.clone() };
        assert_eq!(unknown.app_theme().name, theme::DARK);
        assert_eq!(unknown.terminal_theme().name, theme::TRINECT_TERMINAL);
        assert_eq!(defaults.release_key(), egui::Key::ControlRight);
        assert_eq!(
            Preferences { release_key: "A".into(), ..defaults.clone() }.release_key(),
            egui::Key::ControlRight
        );

        let wild = Preferences { terminal_font_size: 400.0, terminal_scrollback: usize::MAX, ..defaults };
        assert_eq!(wild.terminal().font_size, 32.0);
        assert_eq!(wild.terminal().scrollback, 100_000);
    }

    #[test]
    fn layout_reads_its_section_and_keeps_widths_in_range() {
        assert_eq!(Layout::default().widths(), [280.0, 0.0, 420.0]);
        assert_eq!(Layout::default().heights(), [340.0, 0.0, 320.0]);
        let prefs: Preferences =
            toml::from_str("[layout]\nsftp_width = 300.0\nssh_height = 500.0\n").unwrap();
        assert_eq!(prefs.layout, Layout { sftp_width: 300.0, ssh_height: 500.0, ..Layout::default() });
        let text = toml::to_string_pretty(&prefs).unwrap();
        assert_eq!(toml::from_str::<Preferences>(&text).unwrap(), prefs);
        let wild = Layout { sftp_width: 10.0, ssh_width: 9000.0, sftp_height: 0.0, ssh_height: 9000.0 };
        assert_eq!(wild.widths(), [260.0, 0.0, LAYOUT_WIDTH_MAX]);
        assert_eq!(wild.heights(), [200.0, 0.0, 1200.0]);
        let restored = Preferences { layout: wild, ..Preferences::default() }.restored();
        assert_eq!(restored.layout, Layout::default());
    }

    #[test]
    fn saved_f8_moves_to_right_ctrl() {
        let dir = std::env::temp_dir().join(format!("trinect-prefs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("preferences.toml");
        for (saved, kept) in [("F8", "ControlRight"), ("Pause", "Pause"), ("ControlRight", "ControlRight")] {
            std::fs::write(&path, format!("release_key = \"{saved}\"\n")).unwrap();
            let (prefs, error) = Preferences::load(&path);
            assert_eq!(error, None);
            assert_eq!(prefs.release_key, kept);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn thumbnails_default_to_strong_jpeg() {
        let prefs = Preferences::default();
        let low = prefs.thumbnail_quality.params();
        assert!(low.jpeg_quality <= 2 && low.compress_level == 9);
        // Every step is worse or better than the one before it.
        for pair in ThumbnailQuality::ALL.windows(2) {
            let (worse, better) = (pair[0].params(), pair[1].params());
            assert!(worse.jpeg_quality < better.jpeg_quality && worse.max_width < better.max_width);
            assert!(worse.compress_level >= better.compress_level);
        }
        let text = toml::to_string(&prefs).unwrap();
        assert!(text.contains("thumbnail_quality = \"low\""));
    }

    #[test]
    fn relative_keys_come_from_the_keys_folder() {
        let prefs = Preferences { ssh_keys_dir: Some("/chaves".into()), ..Preferences::default() };
        assert_eq!(prefs.resolve_key(Path::new("id_ed25519")), Path::new("/chaves/id_ed25519"));
        let absolute = std::env::temp_dir().join("id");
        assert_eq!(prefs.resolve_key(&absolute), absolute);
    }

    #[test]
    fn restoring_keeps_only_the_custom_themes() {
        let mut changed = Preferences {
            theme: theme::DARK.into(),
            jpeg_quality: Some(3),
            custom_theme: AppTheme { name: theme::CUSTOM.into(), ..AppTheme::builtin()[1].clone() },
            ..Preferences::default()
        };
        changed.shortcuts.insert("search".into(), "Ctrl+B".into());
        let restored = changed.restored();
        assert_eq!(restored.custom_theme, changed.custom_theme);
        assert_eq!(Preferences { custom_theme: theme::custom_default(), ..restored }, Preferences::default());
    }

    #[test]
    fn a_following_terminal_takes_the_colors_of_the_app_theme() {
        let mut prefs = Preferences::default();
        assert_eq!(prefs.terminal_theme, FOLLOW_APP);
        prefs.custom_theme.accent = theme::Hex([0x12, 0x34, 0x56]);
        for app in prefs.app_themes() {
            let terminal = prefs.terminal_theme_for(&app);
            assert_eq!(terminal.foreground, app.text, "{}", app.name);
            assert_eq!(terminal.cursor, app.accent, "{}", app.name);
            assert_eq!(terminal.selection, app.selection, "{}", app.name);
            // Text and every color but black read on the background.
            assert!(theme::contrast(terminal.foreground, terminal.background) >= 4.5, "{}", app.name);
            for (index, color) in terminal.palette.iter().enumerate().skip(1) {
                let ratio = theme::contrast(*color, terminal.background);
                assert!(ratio >= 4.5, "{} color {index}: {ratio:.2}", app.name);
            }
        }
        let light = prefs.terminal_theme_for(&AppTheme::builtin()[1]);
        let dark = prefs.terminal_theme_for(&AppTheme::builtin()[0]);
        assert_ne!(light.background, dark.background);
        assert_eq!(dark.background, theme::Hex([0x0e, 0x11, 0x11]));
        assert_eq!(light.palette[1], AppTheme::builtin()[1].danger);
        let contrast = prefs.terminal_theme_for(&AppTheme::builtin()[2]);
        assert_eq!((contrast.background, contrast.foreground), (theme::Hex([0; 3]), theme::Hex([0xff; 3])));
        let custom = prefs.terminal_theme_for(&prefs.app_themes()[3]);
        assert_eq!(custom.cursor, theme::Hex([0x12, 0x34, 0x56]));
        let chosen = Preferences { terminal_theme: "gruvbox-dark".into(), ..Preferences::default() };
        assert_eq!(chosen.terminal_theme_for(&AppTheme::builtin()[1]).name, "gruvbox-dark");
    }

    #[test]
    fn themes_of_earlier_versions_open_in_the_four_themes() {
        let load = |text: &str| -> Preferences { toml::from_str::<Preferences>(text).unwrap().migrated() };
        for old in ["nord", "system", "apagado"] {
            let prefs = load(&format!("theme = \"{old}\""));
            assert_eq!(prefs.theme, theme::DARK, "{old}");
            assert_eq!(prefs.custom_theme, theme::custom_default());
        }
        let dracula = load("theme = \"dracula\"");
        assert_eq!(dracula.theme, theme::CUSTOM);
        assert_eq!(dracula.app_theme().background, theme::custom_default().background);
        assert_eq!(load("theme = \"high-contrast\"").theme, theme::HIGH_CONTRAST);

        let saved = |name: &str, color: &str| {
            format!(
                "[[app_themes]]\nname = \"{name}\"\ndark = false\nbackground = \"{color}\"\nsurface = \"#ffffff\"\ntext = \"#202020\"\naccent = \"#006070\"\n"
            )
        };
        let two = format!("{}{}", saved("Areia", "#f0e0c0"), saved("Mar", "#e0f0ff"));
        let in_use = load(&format!("theme = \"Mar\"\n{two}"));
        assert_eq!(in_use.theme, theme::CUSTOM);
        assert_eq!(in_use.app_theme().background, theme::Hex([0xe0, 0xf0, 0xff]));
        assert_eq!(in_use.custom_theme.name, theme::CUSTOM);
        let not_in_use = load(&format!("theme = \"light\"\n{two}"));
        assert_eq!(not_in_use.theme, theme::LIGHT);
        assert_eq!(not_in_use.custom_theme.background, theme::Hex([0xf0, 0xe0, 0xc0]));
        let rewritten = toml::to_string_pretty(&in_use).unwrap();
        assert!(!rewritten.contains("app_themes"), "{rewritten}");
        assert_eq!(load(&rewritten), in_use);
    }

    #[test]
    fn ask_from_before_1_2_0_turns_to_accept_new_once() {
        let load = |text: &str| toml::from_str::<Preferences>(text).unwrap().migrated();
        let earlier = load("host_keys = \"ask\"\n");
        assert_eq!(earlier.host_keys, HostKeys::AcceptNew);
        assert!(earlier.host_keys_switched);

        let chosen = Preferences { host_keys: HostKeys::Ask, ..earlier };
        let saved = toml::to_string_pretty(&chosen).unwrap();
        assert!(saved.contains("host_keys_switched = true"), "{saved}");
        assert_eq!(load(&saved).host_keys, HostKeys::Ask, "chosen after the switch, kept");

        assert_eq!(Preferences::default().host_keys, HostKeys::AcceptNew);
    }
}
