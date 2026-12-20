//! Editor of one catalog connection, in the sections of the mockup:
//! General, SSH and SFTP, Ports, VNC. Passwords typed here go to the vault; the
//! fields start empty and an empty field keeps what is saved. Closing with
//! changes asks first, and "Test connection" probes the ports without
//! saving anything.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CornerRadius, Margin, Sense, Stroke, vec2};
use tokio::runtime::Handle;

use crate::catalog::{
    Connection, CredentialAuth, Forward, GroupCredential, Services, clean_folder, group_credential,
    inherited_login, parse_tags,
};
use crate::components::{self, PathPick};
use crate::detect::{Detect, Found};
use crate::i18n::t;
use crate::icons::{self, Icon};
use crate::style;
use crate::theme;
use crate::vault::{Change, Secret};

const MESSAGE_HEIGHT: f32 = 36.0;
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// Extensions of the CA certificate the system window offers.
const CERTIFICATES: &[&str] = &["pem", "crt", "cer"];
/// A port field, `style="width:80px"` of the mockup.
const FIELD_PORT: f32 = 80.0;
/// Two lines of notes, as `textarea rows="2"`.
const NOTES_HEIGHT: f32 = 50.0;
/// Columns of the forwards table, `.fw-table` of the mockup.
const FORWARD_KIND: f32 = 112.0;
const FORWARD_LISTEN: f32 = 72.0;
const FORWARD_PORT: f32 = 64.0;
const FORWARD_AUTO: f32 = 76.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    General,
    Ssh,
    Ports,
    Vnc,
}

impl Pane {
    const ALL: [Pane; 4] = [Pane::General, Pane::Ssh, Pane::Ports, Pane::Vnc];

    fn label(self) -> String {
        match self {
            Pane::General => t!("editor-pane-general"),
            Pane::Ssh => t!("editor-pane-ssh"),
            Pane::Ports => t!("editor-pane-ports"),
            Pane::Vnc => "VNC".into(),
        }
    }
}

/// How the SSH login proves who it is. The agent is always tried first by
/// the SSH layer; the mode decides which of the other fields are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    Password,
    Key,
    Agent,
}

/// A field that can carry an error, so the editor can jump to its section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Host,
    Services,
    SshPort,
    User,
    KeyFile,
    Jump,
    Forwards,
    VncPort,
}

impl Field {
    fn pane(self) -> Pane {
        match self {
            Field::Host | Field::Services => Pane::General,
            Field::SshPort | Field::User | Field::KeyFile | Field::Jump => Pane::Ssh,
            Field::Forwards => Pane::Ports,
            Field::VncPort => Pane::Vnc,
        }
    }
}

/// Everything the user edits except the secrets, compared with the value
/// it opened with to know whether there is something to lose.
#[derive(Debug, Clone, PartialEq)]
struct Draft {
    connection: Connection,
    vnc_port: String,
    ssh_port: String,
    tags: String,
    key_file: String,
    auth: Auth,
    jump: JumpPick,
    /// The typed `user@host:port` of [`JumpPick::Other`].
    jump_other: String,
    forwards: Vec<ForwardRow>,
}

/// The choice of "Jump host": none, a catalog connection or a typed address.
#[derive(Debug, Clone, PartialEq, Eq)]
enum JumpPick {
    Direct,
    Catalog(String),
    Other,
}

/// One row of the forwards table, with the ports as typed.
#[derive(Debug, Clone, PartialEq)]
struct ForwardRow {
    remote: bool,
    listen: String,
    host: String,
    port: String,
    auto: bool,
    note: String,
}

impl ForwardRow {
    fn new() -> Self {
        Self {
            remote: false,
            listen: String::new(),
            host: "127.0.0.1".into(),
            port: String::new(),
            auto: true,
            note: String::new(),
        }
    }
}

/// A connection that can be the jump of another: it has SSH and no jump of
/// its own, as `hops` in the mockup.
#[derive(Debug, Clone)]
pub struct Hop {
    pub id: String,
    pub name: String,
    pub address: String,
}

impl Hop {
    pub fn list(catalog: &[Connection], except: &str) -> Vec<Hop> {
        catalog
            .iter()
            .filter(|c| c.id != except && c.services.uses_ssh_login() && c.ssh.jump.is_empty())
            .map(|c| Hop {
                id: c.id.clone(),
                name: c.name.clone(),
                address: if c.ssh.user.is_empty() {
                    c.host.clone()
                } else {
                    format!("{}@{}", c.ssh.user, c.host)
                },
            })
            .collect()
    }
}

impl Draft {
    fn new(connection: Connection, hops: &[Hop]) -> Self {
        let key_file =
            connection.ssh.key_file.as_ref().map(|path| path.display().to_string()).unwrap_or_default();
        let jump_spec = connection.ssh.jump.trim();
        let (jump, jump_other) = if jump_spec.is_empty() {
            (JumpPick::Direct, String::new())
        } else if hops.iter().any(|hop| hop.id == jump_spec) {
            (JumpPick::Catalog(jump_spec.to_string()), String::new())
        } else {
            (JumpPick::Other, jump_spec.to_string())
        };
        let forwards = connection
            .ssh
            .forwards
            .iter()
            .map(|f| ForwardRow {
                remote: f.remote,
                listen: f.listen.to_string(),
                host: f.host.clone(),
                port: f.port.to_string(),
                auto: f.auto,
                note: f.note.clone(),
            })
            .collect();
        Self {
            jump,
            jump_other,
            forwards,
            vnc_port: connection.vnc.port.to_string(),
            ssh_port: connection.ssh.port.to_string(),
            tags: connection.tags.join(", "),
            auth: if key_file.is_empty() { Auth::Password } else { Auth::Key },
            key_file,
            connection,
        }
    }

    /// While the connection inherits, the SSH fields show the group
    /// credential of its group.
    /// A host typed as `user@host:port`, the form of the quick connection,
    /// goes to its fields. A user given that way is this connection's own,
    /// so the group no longer fills it; a port of the VNC range is VNC's.
    fn split_address(&mut self) {
        let host = self.connection.host.trim();
        if !host.contains(['@', ':']) {
            return;
        }
        let Some(target) = crate::catalog_list::QuickTarget::parse(host) else { return };
        if !target.user.is_empty() {
            self.connection.ssh.user = target.user.clone();
            self.connection.inherit = false;
        }
        if let Some(port) = target.port {
            if target.is_vnc_port() {
                self.vnc_port = port.to_string();
            } else {
                self.ssh_port = port.to_string();
            }
        }
        self.connection.host = target.host;
    }

    fn fill_inherited(&mut self, credentials: &BTreeMap<String, GroupCredential>, hops: &[Hop]) {
        if !self.connection.inherit {
            return;
        }
        let Some((_, credential)) = inherited_login(credentials, &self.connection.folder) else { return };
        self.connection.ssh.user = credential.user.clone();
        self.auth = match credential.auth {
            CredentialAuth::Password => Auth::Password,
            CredentialAuth::Key => Auth::Key,
            CredentialAuth::Agent => Auth::Agent,
        };
        self.key_file = match credential.auth {
            CredentialAuth::Key => {
                credential.key_file.as_ref().map(|path| path.display().to_string()).unwrap_or_default()
            }
            CredentialAuth::Password | CredentialAuth::Agent => String::new(),
        };
        let jump = credential.jump.as_str();
        (self.jump, self.jump_other) = if jump.is_empty() || jump == self.connection.id {
            (JumpPick::Direct, String::new())
        } else if hops.iter().any(|hop| hop.id == jump) {
            (JumpPick::Catalog(jump.to_string()), String::new())
        } else {
            (JumpPick::Other, jump.to_string())
        };
    }

    /// The connection to save, or every field in error in the order of the
    /// sections.
    fn finish(
        &self,
        credentials: &BTreeMap<String, GroupCredential>,
    ) -> Result<Connection, Vec<(Field, String)>> {
        let mut errors = Vec::new();
        let mut connection = self.connection.clone();
        connection.folder = clean_folder(&connection.folder);
        let inherited = inherited_login(credentials, &connection.folder).map(|(_, credential)| credential);
        // Without a group login yet, a connection with no login of its own
        // keeps following the group, for the login or VNC password it gets.
        connection.inherit &= inherited.is_some() || connection.ssh.user.trim().is_empty();
        connection.host = connection.host.trim().to_string();
        connection.name = match connection.name.trim() {
            "" => connection.host.clone(),
            name => name.to_string(),
        };
        connection.tags = parse_tags(&self.tags);
        connection.notes = connection.notes.trim().to_string();
        connection.ssh.user = connection.ssh.user.trim().to_string();
        if connection.host.is_empty() {
            errors.push((Field::Host, t!("editor-missing-host")));
        }
        if !connection.services.any() {
            errors.push((Field::Services, t!("catalog-missing-service")));
        }
        if connection.services.uses_ssh_login() {
            match parse_port(&self.ssh_port) {
                Some(port) => connection.ssh.port = port,
                None => errors.push((Field::SshPort, t!("editor-invalid-port"))),
            }
            if connection.ssh.user.is_empty() && !(connection.inherit && inherited.is_some()) {
                errors.push((Field::User, t!("catalog-missing-ssh-user")));
            }
            let key_file = self.key_file.trim();
            connection.ssh.key_file = match self.auth {
                Auth::Key if key_file.is_empty() => {
                    errors.push((Field::KeyFile, t!("editor-missing-key")));
                    None
                }
                Auth::Key => Some(PathBuf::from(key_file)),
                Auth::Password | Auth::Agent => None,
            };
            connection.ssh.jump = match &self.jump {
                JumpPick::Direct => String::new(),
                JumpPick::Catalog(id) => id.clone(),
                JumpPick::Other => {
                    let typed = self.jump_other.trim();
                    if crate::target::Jump::resolve(typed, &[]).is_none() {
                        errors.push((Field::Jump, t!("editor-jump-invalid")));
                    }
                    typed.to_string()
                }
            };
            let mut forwards = Vec::new();
            for (index, row) in self.forwards.iter().enumerate() {
                let host = row.host.trim();
                match (parse_port(&row.listen), parse_port(&row.port)) {
                    (Some(listen), Some(port)) if !host.is_empty() => forwards.push(Forward {
                        remote: row.remote,
                        listen,
                        host: host.to_string(),
                        port,
                        auto: row.auto,
                        note: row.note.clone(),
                    }),
                    _ => {
                        errors.push((Field::Forwards, t!("editor-forward-invalid", number = index + 1)));
                        break;
                    }
                }
            }
            connection.ssh.forwards = forwards;
            if let Some(credential) = inherited.filter(|_| connection.inherit) {
                errors.retain(|(field, _)| !matches!(field, Field::User | Field::KeyFile | Field::Jump));
                credential.apply(&mut connection);
            }
        } else {
            connection.vnc.tunnel = false;
        }
        if connection.services.vnc {
            match parse_port(&self.vnc_port) {
                Some(port) => connection.vnc.port = port,
                None => errors.push((Field::VncPort, t!("editor-invalid-port"))),
            }
        }
        if errors.is_empty() { Ok(connection) } else { Err(errors) }
    }
}

#[derive(Default)]
struct SecretField {
    typed: String,
}

impl SecretField {
    /// A typed secret replaces the saved one; an empty field keeps it.
    fn change(&self) -> Change {
        if self.typed.is_empty() { Change::Keep } else { Change::Set(self.typed.clone()) }
    }
}

pub enum FormResult {
    Open,
    /// `connect` is "Save and connect".
    Save {
        connection: Box<Connection>,
        changes: Vec<(Secret, Change)>,
        connect: bool,
    },
    Cancel,
    /// "Voltar ao da equipe" of a team connection changed here.
    Revert,
}

/// The team catalog a connection comes from.
struct TeamOrigin {
    name: String,
    /// A field of it differs here from the team file.
    adjusted: bool,
}

pub struct ConnectionForm {
    hops: Vec<Hop>,
    initial: Draft,
    draft: Draft,
    is_new: bool,
    secrets: [SecretField; 3],
    pane: Pane,
    errors: Vec<(Field, String)>,
    /// The "unsaved changes" strip is showing.
    unsaved: bool,
    test: Option<ConnectionTest>,
    /// Focus goes to the first field of the pane on the next frame.
    focus_pane: bool,
    team: Option<TeamOrigin>,
    /// "Voltar ao da equipe" was clicked this frame.
    revert: bool,
    /// The connection was just duplicated: the title says so.
    copy: bool,
    /// The group credentials of the catalog, as the app last gave them.
    credentials: Option<BTreeMap<String, GroupCredential>>,
    /// The one line fields drawn last frame, where Enter sends the form.
    fields: Vec<egui::Id>,
    /// The ports of the host that answer, to suggest its services.
    detect: Option<Detect>,
    /// The host as last seen and since when, so the ports are tested once
    /// the typing stops.
    host_typed: Option<(String, Instant)>,
}

impl ConnectionForm {
    /// `catalog` gives the connections that can be the jump. A new
    /// connection inherits the credential of its group, if it has one.
    pub fn new(mut connection: Connection, is_new: bool, catalog: &[Connection]) -> Self {
        if is_new {
            connection.inherit = true;
        }
        let hops = Hop::list(catalog, &connection.id);
        let draft = Draft::new(connection, &hops);
        Self {
            hops,
            initial: draft.clone(),
            draft,
            is_new,
            secrets: Default::default(),
            pane: Pane::General,
            errors: Vec::new(),
            unsaved: false,
            test: None,
            focus_pane: true,
            team: None,
            revert: false,
            copy: false,
            credentials: None,
            fields: Vec::new(),
            detect: None,
            host_typed: None,
        }
    }

    /// Tests the SSH and VNC ports of the host once its text settles. A
    /// new connection whose host answers VNC and not SSH, as a Windows
    /// with a VNC server, keeps the screen alone. VNC that does not
    /// answer changes nothing: it may listen only to the SSH tunnel.
    fn detect_services(&mut self, ctx: &egui::Context) {
        const SETTLED: Duration = Duration::from_millis(600);
        let host = self.draft.connection.host.trim().to_string();
        let ports = (parse_port(&self.draft.ssh_port), parse_port(&self.draft.vnc_port));
        let (Some(ssh), Some(vnc)) = ports else { return };
        if host.is_empty() {
            self.detect = None;
            return;
        }
        let now = Instant::now();
        let since = match &self.host_typed {
            Some((typed, since)) if *typed == host => *since,
            _ => {
                self.host_typed = Some((host.clone(), now));
                now
            }
        };
        if now.duration_since(since) < SETTLED {
            ctx.request_repaint_after(SETTLED);
            return;
        }
        if !self.detect.as_ref().is_some_and(|detect| detect.is_for(&host, ssh, vnc)) {
            self.detect = Some(Detect::start(ctx, &host, ssh, vnc));
        }
        if let Some(found) = self.detect.as_mut().and_then(Detect::arrived) {
            self.suggest_services(found);
        }
    }

    fn suggest_services(&mut self, found: Found) {
        let services = &mut self.draft.connection.services;
        if self.is_new && *services == Services::ALL && found.vnc && !found.ssh {
            *services = Services { sftp: false, vnc: true, ssh: false };
            self.initial.connection.services = *services;
        }
    }

    /// What the ports said, under the services.
    fn detect_text(&mut self) -> Option<String> {
        let tunnels = self.draft.connection.services.vnc;
        let detect = self.detect.as_mut()?;
        let (ssh, vnc) = detect.ports();
        let Some(found) = detect.found() else {
            return Some(t!("quick-detect-testing", ssh = ssh, vnc = vnc));
        };
        let state = |open| if open { "open" } else { "closed" };
        let answer = t!(
            "quick-detect-found",
            ssh = ssh,
            ssh_state = state(found.ssh),
            vnc = vnc,
            vnc_state = state(found.vnc)
        );
        Some(match (found.ssh, found.vnc) {
            (true, false) if tunnels => format!("{answer} {}", t!("editor-detect-tunnel")),
            (false, true) => format!("{answer} {}", t!("editor-detect-no-ssh")),
            _ => answer,
        })
    }

    /// The editor of a connection just duplicated, "Editar a cópia".
    /// Opens with a service the connection lacks already checked, on the
    /// pane that sets it up: 0 to 2 for SFTP, VNC and SSH. A connection
    /// without an SSH login gets both services of the login.
    pub fn adding_service(mut self, column: usize) -> Self {
        let services = &mut self.draft.connection.services;
        let login = column != 1 && !services.uses_ssh_login();
        match column {
            1 => services.vnc = true,
            _ if login => (services.sftp, services.ssh) = (true, true),
            0 => services.sftp = true,
            _ => services.ssh = true,
        }
        self.pane = if column == 1 { Pane::Vnc } else { Pane::Ssh };
        self.focus_pane = true;
        self
    }

    pub fn duplicated(mut self) -> Self {
        self.copy = true;
        self
    }

    /// A connection of the team catalog `name`: what changes here stays on
    /// this computer, and the group is the team's. `adjusted` when a field
    /// already differs from the team file.
    pub fn with_team(mut self, name: String, adjusted: bool) -> Self {
        self.team = Some(TeamOrigin { name, adjusted });
        self
    }

    pub fn is_dirty(&self) -> bool {
        self.draft != self.initial || self.secrets.iter().any(|secret| secret.change() != Change::Keep)
    }

    /// Whether the editor may close now; with changes it shows the strip
    /// and stays.
    fn request_close(&mut self) -> bool {
        if self.is_dirty() {
            self.unsaved = true;
            self.test = None;
            return false;
        }
        true
    }

    fn save(&mut self, connect: bool) -> FormResult {
        self.draft.split_address();
        match self.draft.finish(&self.credentials.clone().unwrap_or_default()) {
            Ok(connection) => {
                let changes = Secret::ALL
                    .iter()
                    .zip(&self.secrets)
                    .map(|(secret, field)| (*secret, field.change()))
                    .collect();
                FormResult::Save { connection: Box::new(connection), changes, connect }
            }
            Err(errors) => {
                self.pane = errors[0].0.pane();
                self.errors = errors;
                self.focus_pane = true;
                FormResult::Open
            }
        }
    }

    fn error(&self, field: Field) -> Option<&str> {
        self.errors.iter().find(|(f, _)| *f == field).map(|(_, text)| text.as_str())
    }

    /// The connection as it was when the editor opened.
    pub fn initial(&self) -> &Connection {
        &self.initial.connection
    }

    /// The id of the connection being edited.
    pub fn id(&self) -> &str {
        &self.initial.connection.id
    }

    /// The group the connection had when the editor opened.
    pub fn folder(&self) -> &str {
        &self.initial.connection.folder
    }

    /// The SSH login the draft's group gives, with that group.
    fn group_credential(&self) -> Option<(String, GroupCredential)> {
        let credentials = self.credentials.as_ref()?;
        inherited_login(credentials, &self.draft.connection.folder)
            .map(|(group, credential)| (group.to_string(), credential.clone()))
    }

    /// The nearest group with default credentials, which may give only a
    /// VNC password.
    fn credential_group(&self) -> Option<String> {
        let credentials = self.credentials.as_ref()?;
        group_credential(credentials, &self.draft.connection.folder).map(|(group, _)| group.to_string())
    }

    /// The SSH fields show and keep the group credential while the
    /// connection inherits it.
    fn inheriting(&self) -> bool {
        self.draft.connection.inherit && self.group_credential().is_some()
    }

    /// Takes the catalog's group credentials; the first time, the editor
    /// starts from the inherited login without counting it as a change.
    fn set_credentials(&mut self, credentials: &BTreeMap<String, GroupCredential>) {
        if self.credentials.as_ref() == Some(credentials) {
            return;
        }
        let first = self.credentials.is_none();
        self.credentials = Some(credentials.clone());
        if first {
            self.draft.fill_inherited(credentials, &self.hops);
            self.initial.fill_inherited(credentials, &self.hops);
        }
    }

    /// Shows the editor in a modal; `folders`, each path with its label,
    /// feeds the group picker, and `credentials` are the group credentials
    /// of the catalog.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runtime: &Handle,
        folders: &[(String, String)],
        credentials: &BTreeMap<String, GroupCredential>,
    ) -> FormResult {
        self.set_credentials(credentials);
        self.detect_services(ctx);
        // Enter in a one line field sends the form, as Save does; the
        // field lets the focus go on that key, so it is read before.
        let focused = ctx.memory(|memory| memory.focused());
        let typing = focused.is_some_and(|id| self.fields.contains(&id));
        self.fields.clear();
        if self.draft.connection.inherit {
            self.draft.fill_inherited(credentials, &self.hops);
        }
        let mut result = FormResult::Open;
        let mut close = false;
        let modal =
            components::dialog_fixed(ctx, egui::Id::unique("connection-form"), style::DIALOG_WIDE, |ui| {
                let title = if self.team.is_some() {
                    t!("team-form-title")
                } else if self.is_new {
                    t!("catalog-form-new")
                } else if self.copy {
                    t!("catalog-form-copy")
                } else {
                    t!("catalog-form-edit")
                };
                let subtitle = (!self.is_new).then(|| self.initial.connection.name.clone());
                let icon = if self.is_new { Icon::Plus } else { Icon::Edit };
                close |= components::dialog_header(ui, icon, &title, subtitle.as_deref(), true);
                let message = self.unsaved || self.test.is_some();
                let body_height =
                    ui.available_height() - style::DIALOG_FOOTER - if message { MESSAGE_HEIGHT } else { 0.0 };
                let body =
                    egui::Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), body_height));
                self.nav_ui(ui, body);
                let pane = egui::Rect::from_min_max(
                    egui::pos2(body.left() + style::SETTINGS_NAV_WIDTH, body.top()),
                    body.max,
                );
                let mut child = ui.new_child(
                    egui::UiBuilder::new().max_rect(pane).layout(egui::Layout::top_down(egui::Align::Min)),
                );
                self.pane_ui(&mut child, runtime, folders, pane);
                if std::mem::take(&mut self.revert) {
                    result = FormResult::Revert;
                }
                ui.allocate_rect(body, Sense::hover());
                if message {
                    result = self.message_ui(ui);
                }
                if let Some(chosen) = self.footer_ui(ui) {
                    result = chosen;
                }
            });
        let enter = ctx.input(|input| input.key_pressed(egui::Key::Enter) && input.modifiers.is_none());
        // A new connection is made to be used: Enter saves and opens it.
        if enter && typing && matches!(result, FormResult::Open) && !self.unsaved {
            result = self.save(self.is_new);
        }
        // A click on the veil does not close a form, only Esc and the X do.
        let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        if (close || (modal.should_close() && escape))
            && matches!(result, FormResult::Open)
            && self.request_close()
        {
            result = FormResult::Cancel;
        }
        result
    }

    /// The sections in the left column: a service left unchecked takes its
    /// section away, as `editorSync` of the mockup.
    fn nav_ui(&mut self, ui: &mut egui::Ui, body: egui::Rect) {
        let services = self.draft.connection.services;
        let shown: Vec<Pane> = Pane::ALL
            .into_iter()
            .filter(|pane| match pane {
                Pane::General => true,
                Pane::Ssh | Pane::Ports => services.uses_ssh_login(),
                Pane::Vnc => services.vnc,
            })
            .collect();
        if !shown.contains(&self.pane) {
            self.pane = Pane::General;
        }
        let rect = egui::Rect::from_min_size(body.min, vec2(style::SETTINGS_NAV_WIDTH, body.height()));
        let labels: Vec<String> = shown.iter().map(|pane| pane.label()).collect();
        let chosen = shown.iter().position(|pane| *pane == self.pane).unwrap_or(0);
        if let Some(index) = components::side_nav(ui, rect, &labels, chosen) {
            self.pane = shown[index];
        }
    }

    fn pane_ui(
        &mut self,
        ui: &mut egui::Ui,
        runtime: &Handle,
        folders: &[(String, String)],
        rect: egui::Rect,
    ) {
        egui::ScrollArea::vertical()
            .id_salt("editor-pane")
            .max_height(rect.height())
            .auto_shrink(false)
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(style::SPACE_6 as i8, style::SPACE_4 as i8))
                    .show(ui, |ui| {
                        ui.set_width(rect.width() - 2.0 * style::SPACE_6);
                        ui.spacing_mut().item_spacing = vec2(style::SPACE_2, style::SPACE_4);
                        if let Some(team) = &self.team {
                            let team_name = team.name.as_str();
                            if team.adjusted {
                                components::note_box(
                                    ui,
                                    Icon::Edit,
                                    &t!("team-form-adjusted", team = team_name),
                                );
                                let revert = components::button(t!("team-form-revert")).icon(Icon::Refresh);
                                self.revert |= ui.add(revert).clicked();
                            } else {
                                components::note_box(
                                    ui,
                                    Icon::Lock,
                                    &t!("team-form-local", team = team_name),
                                );
                            }
                        }
                        match self.pane {
                            Pane::General => self.general_ui(ui, folders),
                            Pane::Ssh => self.ssh_ui(ui, runtime, folders),
                            Pane::Ports => self.ports_ui(ui),
                            Pane::Vnc => self.vnc_ui(ui, runtime),
                        }
                    });
            });
    }

    /// A text field of the form grid; takes the focus when the pane opens
    /// and this is the first field, or the field in error. The error takes
    /// a row of its own under the field.
    fn text_row(
        &mut self,
        ui: &mut egui::Ui,
        label: &str,
        field: Option<Field>,
        first: bool,
        edit: impl FnOnce(&mut Draft) -> egui::TextEdit<'_>,
    ) -> egui::Response {
        components::form_label(ui, label);
        let error = field.and_then(|field| self.error(field)).map(str::to_string);
        let response = components::form_field(ui, edit(&mut self.draft), error.is_some());
        self.focus_and_clear(&response, field, first);
        ui.end_row();
        if let Some(error) = error {
            error_row(ui, &error);
        }
        response
    }

    /// The focus the pane gives `response`, and the error it clears once
    /// typed into.
    fn focus_and_clear(&mut self, response: &egui::Response, field: Option<Field>, first: bool) {
        self.fields.push(response.id);
        let wants_focus = self.focus_pane
            && match &self.errors.first() {
                Some((f, _)) => Some(*f) == field,
                None => first,
            };
        if wants_focus {
            response.request_focus();
            self.focus_pane = false;
        }
        if response.changed()
            && let Some(field) = field
        {
            self.errors.retain(|(f, _)| *f != field);
        }
    }

    fn general_ui(&mut self, ui: &mut egui::Ui, folders: &[(String, String)]) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            components::form_grid(ui, "editor-general", |ui| {
                self.text_row(ui, &t!("catalog-form-name"), None, true, |draft| {
                    egui::TextEdit::singleline(&mut draft.connection.name)
                        .hint_text(t!("editor-name-hint"))
                        .desired_width(f32::INFINITY)
                });
                let host = self.text_row(ui, &t!("catalog-form-host"), Some(Field::Host), false, |draft| {
                    egui::TextEdit::singleline(&mut draft.connection.host)
                        .hint_text(
                            egui::RichText::new(t!("catalog-form-host-hint"))
                                .font(style::monospace(style::TEXT_BODY)),
                        )
                        .font(style::monospace(style::TEXT_BODY))
                        .desired_width(f32::INFINITY)
                });
                // Split once the typing ends: while typing, the field would
                // lose what follows the `@`.
                if host.lost_focus() {
                    self.draft.split_address();
                }
                components::form_label(ui, &t!("editor-group"));
                let folder = &mut self.draft.connection.folder;
                let shown = match folders.iter().find(|(path, _)| path == folder) {
                    _ if folder.is_empty() => t!("editor-no-group"),
                    Some((_, label)) => label.clone(),
                    None => folder.clone(),
                };
                // The group of a team connection is the team's.
                ui.add_enabled_ui(self.team.is_none(), |ui| {
                    egui::ComboBox::from_id_salt("editor-folder")
                        .selected_text(shown)
                        .width(ui.available_width())
                        .height(f32::INFINITY)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(folder, String::new(), t!("editor-no-group"));
                            for (path, label) in folders {
                                ui.selectable_value(folder, path.clone(), label);
                            }
                        });
                });
                ui.end_row();
                self.text_row(ui, &t!("catalog-form-tags"), None, false, |draft| {
                    egui::TextEdit::singleline(&mut draft.tags)
                        .hint_text(t!("catalog-form-tags-hint"))
                        .desired_width(f32::INFINITY)
                });
                components::form_label(ui, &t!("editor-notes"));
                components::text_area(
                    ui,
                    egui::TextEdit::multiline(&mut self.draft.connection.notes)
                        .hint_text(t!("editor-notes-hint"))
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                    NOTES_HEIGHT,
                );
                ui.end_row();
            });
            components::section_title(ui, &t!("editor-services"));
            let services = &mut self.draft.connection.services;
            let before = *services;
            let gap = style::SPACE_2;
            let width = (ui.available_width() - 2.0 * gap) / 3.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                service_pick(ui, width, &mut services.sftp, "SFTP", &t!("editor-service-sftp"));
                service_pick(ui, width, &mut services.vnc, "VNC", &t!("editor-service-vnc"));
                service_pick(ui, width, &mut services.ssh, "SSH", &t!("editor-service-ssh"));
            });
            if *services != before {
                self.errors.retain(|(f, _)| *f != Field::Services);
            }
            if let Some(error) = self.error(Field::Services).map(str::to_string) {
                ui.add_space(style::SPACE_1);
                components::field_error(ui, &error);
            }
            ui.add_space(style::SPACE_2);
            if let Some(text) = self.detect_text() {
                pane_note(ui, &text);
                ui.add_space(style::SPACE_1);
            }
            pane_note(ui, &t!("editor-services-note"));
        });
    }

    fn ssh_ui(&mut self, ui: &mut egui::Ui, runtime: &Handle, folders: &[(String, String)]) {
        if let Some((group, credential)) = self.group_credential() {
            let label = folders
                .iter()
                .find(|(path, _)| *path == group)
                .map_or_else(|| group.replace('/', " / "), |(_, label)| label.clone());
            self.inherit_row(ui, &label, &credential);
        }
        let inheriting = self.inheriting();
        let saved_hint = if self.is_new { String::new() } else { t!("catalog-form-saved-hint") };
        components::form_grid(ui, "editor-ssh", |ui| {
            self.text_row(ui, &t!("catalog-form-port"), Some(Field::SshPort), true, |draft| {
                egui::TextEdit::singleline(&mut draft.ssh_port)
                    .font(style::monospace(style::TEXT_BODY))
                    .desired_width(FIELD_PORT)
            });
            // The inherited login shows locked, as the mockup's disabled fields.
            if inheriting {
                ui.disable();
            }
            self.text_row(ui, &t!("catalog-form-user"), Some(Field::User), false, |draft| {
                egui::TextEdit::singleline(&mut draft.connection.ssh.user).desired_width(f32::INFINITY)
            });
            components::form_label(ui, &t!("editor-auth"));
            let modes = [
                (None, t!("catalog-form-password")),
                (None, t!("editor-auth-key")),
                (None, t!("editor-auth-agent")),
            ];
            let chosen = self.draft.auth as usize;
            if let Some(index) = components::segmented(ui, &modes, chosen, &t!("editor-auth")) {
                self.draft.auth = [Auth::Password, Auth::Key, Auth::Agent][index];
            }
            ui.end_row();
            match self.draft.auth {
                Auth::Password => {
                    secret_row(ui, &t!("catalog-form-password"), &mut self.secrets[1], &saved_hint);
                    components::form_hint(ui, &t!("editor-password-vault"));
                }
                Auth::Key => {
                    self.key_file_row(ui, runtime);
                    let hint = if self.is_new { t!("editor-passphrase-hint") } else { saved_hint.clone() };
                    secret_row(ui, &t!("editor-key-passphrase"), &mut self.secrets[2], &hint);
                }
                Auth::Agent => {
                    ui.label("");
                    note_box(ui, &t!("editor-agent-note"));
                    ui.end_row();
                }
            }
            self.jump_rows(ui);
        });
    }

    /// `.inh-row`: where the login comes from, and the switch between the
    /// group's and one of its own.
    fn inherit_row(&mut self, ui: &mut egui::Ui, group: &str, credential: &GroupCredential) {
        let theme = theme::current(ui.ctx());
        let inheriting = self.draft.connection.inherit;
        egui::Frame::new()
            .fill(theme.panel.color32())
            .stroke(Stroke::new(style::STROKE_THIN, theme.border.color32()))
            .corner_radius(CornerRadius::same(style::RADIUS_M))
            .inner_margin(Margin::symmetric(style::SPACE_3 as i8, style::SPACE_2 as i8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = style::SPACE_3;
                    let button =
                        if inheriting { t!("editor-inherit-override") } else { t!("editor-inherit-back") };
                    let button_width = 2.0 * (style::SPACE_2 + style::STROKE_THIN)
                        + ui.fonts_mut(|fonts| {
                            fonts
                                .layout_no_wrap(
                                    button.clone(),
                                    egui::FontId::new(style::TEXT_CAPTION, style::medium()),
                                    Color32::WHITE,
                                )
                                .size()
                                .x
                        });
                    let caption = egui::FontId::proportional(style::TEXT_CAPTION);
                    let mut job = egui::text::LayoutJob::default();
                    let text = theme.text.color32();
                    if inheriting {
                        job.append(
                            &t!("editor-inherit-from"),
                            0.0,
                            egui::TextFormat::simple(caption.clone(), text),
                        );
                        job.append(
                            group,
                            0.0,
                            egui::TextFormat::simple(
                                style::strong(style::TEXT_CAPTION),
                                theme.text_strong.color32(),
                            ),
                        );
                        job.append(": ", 0.0, egui::TextFormat::simple(caption, text));
                        let summary = credential_text(credential, &self.hops);
                        job.append(
                            &summary,
                            0.0,
                            egui::TextFormat::simple(style::monospace(style::TEXT_CAPTION), text),
                        );
                    } else {
                        job.append(
                            &t!("editor-inherit-own", group = group),
                            0.0,
                            egui::TextFormat::simple(caption, text),
                        );
                    }
                    job.wrap.max_width = ui.available_width() - button_width - style::SPACE_3;
                    ui.allocate_ui(vec2(job.wrap.max_width, style::CONTROL_HEIGHT_SMALL), |ui| {
                        ui.set_width(job.wrap.max_width);
                        ui.add(egui::Label::new(job).wrap());
                    });
                    if ui.add(components::button(button).small()).clicked() {
                        // Overriding starts from the inherited values, unlocked.
                        self.draft.connection.inherit = !inheriting;
                        self.focus_pane = inheriting;
                    }
                });
            });
    }

    /// "Arquivo da chave" with "Procurar…" and "Escolher…", which lists the
    /// private keys of the keys folder.
    fn key_file_row(&mut self, ui: &mut egui::Ui, runtime: &Handle) {
        components::form_label(ui, &t!("editor-key-file"));
        let error = self.error(Field::KeyFile).map(str::to_string);
        ui.horizontal(|ui| {
            let pick_width = 87.0;
            let room = vec2(ui.available_width() - pick_width - style::SPACE_2, style::CONTROL_HEIGHT);
            let response = ui
                .allocate_ui(room, |ui| {
                    components::path_field(
                        ui,
                        runtime,
                        "editor-key-file",
                        &mut self.draft.key_file,
                        PathPick::File(&[]),
                        Some(&t!("editor-key-file-hint")),
                        error.is_some(),
                    )
                })
                .inner;
            self.focus_and_clear(&response, Some(Field::KeyFile), false);
            let keys = private_keys();
            let pick = ui.add_enabled(!keys.is_empty(), components::button(t!("editor-key-pick")));
            let pick = pick.on_disabled_hover_text(t!("editor-key-pick-none"));
            egui::Popup::menu(&pick).show(|ui| {
                for key in &keys {
                    let label =
                        key.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                    if ui.button(label).clicked() {
                        self.draft.key_file = key.display().to_string();
                        self.errors.retain(|(f, _)| *f != Field::KeyFile);
                    }
                }
            });
        });
        ui.end_row();
        if let Some(error) = error {
            error_row(ui, &error);
        }
    }

    /// "Jump host": a catalog connection with SSH and no jump of its own, or
    /// a typed address.
    fn jump_rows(&mut self, ui: &mut egui::Ui) {
        components::form_label(ui, &t!("editor-jump"));
        let hop_label = |hop: &Hop| format!("{} ({})", hop.name, hop.address);
        let shown = match &self.draft.jump {
            JumpPick::Direct => t!("editor-jump-direct"),
            JumpPick::Catalog(id) => {
                self.hops.iter().find(|hop| &hop.id == id).map(hop_label).unwrap_or_else(|| id.clone())
            }
            JumpPick::Other => t!("editor-jump-other"),
        };
        let before = self.draft.jump.clone();
        egui::ComboBox::from_id_salt("editor-jump")
            .selected_text(shown)
            .width(ui.available_width())
            .height(f32::INFINITY)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.draft.jump, JumpPick::Direct, t!("editor-jump-direct"));
                for hop in &self.hops {
                    ui.selectable_value(
                        &mut self.draft.jump,
                        JumpPick::Catalog(hop.id.clone()),
                        hop_label(hop),
                    );
                }
                ui.selectable_value(&mut self.draft.jump, JumpPick::Other, t!("editor-jump-other"));
            });
        ui.end_row();
        if self.draft.jump != before {
            self.errors.retain(|(f, _)| *f != Field::Jump);
        }
        if self.draft.jump == JumpPick::Other {
            ui.label("");
            let error = self.error(Field::Jump).map(str::to_string);
            let response = components::form_field(
                ui,
                egui::TextEdit::singleline(&mut self.draft.jump_other)
                    .hint_text(
                        egui::RichText::new(t!("editor-jump-other-hint"))
                            .font(style::monospace(style::TEXT_BODY)),
                    )
                    .font(style::monospace(style::TEXT_BODY))
                    .desired_width(f32::INFINITY),
                error.is_some(),
            );
            if before != JumpPick::Other || (self.focus_pane && error.is_some()) {
                response.request_focus();
                self.focus_pane = false;
            }
            if response.changed() {
                self.errors.retain(|(f, _)| *f != Field::Jump);
            }
            self.fields.push(response.id);
            ui.end_row();
            if let Some(error) = error {
                error_row(ui, &error);
            }
        }
        let hint = match &self.draft.jump {
            JumpPick::Direct => None,
            JumpPick::Catalog(id) => self
                .hops
                .iter()
                .find(|hop| &hop.id == id)
                .map(|hop| t!("editor-jump-hint-catalog", name = hop.name.clone())),
            JumpPick::Other => Some(t!("editor-jump-hint-other")),
        };
        if let Some(hint) = hint {
            components::form_hint(ui, &hint);
        }
    }

    /// The forwards of the connection: `-L` listens here, `-R` on the server.
    fn ports_ui(&mut self, ui: &mut egui::Ui) {
        pane_note(ui, &t!("editor-ports-note"));
        let before = self.draft.forwards.clone();
        if self.draft.forwards.is_empty() {
            note_box(ui, &t!("editor-forwards-empty"));
        } else {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                self.forward_table(ui);
                pane_note(ui, &t!("editor-forwards-legend"));
            });
        }
        if self.draft.forwards != before {
            self.errors.retain(|(f, _)| *f != Field::Forwards);
        }
        if let Some(error) = self.error(Field::Forwards).map(str::to_string) {
            components::field_error(ui, &error);
        }
        if ui.add(components::button(t!("editor-forward-add")).icon(Icon::Plus)).clicked() {
            self.draft.forwards.push(ForwardRow::new());
            self.focus_pane = true;
        }
    }

    /// `.fw-table`: Tipo 112, Escuta 72, Destino the rest, Porta 64,
    /// "Ao conectar" 76 and the remove button, 8 px apart.
    fn forward_table(&mut self, ui: &mut egui::Ui) {
        let focus_last = std::mem::take(&mut self.focus_pane);
        let count = self.draft.forwards.len();
        let mut remove = None;
        let gap = style::SPACE_2;
        let fixed = FORWARD_KIND + FORWARD_LISTEN + FORWARD_PORT + FORWARD_AUTO + style::CONTROL_HEIGHT_SMALL;
        let host_width = ui.available_width() - fixed - 5.0 * gap;
        let widths = [FORWARD_KIND, FORWARD_LISTEN, host_width, FORWARD_PORT, FORWARD_AUTO];
        let font = style::monospace(style::TEXT_CAPTION);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let headers = [
                t!("editor-forward-type"),
                t!("editor-forward-listen"),
                t!("editor-forward-host"),
                t!("catalog-form-port"),
                t!("editor-forward-auto"),
            ];
            for (header, width) in headers.into_iter().zip(widths) {
                ui.allocate_ui(vec2(width, 16.0), |ui| {
                    ui.set_width(width);
                    ui.label(egui::RichText::new(header).size(style::TEXT_CAPTION).weak());
                });
            }
        });
        for (index, row) in self.draft.forwards.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let kind = if row.remote { t!("editor-forward-remote") } else { t!("editor-forward-local") };
                egui::ComboBox::from_id_salt(("editor-forward-kind", index))
                    .selected_text(egui::RichText::new(kind).size(style::TEXT_CAPTION))
                    .width(FORWARD_KIND)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut row.remote, false, t!("editor-forward-local"));
                        ui.selectable_value(&mut row.remote, true, t!("editor-forward-remote"));
                    });
                let listen = components::field(
                    ui,
                    egui::TextEdit::singleline(&mut row.listen)
                        .hint_text(egui::RichText::new("15432").font(font.clone()))
                        .font(font.clone())
                        .desired_width(FORWARD_LISTEN),
                    None,
                );
                if focus_last && index + 1 == count {
                    listen.request_focus();
                }
                components::field(
                    ui,
                    egui::TextEdit::singleline(&mut row.host).font(font.clone()).desired_width(host_width),
                    None,
                );
                components::field(
                    ui,
                    egui::TextEdit::singleline(&mut row.port)
                        .hint_text(egui::RichText::new("5432").font(font.clone()))
                        .font(font.clone())
                        .desired_width(FORWARD_PORT),
                    None,
                );
                ui.allocate_ui(vec2(FORWARD_AUTO, style::CONTROL_HEIGHT), |ui| {
                    ui.set_width(FORWARD_AUTO);
                    components::checkbox(ui, &mut row.auto, t!("editor-forward-start"));
                });
                let hint = t!("editor-forward-remove", number = index + 1);
                if components::icon_button(ui, Icon::Trash, hint).clicked() {
                    remove = Some(index);
                }
            });
        }
        if let Some(index) = remove {
            self.draft.forwards.remove(index);
        }
    }

    fn vnc_ui(&mut self, ui: &mut egui::Ui, runtime: &Handle) {
        let saved_hint = if self.is_new { String::new() } else { t!("catalog-form-saved-hint") };
        let uses_ssh = self.draft.connection.services.uses_ssh_login();
        components::form_grid(ui, "editor-vnc", |ui| {
            self.text_row(ui, &t!("catalog-form-port"), Some(Field::VncPort), true, |draft| {
                egui::TextEdit::singleline(&mut draft.vnc_port)
                    .font(style::monospace(style::TEXT_BODY))
                    .desired_width(FIELD_PORT)
            });
            self.text_row(ui, &t!("catalog-form-user"), None, false, |draft| {
                egui::TextEdit::singleline(&mut draft.connection.vnc.user)
                    .hint_text(t!("editor-vnc-user-hint"))
                    .desired_width(f32::INFINITY)
            });
            secret_row(ui, &t!("catalog-form-password"), &mut self.secrets[0], &saved_hint);
            components::form_label(ui, &t!("editor-vnc-ca"));
            let response = components::path_field(
                ui,
                runtime,
                "editor-vnc-ca",
                &mut self.draft.connection.vnc.ca_file,
                PathPick::File(CERTIFICATES),
                Some(&t!("editor-vnc-ca-hint")),
                false,
            );
            self.focus_and_clear(&response, None, false);
            ui.end_row();
            if let Some(group) = self.credential_group() {
                let label = group.replace('/', " / ");
                if !uses_ssh {
                    // Without the SSH pane, the switch to inherit lives here.
                    ui.label("");
                    components::checkbox(
                        ui,
                        &mut self.draft.connection.inherit,
                        t!("editor-vnc-inherit", group = label.as_str()),
                    );
                    ui.end_row();
                }
                let hint = if self.draft.connection.inherit {
                    t!("editor-vnc-inherited", group = label.as_str())
                } else {
                    t!("editor-vnc-own", group = label.as_str())
                };
                components::form_hint(ui, &hint);
            }
            components::form_label(ui, &t!("editor-tunnel"));
            let mut shown = self.shows_tunnel();
            let tunnel = if uses_ssh { &mut self.draft.connection.vnc.tunnel } else { &mut shown };
            ui.add_enabled_ui(uses_ssh, |ui| components::checkbox(ui, tunnel, t!("editor-tunnel-check")));
            ui.end_row();
            let hint = if !uses_ssh {
                t!("catalog-form-tunnel-disabled")
            } else if self.draft.jump != JumpPick::Direct {
                t!("editor-tunnel-hint-jump")
            } else {
                t!("editor-tunnel-hint")
            };
            if uses_ssh {
                components::form_hint(ui, &hint);
            } else {
                // Without the tunnel the screen crosses the network in the clear.
                ui.label("");
                let warn = theme::current(ui.ctx()).warn.color32();
                ui.add(
                    egui::Label::new(egui::RichText::new(hint).size(style::TEXT_CAPTION).color(warn)).wrap(),
                );
                ui.end_row();
            }
            components::form_label(ui, &t!("editor-view-only"));
            let modes = [
                (None, t!("editor-view-only-group")),
                (None, t!("editor-view-only-control")),
                (None, t!("editor-view-only-on")),
            ];
            let view_only = &mut self.draft.connection.vnc.view_only;
            let chosen = match view_only {
                None => 0,
                Some(false) => 1,
                Some(true) => 2,
            };
            if let Some(index) = components::segmented(ui, &modes, chosen, &t!("editor-view-only")) {
                *view_only = [None, Some(false), Some(true)][index];
            }
            ui.end_row();
        });
    }

    /// The tunnel rides the SSH login: without it the box reads off, while
    /// the draft keeps the choice for when SSH is checked again.
    fn shows_tunnel(&self) -> bool {
        self.draft.connection.services.uses_ssh_login() && self.draft.connection.vnc.tunnel
    }

    /// The strip over the footer: the test result or the unsaved changes.
    fn message_ui(&mut self, ui: &mut egui::Ui) -> FormResult {
        let theme = theme::current(ui.ctx());
        let mut result = FormResult::Open;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), MESSAGE_HEIGHT), Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::ZERO, theme.panel.color32());
        ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, theme.border.color32()));
        let inner = rect.shrink2(vec2(style::SPACE_4, 0.0));
        let mut child = ui.new_child(
            egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        child.spacing_mut().item_spacing.x = style::SPACE_2;
        if self.unsaved {
            child.label(
                egui::RichText::new(t!("editor-unsaved"))
                    .size(style::TEXT_CAPTION)
                    .color(theme.text_strong.color32()),
            );
            let discard = child.add(components::danger(t!("editor-discard")).small());
            if !child.memory(|memory| memory.focused().is_some()) {
                discard.request_focus();
            }
            if discard.clicked() {
                result = FormResult::Cancel;
            }
            if child.add(components::button(t!("editor-keep-editing")).small()).clicked() {
                self.unsaved = false;
                self.focus_pane = true;
            }
        } else if let Some(test) = &self.test {
            child.spacing_mut().item_spacing.x = style::SPACE_3;
            for probe in test.probes() {
                let (color, text) = match &probe.state {
                    ProbeState::Testing => (theme.warn, t!("editor-test-testing")),
                    ProbeState::Answered(text) => (theme.ok, text.clone()),
                    ProbeState::Untested(text) => (theme.text_weak, text.clone()),
                    ProbeState::Failed(text) => (theme.danger, text.clone()),
                };
                child.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = style::SPACE_1 + 2.0;
                    let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.0, color.color32());
                    ui.label(
                        egui::RichText::new(format!("{} {}: {text}", probe.service, probe.port))
                            .size(style::TEXT_CAPTION),
                    );
                });
            }
            if test.probes().iter().any(|probe| matches!(probe.state, ProbeState::Testing)) {
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            }
        }
        result
    }

    fn footer_ui(&mut self, ui: &mut egui::Ui) -> Option<FormResult> {
        let mut test = false;
        let (cancel, save, save_connect) = components::dialog_footer(
            ui,
            |ui| test = ui.add(components::button(t!("editor-test")).icon(Icon::Activity)).clicked(),
            |ui| {
                (
                    ui.add(components::button(t!("catalog-form-cancel"))).clicked(),
                    ui.add(components::button(t!("catalog-form-save"))).clicked(),
                    ui.add(components::primary(t!("editor-save-connect"))).clicked(),
                )
            },
        );
        if test {
            self.start_test();
        }
        if save_connect {
            Some(self.save(true))
        } else if save {
            Some(self.save(false))
        } else if cancel && self.request_close() {
            Some(FormResult::Cancel)
        } else {
            None
        }
    }

    fn start_test(&mut self) {
        let host = self.draft.connection.host.trim().to_string();
        self.unsaved = false;
        if host.is_empty() {
            self.errors = vec![(Field::Host, t!("editor-test-missing-host"))];
            self.pane = Pane::General;
            self.focus_pane = true;
            self.test = None;
            return;
        }
        let services = &self.draft.connection.services;
        let mut targets = Vec::new();
        if services.uses_ssh_login() {
            targets.push((Service::Ssh, parse_port(&self.draft.ssh_port)));
        }
        if services.vnc {
            let tunnel = services.uses_ssh_login() && self.draft.connection.vnc.tunnel;
            targets.push((
                if tunnel { Service::VncTunnel } else { Service::Vnc },
                parse_port(&self.draft.vnc_port),
            ));
        }
        self.test = Some(ConnectionTest::start(&host, targets));
    }
}

/// The error of the field in the row above, in a row of its own.
fn error_row(ui: &mut egui::Ui, error: &str) {
    ui.label("");
    components::field_error(ui, error);
    ui.end_row();
}

/// `credText` of the mockup: user, how it logs in and the jump.
fn credential_text(credential: &GroupCredential, hops: &[Hop]) -> String {
    let auth = match credential.auth {
        CredentialAuth::Password => t!("editor-inherit-password"),
        CredentialAuth::Key => t!(
            "editor-inherit-key",
            path = credential.key_file.as_ref().map(|path| path.display().to_string()).unwrap_or_default()
        ),
        CredentialAuth::Agent => t!("editor-inherit-agent"),
    };
    let jump = (!credential.jump.is_empty()).then(|| {
        let name = hops
            .iter()
            .find(|hop| hop.id == credential.jump)
            .map_or(credential.jump.as_str(), |hop| hop.name.as_str());
        t!("editor-inherit-via", name = name)
    });
    [Some(credential.user.clone()).filter(|user| !user.is_empty()), Some(auth), jump]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Private keys of `~/.ssh`: the files that have a `.pub` next to them.
fn private_keys() -> Vec<PathBuf> {
    let Some(dir) = std::env::home_dir().map(|home| home.join(".ssh")) else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut keys: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.is_file()
                && path.with_extension("pub").is_file()
                && path.extension().is_none_or(|ext| ext != "pub")
        })
        .collect();
    keys.sort();
    keys
}

fn pane_note(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(style::TEXT_CAPTION).weak());
}

fn note_box(ui: &mut egui::Ui, text: &str) {
    let theme = theme::current(ui.ctx());
    egui::Frame::new()
        .fill(theme.panel.color32())
        .stroke(Stroke::new(1.0, theme.border.color32()))
        .corner_radius(CornerRadius::same(style::RADIUS_M))
        .inner_margin(Margin::symmetric(style::SPACE_3 as i8, style::SPACE_2 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let text = egui::RichText::new(text).size(style::TEXT_CAPTION).color(theme.text.color32());
            ui.add(egui::Label::new(text).wrap());
        });
}

/// One box of "Services of this machine": checked takes the accent border
/// and the selection fill, as `.svc-pick` in the mockup.
fn service_pick(ui: &mut egui::Ui, width: f32, on: &mut bool, name: &str, what: &str) {
    let theme = theme::current(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(width, 36.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, name));
    if response.clicked() {
        *on = !*on;
    }
    let painter = ui.painter();
    let radius = CornerRadius::same(style::RADIUS_M);
    if *on {
        painter.rect_filled(rect, radius, theme.selection.color32());
    } else if response.hovered() {
        painter.rect_filled(rect, radius, theme.hover.color32());
    }
    let border = if *on { theme.accent } else { theme.border_strong };
    painter.rect_stroke(rect, radius, Stroke::new(1.0, border.color32()), egui::StrokeKind::Inside);
    let size = style::CHECK_SIZE;
    let check = egui::Rect::from_center_size(
        rect.left_center() + vec2(style::SPACE_3 + size / 2.0, 0.0),
        vec2(size, size),
    );
    if *on {
        painter.rect_filled(check, CornerRadius::same(style::RADIUS_S), theme.accent_fill.color32());
        icons::paint(painter, check.shrink(2.0), Icon::Check, theme.on_accent.color32());
    } else {
        painter.rect_stroke(
            check,
            CornerRadius::same(style::RADIUS_S),
            Stroke::new(1.0, theme.border_strong.color32()),
            egui::StrokeKind::Inside,
        );
    }
    let name_pos = check.right_center() + vec2(style::SPACE_2, 0.0);
    let galley =
        painter.layout_no_wrap(name.into(), style::strong(style::TEXT_BODY), theme.text_strong.color32());
    let name_width = galley.size().x;
    painter.galley(name_pos - vec2(0.0, galley.size().y / 2.0), galley, Color32::PLACEHOLDER);
    painter.text(
        name_pos + vec2(name_width + style::SPACE_1 + 2.0, 0.0),
        egui::Align2::LEFT_CENTER,
        what,
        egui::FontId::proportional(style::TEXT_CAPTION),
        theme.text_weak.color32(),
    );
    components::focus_ring(ui, &response, 0.0);
}

fn secret_row(ui: &mut egui::Ui, label: &str, field: &mut SecretField, hint: &str) {
    components::form_label(ui, label);
    components::form_field(
        ui,
        egui::TextEdit::singleline(&mut field.typed)
            .password(true)
            .hint_text(hint)
            .desired_width(f32::INFINITY),
        false,
    );
    ui.end_row();
}

/// What the group credential window asks the app to do.
pub enum GroupCredentialResult {
    Open,
    Cancel,
    /// `None` removes the group's credential; a typed password goes to the
    /// vault of the group, where the connections that inherit read it.
    Save {
        credential: Option<GroupCredential>,
        ssh_password: Option<String>,
        vnc_password: Option<String>,
    },
}

/// `groupCredDialog` of the mockup: the default login of a group.
pub struct GroupCredentialForm {
    group: String,
    label: String,
    user: String,
    auth: Auth,
    key_file: String,
    jump: String,
    password: String,
    vnc_password: String,
    /// One forward per line, as `ports::forward_text` writes it.
    forwards: String,
    /// The first line of `forwards` that does not read, from 1.
    bad_forward: Option<usize>,
    /// Not edited here; kept as the catalog file has it.
    host_keys: Option<crate::prefs::HostKeys>,
    existed: bool,
    hops: Vec<Hop>,
    inheriting: usize,
    focus: bool,
}

impl GroupCredentialForm {
    pub fn new(catalog: &crate::catalog::Catalog, group: &str) -> Self {
        let saved = catalog.folder_credentials.get(group);
        let credential = saved.cloned().unwrap_or_default();
        Self {
            group: group.to_string(),
            label: catalog.folder_label(group),
            user: credential.user,
            auth: match credential.auth {
                CredentialAuth::Password => Auth::Password,
                CredentialAuth::Key => Auth::Key,
                CredentialAuth::Agent => Auth::Agent,
            },
            key_file: credential.key_file.map(|path| path.display().to_string()).unwrap_or_default(),
            jump: credential.jump,
            password: String::new(),
            vnc_password: String::new(),
            forwards: credential
                .forwards
                .iter()
                .map(crate::ports::forward_text)
                .collect::<Vec<_>>()
                .join("\n"),
            bad_forward: None,
            host_keys: credential.host_keys,
            existed: saved.is_some(),
            hops: Hop::list(&catalog.connections, ""),
            inheriting: catalog.connections.iter().filter(|c| c.inherit && c.in_folder(group)).count(),
            focus: true,
        }
    }

    pub fn group(&self) -> &str {
        &self.group
    }

    pub fn show(&mut self, ctx: &egui::Context, runtime: &Handle) -> GroupCredentialResult {
        let mut result = GroupCredentialResult::Open;
        let title = t!("group-credential-title", group = self.label.as_str());
        let response = components::dialog(ctx, egui::Id::unique("group-credential"), style::DIALOG_M, |ui| {
            if components::dialog_header(ui, Icon::Key, &title, None, true) {
                result = GroupCredentialResult::Cancel;
            }
            components::dialog_body(ui, |ui| {
                let mut note = t!("group-credential-note");
                if self.inheriting > 0 {
                    note = format!("{note} {}", t!("group-credential-count", count = self.inheriting));
                }
                ui.add(egui::Label::new(egui::RichText::new(note).size(style::TEXT_CAPTION).weak()).wrap());
                components::form_grid(ui, "group-credential", |ui| {
                    components::form_label(ui, &t!("catalog-form-user"));
                    let user = components::form_field(
                        ui,
                        egui::TextEdit::singleline(&mut self.user).desired_width(f32::INFINITY),
                        false,
                    );
                    if std::mem::take(&mut self.focus) {
                        user.request_focus();
                    }
                    ui.end_row();
                    components::form_label(ui, &t!("editor-auth"));
                    let modes = [
                        (None, t!("catalog-form-password")),
                        (None, t!("editor-auth-key")),
                        (None, t!("editor-auth-agent")),
                    ];
                    if let Some(index) =
                        components::segmented(ui, &modes, self.auth as usize, &t!("editor-auth"))
                    {
                        self.auth = [Auth::Password, Auth::Key, Auth::Agent][index];
                    }
                    ui.end_row();
                    match self.auth {
                        Auth::Password => {
                            components::form_label(ui, &t!("catalog-form-password"));
                            components::form_field(
                                ui,
                                egui::TextEdit::singleline(&mut self.password)
                                    .password(true)
                                    .hint_text(t!("group-credential-password-hint"))
                                    .desired_width(f32::INFINITY),
                                false,
                            );
                            ui.end_row();
                        }
                        Auth::Key => {
                            components::form_label(ui, &t!("editor-key-file"));
                            components::path_field(
                                ui,
                                runtime,
                                "group-credential-key",
                                &mut self.key_file,
                                PathPick::File(&[]),
                                Some(&t!("editor-key-file-hint")),
                                false,
                            );
                            ui.end_row();
                        }
                        Auth::Agent => {
                            ui.label("");
                            note_box(ui, &t!("group-credential-agent"));
                            ui.end_row();
                        }
                    }
                    components::form_label(ui, &t!("editor-jump"));
                    let shown = self
                        .hops
                        .iter()
                        .find(|hop| hop.id == self.jump)
                        .map_or_else(|| t!("group-credential-no-jump"), |hop| hop.name.clone());
                    egui::ComboBox::from_id_salt("group-credential-jump")
                        .selected_text(shown)
                        .width(ui.available_width())
                        .height(f32::INFINITY)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.jump,
                                String::new(),
                                t!("group-credential-no-jump"),
                            );
                            for hop in &self.hops {
                                ui.selectable_value(&mut self.jump, hop.id.clone(), &hop.name);
                            }
                        });
                    ui.end_row();
                    components::form_label(ui, &t!("group-credential-vnc-password"));
                    components::form_field(
                        ui,
                        egui::TextEdit::singleline(&mut self.vnc_password)
                            .password(true)
                            .hint_text(t!("group-credential-password-hint"))
                            .desired_width(f32::INFINITY),
                        false,
                    );
                    ui.end_row();
                    components::form_hint(ui, &t!("group-credential-vnc-note"));
                    components::form_label(ui, &t!("group-credential-forwards"));
                    components::form_field(
                        ui,
                        egui::TextEdit::multiline(&mut self.forwards)
                            .desired_rows(2)
                            .hint_text(
                                egui::RichText::new(t!("group-credential-forwards-hint"))
                                    .font(style::monospace(style::TEXT_BODY)),
                            )
                            .font(style::monospace(style::TEXT_BODY))
                            .desired_width(f32::INFINITY),
                        self.bad_forward.is_some(),
                    );
                    ui.end_row();
                    if let Some(line) = self.bad_forward {
                        ui.label("");
                        components::field_error(ui, &t!("group-credential-forward-invalid", line = line));
                        ui.end_row();
                    }
                    components::form_hint(ui, &t!("group-credential-forwards-note"));
                });
            });
            let existed = self.existed;
            let mut remove = false;
            let mut chosen = None;
            components::dialog_footer(
                ui,
                |ui| {
                    remove = existed && ui.add(components::danger(t!("group-credential-remove"))).clicked();
                },
                |ui| {
                    if ui.add(components::button(t!("app-cancel"))).clicked() {
                        chosen = Some(false);
                    }
                    if ui.add(components::primary(t!("catalog-form-save"))).clicked() {
                        chosen = Some(true);
                    }
                },
            );
            if remove {
                chosen = None;
                result =
                    GroupCredentialResult::Save { credential: None, ssh_password: None, vnc_password: None };
            }
            let forwards = match chosen {
                Some(true) => parse_forwards(&self.forwards),
                _ => Ok(Vec::new()),
            };
            self.bad_forward = forwards.as_ref().err().copied();
            if self.bad_forward.is_some() {
                chosen = None;
            }
            match chosen {
                Some(true) => {
                    let credential = GroupCredential {
                        id: String::new(),
                        user: self.user.trim().to_string(),
                        auth: match self.auth {
                            Auth::Password => CredentialAuth::Password,
                            Auth::Key => CredentialAuth::Key,
                            Auth::Agent => CredentialAuth::Agent,
                        },
                        key_file: (self.auth == Auth::Key && !self.key_file.trim().is_empty())
                            .then(|| PathBuf::from(self.key_file.trim())),
                        jump: self.jump.clone(),
                        forwards: forwards.unwrap_or_default(),
                        host_keys: self.host_keys,
                    };
                    let ssh_password = (self.auth == Auth::Password && !self.password.is_empty())
                        .then(|| self.password.clone());
                    let vnc_password = (!self.vnc_password.is_empty()).then(|| self.vnc_password.clone());
                    result = GroupCredentialResult::Save {
                        credential: Some(credential),
                        ssh_password,
                        vnc_password,
                    };
                }
                Some(false) => result = GroupCredentialResult::Cancel,
                None => {}
            }
        });
        if response.should_close() && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            result = GroupCredentialResult::Cancel;
        }
        result
    }
}

/// One forward per line, as `ports::forward_text` writes it, the arrow
/// optional: `-L 15432 → 127.0.0.1:5432`. A forward of a group starts on
/// connect. `Err` gives the first line that does not read, from 1.
fn parse_forwards(text: &str) -> Result<Vec<Forward>, usize> {
    let mut forwards = Vec::new();
    for (index, line) in text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty()) {
        let words: Vec<&str> = line.split_whitespace().filter(|word| *word != "→").collect();
        let forward = match words[..] {
            [kind @ ("-L" | "-R"), listen, target] => target.rsplit_once(':').and_then(|(host, port)| {
                Some(Forward {
                    remote: kind == "-R",
                    listen: parse_port(listen)?,
                    host: Some(host.trim_matches(['[', ']'])).filter(|host| !host.is_empty())?.to_string(),
                    port: parse_port(port)?,
                    auto: true,
                    note: String::new(),
                })
            }),
            _ => None,
        };
        forwards.push(forward.ok_or(index + 1)?);
    }
    Ok(forwards)
}

fn parse_port(text: &str) -> Option<u16> {
    text.trim().parse().ok().filter(|port| *port > 0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Service {
    Ssh,
    Vnc,
    /// VNC through the SSH tunnel: the port is only reachable from the
    /// server, so the probe does not try it directly.
    VncTunnel,
}

#[derive(Debug, Clone, PartialEq)]
enum ProbeState {
    Testing,
    Answered(String),
    /// Only reachable from the server: it is tried when the session opens.
    Untested(String),
    Failed(String),
}

#[derive(Debug, Clone)]
struct Probe {
    service: &'static str,
    port: String,
    state: ProbeState,
}

/// Probes run in threads of their own; the editor reads the shared list
/// each frame.
struct ConnectionTest {
    probes: Arc<Mutex<Vec<Probe>>>,
}

impl ConnectionTest {
    fn start(host: &str, targets: Vec<(Service, Option<u16>)>) -> Self {
        let probes: Vec<Probe> = targets
            .iter()
            .map(|(service, port)| Probe {
                service: if *service == Service::Ssh { "SSH" } else { "VNC" },
                port: port.map(|port| port.to_string()).unwrap_or_else(|| "?".into()),
                state: match (service, port) {
                    (_, None) => ProbeState::Failed(t!("editor-invalid-port")),
                    (Service::VncTunnel, _) => ProbeState::Untested(t!("editor-test-tunnel")),
                    _ => ProbeState::Testing,
                },
            })
            .collect();
        let shared = Arc::new(Mutex::new(probes));
        for (index, (service, port)) in targets.into_iter().enumerate() {
            let (Some(port), true) = (port, service != Service::VncTunnel) else { continue };
            let shared = Arc::clone(&shared);
            let host = host.to_string();
            std::thread::spawn(move || {
                let state = match probe(&host, port, PROBE_TIMEOUT) {
                    Ok((mut stream, banner)) => match describe_banner(service, &banner) {
                        ProbeState::Answered(_) if service == Service::Vnc => {
                            vnc_security(&mut stream, &banner)
                        }
                        state => state,
                    },
                    Err(error) => ProbeState::Failed(error),
                };
                if let Ok(mut probes) = shared.lock() {
                    probes[index].state = state;
                }
            });
        }
        Self { probes: shared }
    }

    fn probes(&self) -> Vec<Probe> {
        self.probes.lock().map(|probes| probes.clone()).unwrap_or_default()
    }
}

/// Connects and reads the first line the server sends: SSH and VNC both
/// greet first. The stream stays open for the VNC security step.
fn probe(host: &str, port: u16, timeout: Duration) -> Result<(TcpStream, String), String> {
    let address = (host, port)
        .to_socket_addrs()
        .map_err(|_| t!("editor-test-no-host"))?
        .next()
        .ok_or_else(|| t!("editor-test-no-host"))?;
    let mut stream = TcpStream::connect_timeout(&address, timeout).map_err(|error| match error.kind() {
        std::io::ErrorKind::TimedOut => t!("editor-test-timeout", seconds = timeout.as_secs()),
        _ => t!("editor-test-closed"),
    })?;
    stream.set_read_timeout(Some(timeout)).map_err(|error| error.to_string())?;
    stream.set_write_timeout(Some(timeout)).map_err(|error| error.to_string())?;
    let mut buffer = [0u8; 256];
    let read = stream.read(&mut buffer).map_err(|_| t!("editor-test-silent"))?;
    let text = String::from_utf8_lossy(&buffer[..read]);
    let banner = text.lines().next().unwrap_or_default().trim().to_string();
    Ok((stream, banner))
}

/// "RFB 004.001" as "RFB 4.1" and the 3.x minor the client answers with,
/// by the same rule as the connection.
fn rfb_version(banner: &str) -> Option<(String, u8)> {
    let minor = trinect_rfb::accepted_minor(format!("{banner}\n").as_bytes())?;
    let (major, server_minor) = banner.strip_prefix("RFB ")?.split_once('.')?;
    let shown = format!("RFB {}.{}", major.parse::<u32>().ok()?, server_minor.parse::<u32>().ok()?);
    Some((shown, minor))
}

/// Goes one step past the greeting: answers the version and reads the
/// security types, then hangs up before authenticating. A server whose
/// only types are RealVNC's own greets like any other but never opens.
fn vnc_security<S: Read + Write>(stream: &mut S, banner: &str) -> ProbeState {
    let Some((server, minor)) = rfb_version(banner) else {
        return ProbeState::Failed(t!("editor-test-not-service", service = "VNC"));
    };
    let server = server.as_str();
    let offered = match read_security_types(stream, minor) {
        Ok(Ok(offered)) => offered,
        Ok(Err(reason)) => {
            return ProbeState::Failed(t!("editor-test-refused", server = server, reason = reason));
        }
        Err(_) => return ProbeState::Failed(t!("editor-test-cut", server = server)),
    };
    if offered.iter().any(|&kind| trinect_rfb::is_supported_security(kind)) {
        ProbeState::Answered(t!("editor-test-answered", server = server))
    } else if !offered.is_empty() && offered.iter().all(|&kind| trinect_rfb::is_proprietary_security(kind)) {
        ProbeState::Failed(crate::failure::proprietary_security(&offered))
    } else {
        let types = offered.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
        ProbeState::Failed(t!("editor-test-no-security", server = server, types = types))
    }
}

/// The security types of RFB 3.7 and 3.8, or the one 3.3 picks; the inner
/// `Err` is the server's reason for refusing the connection.
fn read_security_types<S: Read + Write>(
    stream: &mut S,
    minor: u8,
) -> std::io::Result<Result<Vec<u32>, String>> {
    stream.write_all(format!("RFB 003.00{minor}\n").as_bytes())?;
    stream.flush()?;
    let offered = if minor == 3 {
        let mut chosen = [0u8; 4];
        stream.read_exact(&mut chosen)?;
        match u32::from_be_bytes(chosen) {
            0 => Vec::new(),
            chosen => vec![chosen],
        }
    } else {
        let mut count = [0u8; 1];
        stream.read_exact(&mut count)?;
        let mut offered = vec![0u8; usize::from(count[0])];
        stream.read_exact(&mut offered)?;
        offered.into_iter().map(u32::from).collect()
    };
    if !offered.is_empty() {
        return Ok(Ok(offered));
    }
    let mut length = [0u8; 4];
    stream.read_exact(&mut length)?;
    let mut reason = vec![0u8; u32::from_be_bytes(length).min(1024) as usize];
    stream.read_exact(&mut reason)?;
    Ok(Err(String::from_utf8_lossy(&reason).into_owned()))
}

/// "SSH-2.0-OpenSSH_9.2p1 Debian" answers as "OpenSSH_9.2p1", "RFB
/// 003.008" as "RFB 3.8"; anything else, an RFB version the client would
/// not answer included, is the wrong service on the port.
fn describe_banner(service: Service, banner: &str) -> ProbeState {
    match service {
        Service::Ssh => match banner.strip_prefix("SSH-2.0-").or_else(|| banner.strip_prefix("SSH-1.99-")) {
            Some(software) => ProbeState::Answered(t!(
                "editor-test-answered",
                server = software.split_whitespace().next().unwrap_or(software)
            )),
            None => ProbeState::Failed(t!("editor-test-not-service", service = "SSH")),
        },
        Service::Vnc | Service::VncTunnel => match rfb_version(banner) {
            Some((version, _)) => ProbeState::Answered(t!("editor-test-answered", server = version.as_str())),
            None => ProbeState::Failed(t!("editor-test-not-service", service = "VNC")),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::TcpListener;

    use super::*;

    fn ssh_form() -> ConnectionForm {
        let mut connection = Connection::new();
        connection.name = "Estação 301".into();
        connection.host = "192.0.2.10".into();
        connection.services = Services { sftp: false, vnc: false, ssh: true };
        connection.ssh.user = "root".into();
        ConnectionForm::new(connection, false, &[])
    }

    #[test]
    fn group_forwards_read_back_what_the_dialog_writes() {
        let forwards = parse_forwards("-L 15432 → 127.0.0.1:5432\n\n  -R 9000 [::1]:22  ").unwrap();
        assert_eq!(forwards.len(), 2);
        assert_eq!((forwards[0].remote, forwards[0].listen, forwards[0].port), (false, 15432, 5432));
        assert_eq!((forwards[1].remote, forwards[1].host.as_str(), forwards[1].port), (true, "::1", 22));
        assert!(forwards.iter().all(|forward| forward.auto));
        let text = forwards.iter().map(crate::ports::forward_text).collect::<Vec<_>>().join("\n");
        assert_eq!(parse_forwards(&text).unwrap(), forwards);
        assert_eq!(parse_forwards("-L 8080 host:80\n-L 8080 host"), Err(2));
        assert_eq!(parse_forwards("8080 host:80"), Err(1));
        assert_eq!(parse_forwards("-L 0 host:80"), Err(1));
    }

    #[test]
    fn finish_cleans_fields_and_reports_secret_changes() {
        let mut form = ssh_form();
        form.draft.connection.name = " Estação 301 ".into();
        form.draft.connection.folder = "Filial 117/".into();
        form.draft.tags = "ops, desktop".into();
        form.draft.auth = Auth::Key;
        form.draft.key_file = "id_ed25519".into();
        form.secrets[0].typed = "vnc".into();
        let FormResult::Save { connection, changes, connect } = form.save(true) else { panic!() };
        assert!(connect);
        assert_eq!((connection.name.as_str(), connection.folder.as_str()), ("Estação 301", "Filial 117"));
        assert_eq!(connection.tags, ["ops", "desktop"]);
        assert_eq!(connection.ssh.key_file, Some(PathBuf::from("id_ed25519")));
        assert_eq!(
            changes,
            [
                (Secret::VncPassword, Change::Set("vnc".into())),
                (Secret::SshPassword, Change::Keep),
                (Secret::SshKeyPassphrase, Change::Keep)
            ]
        );
    }

    #[test]
    fn empty_name_takes_the_host_and_password_mode_drops_the_key() {
        let mut form = ssh_form();
        form.draft.connection.name = "  ".into();
        form.draft.key_file = "id_ed25519".into();
        form.draft.auth = Auth::Password;
        let connection = form.draft.finish(&BTreeMap::new()).unwrap();
        assert_eq!(connection.name, "192.0.2.10");
        assert_eq!(connection.ssh.key_file, None);
    }

    #[test]
    fn jump_and_forwards_round_trip_and_bad_ones_open_their_pane() {
        let mut via = Connection::new();
        via.name = "Salto".into();
        via.host = "198.51.100.1".into();
        via.services.ssh = true;
        via.ssh.user = "ops".into();
        let mut connection = ssh_form().draft.connection;
        connection.ssh.jump = via.id.clone();
        connection.ssh.forwards = vec![Forward {
            remote: true,
            listen: 15432,
            host: "127.0.0.1".into(),
            port: 5432,
            auto: true,
            note: String::new(),
        }];
        let mut form = ConnectionForm::new(connection.clone(), false, std::slice::from_ref(&via));
        assert_eq!(form.draft.jump, JumpPick::Catalog(via.id.clone()));
        assert_eq!(form.draft.finish(&BTreeMap::new()).unwrap().ssh, connection.ssh);

        form.draft.jump = JumpPick::Other;
        form.draft.jump_other = " root@salto.lan:2222 ".into();
        assert_eq!(form.draft.finish(&BTreeMap::new()).unwrap().ssh.jump, "root@salto.lan:2222");
        form.draft.jump_other = "x:porta".into();
        form.draft.forwards.push(ForwardRow::new());
        assert!(matches!(form.save(false), FormResult::Open));
        let fields: Vec<Field> = form.errors.iter().map(|(field, _)| *field).collect();
        assert_eq!(fields, [Field::Jump, Field::Forwards]);
        assert_eq!(form.pane, Pane::Ssh);
        assert!(Hop::list(std::slice::from_ref(&via), &via.id).is_empty());
    }

    #[test]
    fn errors_name_each_field_and_open_its_pane() {
        let mut form = ssh_form();
        form.draft.connection.host = " ".into();
        form.draft.connection.services.vnc = true;
        form.draft.connection.ssh.user.clear();
        form.draft.vnc_port = "0".into();
        form.draft.auth = Auth::Key;
        assert!(matches!(form.save(false), FormResult::Open));
        let fields: Vec<Field> = form.errors.iter().map(|(field, _)| *field).collect();
        assert_eq!(fields, [Field::Host, Field::User, Field::KeyFile, Field::VncPort]);
        assert_eq!(form.pane, Pane::General);

        let mut form = ssh_form();
        form.draft.ssh_port = "70000".into();
        assert!(matches!(form.save(false), FormResult::Open));
        assert_eq!(form.pane, Pane::Ssh);
    }

    #[test]
    fn ports_of_unchecked_services_are_not_checked() {
        let mut form = ssh_form();
        form.draft.vnc_port = "x".into();
        assert!(form.draft.finish(&BTreeMap::new()).is_ok());
        form.draft.connection.services.vnc = true;
        assert!(form.draft.finish(&BTreeMap::new()).is_err());
    }

    #[test]
    fn a_host_with_vnc_and_no_ssh_keeps_the_screen_alone() {
        let new = |services| ConnectionForm::new(Connection { services, ..Connection::new() }, true, &[]);
        let mut windows = new(Services::ALL);
        windows.suggest_services(Found { ssh: false, vnc: true });
        assert_eq!(windows.draft.connection.services, Services { sftp: false, vnc: true, ssh: false });
        assert!(!windows.is_dirty(), "a suggestion is not a change of the user");

        // VNC that does not answer may listen only to the SSH tunnel.
        let mut linux = new(Services::ALL);
        linux.suggest_services(Found { ssh: true, vnc: false });
        assert_eq!(linux.draft.connection.services, Services::ALL);

        // What the user picked stays, and so does a saved connection.
        let picked = Services { sftp: true, vnc: true, ssh: false };
        let mut form = new(picked);
        form.suggest_services(Found { ssh: false, vnc: true });
        assert_eq!(form.draft.connection.services, picked);
        let mut saved =
            ConnectionForm::new(Connection { services: Services::ALL, ..Connection::new() }, false, &[]);
        saved.suggest_services(Found { ssh: false, vnc: true });
        assert_eq!(saved.draft.connection.services, Services::ALL);
    }

    #[test]
    fn the_tunnel_reads_off_without_ssh_and_comes_back_with_it() {
        let mut form = ssh_form();
        form.draft.connection.services = Services { sftp: false, vnc: true, ssh: true };
        form.draft.connection.vnc.tunnel = true;
        assert!(form.shows_tunnel());
        form.draft.connection.services.ssh = false;
        assert!(!form.shows_tunnel(), "a VNC-only connection has no tunnel");
        form.draft.connection.services.ssh = true;
        assert!(form.shows_tunnel(), "the choice survives unchecking SSH");
    }

    #[test]
    fn adding_a_service_checks_it_and_opens_its_pane() {
        let screen = Connection { services: Services::default(), ..Connection::new() };
        let form = ConnectionForm::new(screen.clone(), false, &[]).adding_service(0);
        assert_eq!(form.draft.connection.services, Services::ALL);
        assert_eq!(form.pane, Pane::Ssh);
        assert!(form.is_dirty());
        let terminal = Services { sftp: false, vnc: false, ssh: true };
        let form = ConnectionForm::new(Connection { services: terminal, ..screen }, false, &[]);
        let form = form.adding_service(1);
        assert_eq!(form.draft.connection.services, Services { sftp: false, vnc: true, ssh: true });
        assert_eq!(form.pane, Pane::Vnc);
    }

    #[test]
    fn no_service_is_an_error() {
        let mut form = ssh_form();
        form.draft.connection.services.ssh = false;
        assert!(matches!(form.draft.finish(&BTreeMap::new()), Err(errors) if errors[0].0 == Field::Services));
    }

    #[test]
    fn closing_with_changes_asks_first() {
        let mut form = ssh_form();
        assert!(!form.is_dirty());
        assert!(form.request_close());

        form.draft.connection.name.push('x');
        assert!(form.is_dirty());
        assert!(!form.request_close());
        assert!(form.unsaved);
        form.draft.connection.name.pop();
        assert!(form.request_close(), "typing back the old value leaves nothing to lose");

        form.secrets[1].typed = "s".into();
        assert!(!form.request_close(), "a typed password counts");
        form.secrets[1].typed.clear();
        assert!(form.request_close(), "an emptied password field keeps the saved one");
    }

    #[test]
    fn an_inheriting_connection_saves_the_group_login() {
        let mut connection = ssh_form().draft.connection;
        connection.folder = "Filiais/Filial 117".into();
        connection.ssh.user.clear();
        let credentials = BTreeMap::from([(
            "Filiais".to_string(),
            GroupCredential {
                id: "g1".into(),
                user: "ops".into(),
                auth: CredentialAuth::Key,
                key_file: Some("~/.ssh/filial117".into()),
                jump: String::new(),
                forwards: Vec::new(),
                host_keys: None,
            },
        )]);
        let mut form = ConnectionForm::new(connection, true, &[]);
        form.set_credentials(&credentials);
        assert!(form.inheriting());
        assert_eq!((form.draft.auth, form.draft.key_file.as_str()), (Auth::Key, "~/.ssh/filial117"));
        assert!(!form.is_dirty(), "the inherited login is not a change");
        let FormResult::Save { connection, .. } = form.save(false) else { panic!("{:?}", form.errors) };
        assert!(connection.inherit);
        assert_eq!(connection.ssh.user, "ops");

        form.draft.connection.inherit = false;
        form.draft.connection.ssh.user.clear();
        assert!(matches!(form.save(false), FormResult::Open), "an own login needs its user");
        form.draft.connection.ssh.user = "own".into();
        form.draft.auth = Auth::Password;
        let FormResult::Save { connection, .. } = form.save(false) else { panic!() };
        assert!(!connection.inherit);
        assert_eq!((connection.ssh.user.as_str(), connection.ssh.key_file.as_ref()), ("own", None));

        form.draft.connection.inherit = true;
        form.draft.connection.folder = "Servidores".into();
        let FormResult::Save { connection, .. } = form.save(false) else { panic!() };
        assert!(!connection.inherit, "a group without credential leaves the own login");

        // A screen only connection has no login of its own: it keeps
        // following the group, for the VNC password it may give later.
        form.draft.connection.services = Services::default();
        form.draft.connection.ssh.user.clear();
        let FormResult::Save { connection, .. } = form.save(false) else { panic!("{:?}", form.errors) };
        assert!(connection.inherit);
    }

    #[test]
    fn banners_name_the_server() {
        assert_eq!(
            describe_banner(Service::Ssh, "SSH-2.0-OpenSSH_9.2p1 Debian-2"),
            ProbeState::Answered(t!("editor-test-answered", server = "OpenSSH_9.2p1"))
        );
        assert_eq!(
            describe_banner(Service::Vnc, "RFB 003.008"),
            ProbeState::Answered(t!("editor-test-answered", server = "RFB 3.8"))
        );
        assert!(matches!(describe_banner(Service::Vnc, "SSH-2.0-x"), ProbeState::Failed(_)));
        assert!(matches!(describe_banner(Service::Ssh, "RFB 003.008"), ProbeState::Failed(_)));
    }

    #[test]
    fn probe_reads_the_greeting_and_reports_a_closed_port() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.write_all(b"SSH-2.0-OpenSSH_9.6\r\n").unwrap();
        });
        assert_eq!(probe("127.0.0.1", port, Duration::from_secs(2)).unwrap().1, "SSH-2.0-OpenSSH_9.6");
        server.join().unwrap();
        // Windows retries the connection after a refusal and answers only
        // after about 2 s, so this takes the editor's own timeout.
        assert_eq!(probe("127.0.0.1", port, PROBE_TIMEOUT).err(), Some(t!("editor-test-closed")));
    }

    /// A scripted server: what it sends, then what the client wrote to it.
    struct Script {
        incoming: std::io::Cursor<Vec<u8>>,
        written: Vec<u8>,
    }

    impl Read for Script {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.incoming.read(buffer)
        }
    }

    impl Write for Script {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.written.write(bytes)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn vnc_test(banner: &str, sends: &[u8]) -> (ProbeState, Vec<u8>) {
        let mut script = Script { incoming: std::io::Cursor::new(sends.to_vec()), written: Vec::new() };
        let state = vnc_security(&mut script, banner);
        (state, script.written)
    }

    #[test]
    fn vnc_test_follows_the_connection_rules() {
        assert_eq!(
            describe_banner(Service::Vnc, "RFB 004.001"),
            ProbeState::Answered(t!("editor-test-answered", server = "RFB 4.1"))
        );
        assert!(matches!(describe_banner(Service::Vnc, "RFB 002.000"), ProbeState::Failed(_)));

        let (state, written) = vnc_test("RFB 004.001", &[2, 2, 16]);
        assert_eq!(state, ProbeState::Answered(t!("editor-test-answered", server = "RFB 4.1")));
        assert_eq!(written, b"RFB 003.008\n");

        let (state, _) = vnc_test("RFB 004.001", &[2, 5, 129]);
        assert_eq!(state, ProbeState::Answered(t!("editor-test-answered", server = "RFB 4.1")));
        let (state, _) = vnc_test("RFB 004.001", &[2, 13, 128]);
        assert_eq!(state, ProbeState::Failed(crate::failure::proprietary_security(&[13, 128])));

        // TightVNC 1.3 offers its own type alone.
        let (state, _) = vnc_test("RFB 003.008", &[1, 16]);
        assert_eq!(state, ProbeState::Answered(t!("editor-test-answered", server = "RFB 3.8")));
        let (state, _) = vnc_test("RFB 003.008", &[1, 17]);
        assert_eq!(
            state,
            ProbeState::Failed(t!("editor-test-no-security", server = "RFB 3.8", types = "17"))
        );

        let (state, written) = vnc_test("RFB 003.003", &[0, 0, 0, 0, 0, 0, 0, 4, b'b', b'u', b's', b'y']);
        assert_eq!(state, ProbeState::Failed(t!("editor-test-refused", server = "RFB 3.3", reason = "busy")));
        assert_eq!(written, b"RFB 003.003\n");

        let (state, _) = vnc_test("RFB 003.008", &[]);
        assert_eq!(state, ProbeState::Failed(t!("editor-test-cut", server = "RFB 3.8")));
    }

    #[test]
    fn a_new_connection_takes_its_login_from_the_address() {
        let mut connection = Connection::new();
        connection.services = Services::ALL;
        let mut form = ConnectionForm::new(connection, true, &[]);
        form.draft.connection.host = "suporte@192.0.2.30:2222".into();
        let FormResult::Save { connection, connect, .. } = form.save(true) else { panic!("saved") };
        assert_eq!((connection.host.as_str(), connection.ssh.user.as_str()), ("192.0.2.30", "suporte"));
        assert_eq!(connection.ssh.port, 2222);
        assert!(connect && !connection.inherit, "a typed user is the connection's own");
        assert_eq!(connection.name, "192.0.2.30");
        let mut screen =
            ConnectionForm::new(Connection { services: Services::ALL, ..Connection::new() }, true, &[]);
        screen.draft.connection.host = "suporte@192.0.2.31:5901".into();
        let FormResult::Save { connection, .. } = screen.save(true) else { panic!("saved") };
        assert_eq!((connection.host.as_str(), connection.vnc.port), ("192.0.2.31", 5901));
    }

    #[test]
    fn a_new_connection_in_a_group_with_a_credential_needs_only_the_address() {
        let credential = GroupCredential { user: "pdv".into(), ..GroupCredential::default() };
        let credentials = BTreeMap::from([("Loja 207".to_string(), credential)]);
        let connection =
            Connection { folder: "Loja 207".into(), services: Services::ALL, ..Connection::new() };
        let mut form = ConnectionForm::new(connection, true, &[]);
        form.credentials = Some(credentials.clone());
        form.draft.connection.host = "10.29.3.200".into();
        form.draft.fill_inherited(&credentials, &form.hops);
        let FormResult::Save { connection, connect, .. } = form.save(true) else { panic!("saved") };
        assert!(connect && connection.inherit);
        assert_eq!((connection.host.as_str(), connection.ssh.user.as_str()), ("10.29.3.200", "pdv"));
    }
}
