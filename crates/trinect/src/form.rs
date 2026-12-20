//! Quick connection: a host and what to open on it, the terminal and the
//! files over SSH, the VNC screen, or both. The SSH login gives the
//! terminal and SFTP; with both, the screen goes through the SSH
//! connection unless the user says otherwise. Nothing typed here is saved.

use std::path::PathBuf;

use eframe::egui;
use tokio::runtime::Handle;

use crate::address::parse_vnc_address;
use crate::catalog::{DEFAULT_SSH_PORT, DEFAULT_VNC_PORT, Services};
use crate::catalog_list::QuickTarget;
use crate::components::{self, PathPick};
use crate::detect::{Detect, Found};
use crate::i18n::t;
use crate::icons::Icon;
use crate::style;
use crate::target::Target;

/// What the session opens on the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Terminal and SFTP, over SSH.
    Shell,
    /// The VNC screen, straight to its port.
    Screen,
    Both,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Shell, Kind::Screen, Kind::Both];

    fn of(found: Found) -> Option<Kind> {
        match (found.ssh, found.vnc) {
            (true, true) => Some(Kind::Both),
            (true, false) => Some(Kind::Shell),
            (false, true) => Some(Kind::Screen),
            (false, false) => None,
        }
    }

    pub fn has_ssh(self) -> bool {
        self != Kind::Screen
    }

    pub fn has_vnc(self) -> bool {
        self != Kind::Shell
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    Password,
    Key,
    Agent,
}

impl Auth {
    const ALL: [Auth; 3] = [Auth::Password, Auth::Key, Auth::Agent];
}

pub struct ConnectForm {
    pub kind: Kind,
    /// The user or the address chose the kind: the ports that answer no
    /// longer change it.
    kind_picked: bool,
    pub host: String,
    /// The tab's name when a link gives one; else the address.
    pub name: Option<String>,
    pub vnc_port: String,
    pub vnc_password: String,
    /// With both, the screen goes through the SSH connection.
    pub tunnel: bool,
    pub ssh_user: String,
    pub ssh_port: String,
    pub auth: Auth,
    pub ssh_password: String,
    pub ssh_key: String,
    pub ssh_passphrase: String,
    /// The server refused the login: shown by the secret to correct.
    pub refused: Option<String>,
    detect: Option<Detect>,
    /// The host field has the focus: its ports wait for the whole text.
    host_editing: bool,
    focus: bool,
}

impl Default for ConnectForm {
    fn default() -> Self {
        Self {
            kind: Kind::Shell,
            kind_picked: false,
            host: String::new(),
            name: None,
            vnc_port: DEFAULT_VNC_PORT.to_string(),
            vnc_password: String::new(),
            tunnel: true,
            ssh_user: String::new(),
            ssh_port: DEFAULT_SSH_PORT.to_string(),
            auth: Auth::Password,
            ssh_password: String::new(),
            ssh_key: String::new(),
            ssh_passphrase: String::new(),
            refused: None,
            detect: None,
            host_editing: false,
            focus: true,
        }
    }
}

/// What the dialog asks for this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Nothing,
    Close,
    Connect,
}

pub fn usage() -> String {
    t!("form-usage")
}

impl ConnectForm {
    /// Fills the form from the command line; with an address the app
    /// connects on start, like vncviewer: the screen alone, or with
    /// `--ssh` the screen through SSH plus the terminal and SFTP of that
    /// login. Passwords are only typed in the form, never passed as
    /// arguments.
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Result<(Self, bool), String> {
        let mut form = Self { kind: Kind::Screen, kind_picked: true, ..Self::default() };
        let mut address = None;
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let mut value = |name: &str| args.next().ok_or_else(|| t!("form-missing-value", option = name));
            match arg.as_str() {
                "--ssh" => {
                    form.ssh_user = value("--ssh")?;
                    form.kind = Kind::Both;
                }
                "--ssh-port" => form.ssh_port = value("--ssh-port")?,
                "--ssh-key" => {
                    form.ssh_key = value("--ssh-key")?;
                    form.auth = Auth::Key;
                }
                _ if arg.starts_with('-') => return Err(t!("form-unknown-option", arg = arg.as_str())),
                _ if address.is_none() => address = Some(arg),
                _ => return Err(t!("form-extra-argument", arg = arg.as_str())),
            }
        }
        let connect_now = address.is_some();
        if let Some(address) = address {
            let (host, port) = parse_vnc_address(&address)?;
            form.host = host;
            form.vnc_port = port.to_string();
        }
        Ok((form, connect_now))
    }

    /// The form a `trinect://` link of a host outside the catalog opens,
    /// for the user to check and connect. Without services in the link the
    /// ports that answer choose them, as for a typed address.
    pub fn from_link(link: &crate::link::Link) -> Self {
        let kind = link
            .services
            .and_then(|services| Kind::of(Found { ssh: services.ssh || services.sftp, vnc: services.vnc }));
        let mut form = Self {
            kind: kind.unwrap_or(Kind::Both),
            kind_picked: kind.is_some(),
            host: link.host.clone().unwrap_or_default(),
            name: link.name.clone(),
            ssh_user: link.user.clone().unwrap_or_default(),
            ..Self::default()
        };
        if let Some(port) = link.port {
            if form.kind == Kind::Screen {
                form.vnc_port = port.to_string();
            } else {
                form.ssh_port = port.to_string();
            }
        }
        form
    }

    /// The form "Connect to …" opens: a VNC port goes to the screen,
    /// anything else to SSH as `root` unless the text names the user; the
    /// ports that answer may then add the screen.
    pub fn quick(target: &QuickTarget) -> Self {
        if target.is_vnc_port() {
            return Self {
                kind: Kind::Screen,
                kind_picked: true,
                host: target.host.clone(),
                vnc_port: target.port.unwrap_or(DEFAULT_VNC_PORT).to_string(),
                ..Self::default()
            };
        }
        Self {
            host: target.host.clone(),
            ssh_user: if target.user.is_empty() { "root".into() } else { target.user.clone() },
            ssh_port: target.port.unwrap_or(DEFAULT_SSH_PORT).to_string(),
            ..Self::default()
        }
    }

    /// The form of a session that lacks a service, to open the host again
    /// with it: what the session had is kept and `add` joins it.
    pub fn adding(mut self, add: Kind) -> Self {
        self.kind = match (self.kind, add) {
            (Kind::Shell, Kind::Shell) | (Kind::Screen, Kind::Screen) => self.kind,
            _ => Kind::Both,
        };
        self.kind_picked = true;
        self.focus = true;
        self
    }

    pub fn target(&self) -> Result<Target, String> {
        let host = self.host.trim();
        if host.is_empty() {
            return Err(t!("catalog-missing-host"));
        }
        let ssh = if self.kind.has_ssh() { Some(self.ssh_config(host)?) } else { None };
        let vnc = self.kind.has_vnc();
        let vnc_port = if vnc { port(&self.vnc_port, "VNC")? } else { DEFAULT_VNC_PORT };
        Ok(Target {
            name: match (&self.name, self.kind) {
                (Some(name), _) => name.clone(),
                (None, Kind::Screen) if vnc_port != DEFAULT_VNC_PORT => format!("{host}:{vnc_port}"),
                _ => host.to_string(),
            },
            host: host.to_string(),
            services: Services { sftp: ssh.is_some(), vnc, ssh: ssh.is_some() },
            vnc_port,
            vnc_user: None,
            vnc_ca: None,
            vnc_password: non_empty(&self.vnc_password).filter(|_| vnc),
            tunnel: vnc && ssh.is_some() && self.tunnel,
            jump: None,
            forwards: Vec::new(),
            ssh,
        })
    }

    /// Only the way picked goes to the server.
    fn ssh_config(&self, host: &str) -> Result<trinect_ssh::Config, String> {
        let user = self.ssh_user.trim();
        if user.is_empty() {
            return Err(t!("catalog-missing-ssh-user"));
        }
        let base = trinect_ssh::Config::new(host, user).map_err(|error| error.to_string())?;
        let key = self.auth == Auth::Key;
        Ok(trinect_ssh::Config {
            port: port(&self.ssh_port, "SSH")?,
            password: non_empty(&self.ssh_password).filter(|_| self.auth == Auth::Password),
            key_file: non_empty(self.ssh_key.trim()).filter(|_| key).map(PathBuf::from),
            key_passphrase: non_empty(&self.ssh_passphrase).filter(|_| key),
            ..base
        })
    }

    /// The server refused the login: the form shows it by the secret,
    /// which is typed again.
    pub fn refuse(&mut self) {
        self.refused = Some(t!("quick-refused", host = self.host.trim(), user = self.ssh_user.trim()));
        self.ssh_password.clear();
        self.ssh_passphrase.clear();
        self.focus = true;
    }

    /// Tests the ports of the host once it is typed, and takes the kind
    /// they suggest while the user has not picked one.
    fn detect_services(&mut self, ctx: &egui::Context) {
        let host = self.host.trim();
        let (Ok(ssh), Ok(vnc)) = (self.ssh_port.trim().parse(), self.vnc_port.trim().parse()) else {
            return;
        };
        if host.is_empty() || self.host_editing {
            return;
        }
        if !self.detect.as_ref().is_some_and(|detect| detect.is_for(host, ssh, vnc)) {
            self.detect = Some(Detect::start(ctx, host, ssh, vnc));
        }
        if let Some(found) = self.detect.as_mut().and_then(Detect::arrived)
            && !self.kind_picked
            && let Some(kind) = Kind::of(found)
        {
            self.kind = kind;
        }
    }

    fn detect_text(&mut self) -> Option<String> {
        let detect = self.detect.as_mut()?;
        let (ssh, vnc) = detect.ports();
        let state = |open| if open { "open" } else { "closed" };
        Some(match detect.found() {
            None => t!("quick-detect-testing", ssh = ssh, vnc = vnc),
            Some(found) => t!(
                "quick-detect-found",
                ssh = ssh,
                ssh_state = state(found.ssh),
                vnc = vnc,
                vnc_state = state(found.vnc)
            ),
        })
    }

    /// `quickPrompt` of the mockup. `connecting` holds the dialog while
    /// its session opens, so a refused login comes back to it.
    pub fn show(&mut self, ctx: &egui::Context, runtime: &Handle, connecting: bool) -> Asked {
        self.detect_services(ctx);
        let title = match self.host.trim() {
            "" => t!("app-quick-connect"),
            host => t!("quick-title", host = host),
        };
        let mut asked = Asked::Nothing;
        let modal = components::dialog(ctx, egui::Id::unique("quick-connect"), style::DIALOG_M, |ui| {
            if components::dialog_header(ui, Icon::Zap, &title, None, true) {
                asked = Asked::Close;
            }
            let mut left_field = false;
            components::dialog_body(ui, |ui| {
                components::form_grid(ui, "quick-form", |ui| left_field = self.rows(ui, runtime));
                // The agent has no secret to put the refusal under.
                if let Some(refused) = self.refused.as_deref().filter(|_| self.auth == Auth::Agent) {
                    components::field_error(ui, refused);
                }
                ui.add_space(style::SPACE_1);
                components::note_box(ui, Icon::Lock, &t!("quick-nothing-saved"));
            });
            let enter = left_field && ui.input(|input| input.key_pressed(egui::Key::Enter));
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    if ui.add(components::button(t!("app-cancel"))).clicked() {
                        asked = Asked::Close;
                    }
                    let connect = ui.add_enabled(!connecting, components::primary(t!("app-connect")));
                    if connect.clicked() || (enter && !connecting) {
                        asked = Asked::Connect;
                    }
                },
            );
        });
        if asked == Asked::Nothing && modal.should_close() && !connecting {
            asked = Asked::Close;
        }
        if asked == Asked::Connect {
            self.refused = None;
        }
        asked
    }

    /// The rows of the form; returns whether a field lost the focus, which
    /// with Enter submits.
    fn rows(&mut self, ui: &mut egui::Ui, runtime: &Handle) -> bool {
        let mut left = false;
        let mut focus = std::mem::take(&mut self.focus);
        let mono = style::monospace(style::TEXT_BODY);
        let wide = f32::INFINITY;

        components::form_label(ui, &t!("catalog-form-host"));
        let hint = egui::RichText::new(t!("catalog-form-host-hint")).font(mono.clone());
        let host = egui::TextEdit::singleline(&mut self.host).font(mono.clone()).hint_text(hint);
        let host = components::form_field(ui, host.desired_width(wide), false);
        if focus && self.host.trim().is_empty() {
            host.request_focus();
            focus = false;
        }
        self.host_editing = host.has_focus();
        left |= host.lost_focus();
        ui.end_row();

        components::form_label(ui, &t!("quick-kind"));
        let options = Kind::ALL.map(|kind| {
            let label = match kind {
                Kind::Shell => t!("quick-kind-shell"),
                Kind::Screen => t!("quick-kind-screen"),
                Kind::Both => t!("quick-kind-both"),
            };
            (None, label)
        });
        let chosen = Kind::ALL.iter().position(|kind| *kind == self.kind).unwrap_or_default();
        if let Some(picked) = components::segmented(ui, &options, chosen, &t!("quick-kind-hint")) {
            self.kind = Kind::ALL[picked];
            self.kind_picked = true;
        }
        ui.end_row();
        if let Some(text) = self.detect_text() {
            components::form_hint(ui, &text);
        }

        if self.kind.has_ssh() {
            components::form_label(ui, &t!("quick-user"));
            let user = egui::TextEdit::singleline(&mut self.ssh_user).desired_width(wide);
            let user = components::form_field(ui, user, false);
            if focus && self.ssh_user.trim().is_empty() {
                user.request_focus();
                focus = false;
            }
            left |= user.lost_focus();
            ui.end_row();

            components::form_label(ui, &t!("form-ssh-port"));
            let port = egui::TextEdit::singleline(&mut self.ssh_port).font(mono.clone());
            left |= components::form_field(ui, port.desired_width(style::FIELD_TINY), false).lost_focus();
            ui.end_row();

            components::form_label(ui, &t!("quick-auth"));
            let options = [
                (None, t!("quick-auth-password")),
                (None, t!("quick-auth-key")),
                (None, t!("quick-auth-agent")),
            ];
            let chosen = Auth::ALL.iter().position(|auth| *auth == self.auth).unwrap_or_default();
            if let Some(picked) = components::segmented(ui, &options, chosen, &t!("quick-auth")) {
                self.auth = Auth::ALL[picked];
                self.refused = None;
                focus = true;
            }
            ui.end_row();

            // The refusal goes under the secret, which makes its row
            // taller; the label stays on the field line.
            let refused = self.refused.as_deref();
            let top = egui::Layout::top_down(egui::Align::Min);
            match self.auth {
                Auth::Password => {
                    ui.with_layout(top, |ui| components::form_label(ui, &t!("quick-password")));
                    let password =
                        egui::TextEdit::singleline(&mut self.ssh_password).password(true).desired_width(wide);
                    let password = components::field(ui, password, refused);
                    if std::mem::take(&mut focus) {
                        password.request_focus();
                    }
                    left |= password.lost_focus();
                    ui.end_row();
                }
                Auth::Key => {
                    components::form_label(ui, &t!("quick-key"));
                    let hint = t!("catalog-form-key-file-hint");
                    let key = components::path_field(
                        ui,
                        runtime,
                        "quick-key",
                        &mut self.ssh_key,
                        PathPick::File(&[]),
                        Some(&hint),
                        refused.is_some(),
                    );
                    if focus && self.ssh_key.trim().is_empty() {
                        key.request_focus();
                        focus = false;
                    }
                    left |= key.lost_focus();
                    ui.end_row();
                    ui.with_layout(top, |ui| components::form_label(ui, &t!("catalog-form-passphrase")));
                    let passphrase = egui::TextEdit::singleline(&mut self.ssh_passphrase)
                        .password(true)
                        .desired_width(wide);
                    let passphrase = components::field(ui, passphrase, refused);
                    if std::mem::take(&mut focus) {
                        passphrase.request_focus();
                    }
                    left |= passphrase.lost_focus();
                    ui.end_row();
                }
                Auth::Agent => {}
            }
        }

        if self.kind.has_vnc() {
            components::form_label(ui, &t!("quick-vnc-port"));
            let port = egui::TextEdit::singleline(&mut self.vnc_port).font(mono);
            left |= components::form_field(ui, port.desired_width(style::FIELD_TINY), false).lost_focus();
            ui.end_row();

            components::form_label(ui, &t!("form-vnc-password"));
            let password =
                egui::TextEdit::singleline(&mut self.vnc_password).password(true).desired_width(wide);
            let password = components::form_field(ui, password, false);
            if focus {
                password.request_focus();
            }
            left |= password.lost_focus();
            ui.end_row();
            components::form_hint(ui, &t!("quick-vnc-password-hint"));

            if self.kind == Kind::Both {
                ui.label("");
                components::checkbox(ui, &mut self.tunnel, t!("editor-tunnel-check"));
                ui.end_row();
            }
        }
        left
    }
}

fn port(text: &str, service: &str) -> Result<u16, String> {
    text.trim()
        .parse()
        .ok()
        .filter(|port| *port > 0)
        .ok_or_else(|| t!("catalog-invalid-port", service = service, text = text))
}

fn non_empty(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quick(text: &str) -> ConnectForm {
        ConnectForm::quick(&QuickTarget::parse(text).unwrap())
    }

    #[test]
    fn both_gives_every_service_and_tunnels_the_screen() {
        let form = ConnectForm {
            kind: Kind::Both,
            host: "ops".into(),
            vnc_port: "5901".into(),
            ssh_user: " root ".into(),
            ssh_port: "2222".into(),
            ..ConnectForm::default()
        };
        let target = form.target().unwrap();
        assert_eq!(target.services, Services::ALL);
        assert!(target.tunnel);
        assert_eq!((target.host.as_str(), target.vnc_port), ("ops", 5901));
        let ssh = target.ssh.unwrap();
        assert_eq!((ssh.host.as_str(), ssh.port, ssh.user.as_str()), ("ops", 2222, "root"));
        assert_eq!((ssh.password, ssh.key_file), (None, None));
        assert!(ssh.use_agent);

        let direct = ConnectForm { tunnel: false, ..form };
        assert!(!direct.target().unwrap().tunnel);
        let missing_user = ConnectForm { ssh_user: String::new(), ..direct };
        assert!(missing_user.target().is_err());
    }

    #[test]
    fn connect_to_a_host_without_vnc_port_opens_ssh_only() {
        let target = quick("192.0.2.5").target().unwrap();
        assert_eq!(target.services, Services { sftp: true, vnc: false, ssh: true });
        assert!(!target.tunnel);
        let ssh = target.ssh.unwrap();
        assert_eq!((ssh.host.as_str(), ssh.port, ssh.user.as_str()), ("192.0.2.5", 22, "root"));

        let ssh = quick("ops@web.local:2222").target().unwrap().ssh.unwrap();
        assert_eq!((ssh.port, ssh.user.as_str()), (2222, "ops"));

        let vnc = quick("web:5901");
        assert_eq!(vnc.kind, Kind::Screen);
        let target = vnc.target().unwrap();
        assert_eq!(target.services, Services { sftp: false, vnc: true, ssh: false });
        assert_eq!((target.name.as_str(), target.vnc_port, target.ssh.is_none()), ("web:5901", 5901, true));
    }

    #[test]
    fn the_ports_that_answer_pick_the_kind_until_the_user_does() {
        let of = |ssh, vnc| Kind::of(Found { ssh, vnc });
        assert_eq!(of(true, true), Some(Kind::Both));
        assert_eq!(of(true, false), Some(Kind::Shell));
        assert_eq!(of(false, true), Some(Kind::Screen));
        assert_eq!(of(false, false), None);
        // A VNC port in the address is a choice; a bare host is not.
        assert!(quick("web:5901").kind_picked);
        assert!(!quick("web").kind_picked);
    }

    #[test]
    fn only_the_way_picked_goes_to_the_server() {
        let form = ConnectForm {
            host: "ops".into(),
            ssh_user: "root".into(),
            ssh_password: "s".into(),
            ssh_key: "id_ed25519".into(),
            ssh_passphrase: "f".into(),
            ..ConnectForm::default()
        };
        let ssh = form.target().unwrap().ssh.unwrap();
        assert_eq!((ssh.password.as_deref(), ssh.key_file, ssh.key_passphrase), (Some("s"), None, None));
        let ssh = ConnectForm { auth: Auth::Key, ..form }.target().unwrap().ssh.unwrap();
        assert_eq!(ssh.password, None);
        assert_eq!(ssh.key_file.as_deref(), Some(std::path::Path::new("id_ed25519")));
        assert_eq!(ssh.key_passphrase.as_deref(), Some("f"));
    }

    #[test]
    fn a_refused_login_keeps_the_form_and_clears_the_secret() {
        let mut form = quick("ops@web");
        form.ssh_password = "errada".into();
        form.refuse();
        assert!(form.refused.as_deref().is_some_and(|text| text.contains("web")));
        assert!(form.ssh_password.is_empty());
        assert_eq!((form.host.as_str(), form.ssh_user.as_str()), ("web", "ops"));
    }

    #[test]
    fn a_session_that_lacks_a_service_opens_again_with_it() {
        assert_eq!(quick("web:5901").adding(Kind::Shell).kind, Kind::Both);
        assert_eq!(quick("web").adding(Kind::Screen).kind, Kind::Both);
        assert_eq!(quick("web").adding(Kind::Shell).kind, Kind::Shell);
    }

    #[test]
    fn command_line_fills_the_form() {
        let args = ["--ssh", "root", "--ssh-port", "2222", "ops:1"].map(String::from);
        let (form, connect_now) = ConnectForm::from_args(args).unwrap();
        assert!(connect_now);
        // The SSH login gives the terminal and SFTP beside the screen.
        assert_eq!(form.target().unwrap().services, Services::ALL);
        assert_eq!(
            (form.ssh_user.as_str(), form.ssh_port.as_str(), form.host.as_str(), form.vnc_port.as_str()),
            ("root", "2222", "ops", "5901")
        );
        let (screen, _) = ConnectForm::from_args(["ops".to_string()]).unwrap();
        assert_eq!(screen.target().unwrap().services, Services { sftp: false, vnc: true, ssh: false });
        assert!(!ConnectForm::from_args([]).unwrap().1);
        assert!(ConnectForm::from_args(["--ssh".to_string()]).is_err());
        assert!(ConnectForm::from_args(["--senha".to_string()]).is_err());
        assert!(ConnectForm::from_args(["ops:tela".to_string()]).is_err());
    }

    #[test]
    fn a_link_fills_the_form_without_guessing_a_user() {
        let form = |url: &str| ConnectForm::from_link(&crate::link::parse(url).unwrap());
        let shell = form("trinect://open?host=192.0.2.20&services=ssh,sftp&port=2222&name=Caixa%2001");
        assert_eq!((shell.kind, shell.ssh_port.as_str(), shell.ssh_user.as_str()), (Kind::Shell, "2222", ""));
        let screen = form("trinect://open?host=192.0.2.20&services=vnc&port=5901");
        assert_eq!((screen.kind, screen.vnc_port.as_str()), (Kind::Screen, "5901"));
        let unsaid = form("trinect://open?host=192.0.2.20&user=suporte");
        assert_eq!(
            (unsaid.kind, unsaid.kind_picked, unsaid.ssh_user.as_str()),
            (Kind::Both, false, "suporte")
        );
        let named = ConnectForm { ssh_user: "suporte".into(), ..shell };
        assert_eq!(named.target().unwrap().name, "Caixa 01");
    }
}
