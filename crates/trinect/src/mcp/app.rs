//! The window's side of MCP: the channel opened and closed with the
//! preference, the calls run on the open tabs, and the notice that an AI
//! client is connected.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use eframe::egui;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::{channel, tools};
use crate::catalog::Services;
use crate::catalog_list::QuickTarget;
use crate::form::{ConnectForm, Kind};
use crate::i18n::t;
use crate::icons::{self, Icon};
use crate::machine_summary::{self, MachineSummary};
use crate::tabs::TabId;
use crate::{Tab, TabState, Trinect, credentials, style, tab_state, theme};

/// How long `abrir_conexao` waits for the tab: long enough for the user to
/// type a password or accept a host key in the window.
const OPEN_WAIT: Duration = Duration::from_secs(120);

/// A tab `abrir_conexao` opened, answered once it connects or fails.
pub(crate) struct OpenWait {
    tab: TabId,
    reply: oneshot::Sender<Value>,
    until: Instant,
}

impl Trinect {
    /// Opens or closes the channel of `trinect mcp` as the preference says
    /// and answers the calls that came.
    pub(crate) fn mcp_tick(&mut self, ctx: &egui::Context) {
        if !self.prefs.mcp.enabled {
            self.mcp = None;
            self.mcp_failed = false;
            self.mcp_clients.clear();
            return;
        }
        if self.mcp.is_none() && !self.mcp_failed {
            let wake = ctx.clone();
            match channel::listen(self.runtime.handle(), move || wake.request_repaint()) {
                Ok(listener) => self.mcp = Some(listener),
                Err(error) => {
                    log::warn!("mcp.listen: {error}");
                    self.mcp_failed = true;
                    let text = t!("mcp-settings-failed", error = error.to_string());
                    self.notices.error(text, Instant::now());
                }
            }
        }
        let Some(listener) = &self.mcp else { return };
        let events: Vec<_> = std::iter::from_fn(|| listener.try_recv()).collect();
        for event in events {
            match event {
                channel::Event::Hello(client, name) => {
                    log::info!("mcp.client {client}: {name}");
                    self.mcp_clients.insert(client, name);
                }
                channel::Event::Gone(client) => {
                    log::info!("mcp.gone {client}");
                    self.mcp_clients.remove(&client);
                }
                channel::Event::Call(client, call) => self.mcp_call(ctx, client, call),
            }
        }
        self.mcp_answer_opened(ctx);
    }

    /// Runs a tool for an AI client; the call is answered here or by what
    /// it waits on. The log gets the tool, never its output.
    fn mcp_call(&mut self, ctx: &egui::Context, client: channel::ClientId, call: channel::Call) {
        log::info!("mcp.call {client}: {}", call.tool);
        let channel::Call { tool, arguments, reply } = call;
        let result = match tool.as_str() {
            tools::LIST_CONNECTIONS => {
                let open: HashMap<&str, &'static str> = self
                    .sessions
                    .iter()
                    .filter_map(|(_, tab)| Some((tab.connection.as_deref()?, tab_state(tab))))
                    .collect();
                tools::list_connections(&self.catalog, &self.prefs.mcp, &arguments, |id| {
                    open.get(id).copied()
                })
            }
            tools::OPEN_CONNECTION => match self.mcp_open(ctx, &arguments) {
                Ok(tab) => {
                    let until = Instant::now() + OPEN_WAIT;
                    return self.mcp_waits.push(OpenWait { tab, reply, until });
                }
                Err(text) => tools::error(text),
            },
            tools::LIST_SESSIONS => {
                let tabs: Vec<TabId> =
                    self.sessions.iter().map(|(tab, _)| tab).filter(|&tab| self.mcp_reaches(tab)).collect();
                let sessions: Vec<Value> = tabs.into_iter().map(|tab| self.mcp_session_entry(tab)).collect();
                tools::data(&json!({ "sessoes": sessions }))
            }
            // The tab in front is the user's: closing takes a number.
            tools::CLOSE_SESSION if tools::session_arg(&arguments).is_none() => {
                tools::error(t!("mcp-close-which"))
            }
            tools::CLOSE_SESSION | tools::MACHINE_SUMMARY | tools::CURRENT_SESSION => {
                match self.mcp_tab(&arguments) {
                    Err(text) => tools::error(text),
                    Ok(tab) if tool == tools::MACHINE_SUMMARY => return self.mcp_summary(tab, reply),
                    Ok(tab) if tool == tools::CURRENT_SESSION => self.mcp_session(tab),
                    Ok(tab) => {
                        let name = self.sessions.get(tab).map(|open| open.name.clone()).unwrap_or_default();
                        self.close_tab(tab);
                        tools::text(t!("mcp-session-closed", name = name))
                    }
                }
            }
            tool => tools::error(t!("mcp-error-tool", tool = tool)),
        };
        let _ = reply.send(result);
    }

    /// Opens, or brings forward, the tab of `conexao` or `endereco`, with
    /// SSH and SFTP only: the screen waits for the user to let it in.
    fn mcp_open(&mut self, ctx: &egui::Context, arguments: &Value) -> Result<TabId, String> {
        let address = tools::string_arg(arguments, "endereco");
        let quick =
            address.map(|address| QuickTarget::parse(address).ok_or_else(|| t!("mcp-address-invalid")));
        let quick = quick.transpose()?;
        let connection = match (tools::string_arg(arguments, "conexao"), &quick) {
            (Some(wanted), _) => {
                Some(tools::find_connection(&self.catalog, &self.prefs.mcp, wanted)?.clone())
            }
            // An address the catalog has opens with its credentials.
            (None, Some(target)) => {
                tools::connection_at(&self.catalog, &self.prefs.mcp, &target.host, &target.user).cloned()
            }
            (None, None) => return Err(t!("mcp-open-what")),
        };
        if let Some(connection) = connection {
            let open = self.sessions.iter().find(|(_, tab)| {
                tab.connection.as_deref() == Some(connection.id.as_str())
                    && !matches!(tab.state, TabState::Failed(_))
            });
            if let Some((tab, _)) = open {
                self.sessions.activate(tab);
                return Ok(tab);
            }
            let only = Services { ssh: connection.services.ssh, sftp: connection.services.sftp, vnc: false };
            if !only.ssh && !only.sftp {
                return Err(t!("mcp-open-screen-only", name = connection.name.as_str()));
            }
            if credentials::missing_user(&connection) {
                return Err(t!("mcp-open-no-user", name = connection.name.as_str()));
            }
            self.open_connection_only(ctx, &connection.id, Some(only));
            return self.sessions.active().ok_or_else(|| t!("mcp-open-what"));
        }
        let target = quick.ok_or_else(|| t!("mcp-open-what"))?;
        if target.is_vnc_port() {
            return Err(t!("mcp-open-screen-only", name = target.host.as_str()));
        }
        // The quick connection dialog stays up while it connects: a
        // password the login needs is typed there, by the user.
        self.quick_tab = None;
        self.quick = Some(ConnectForm::quick(&target).adding(Kind::Shell));
        self.start_quick_connect(ctx);
        self.quick_tab.ok_or_else(|| t!("mcp-open-what"))
    }

    /// Answers the `abrir_conexao` calls whose tab connected, failed for
    /// good or took too long.
    fn mcp_answer_opened(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        for wait in std::mem::take(&mut self.mcp_waits) {
            if wait.reply.is_closed() {
                continue;
            }
            let answer = match self.sessions.get(wait.tab).map(|tab| &tab.state) {
                None => Some(tools::error(t!("mcp-session-gone"))),
                Some(TabState::Open(_)) => Some(self.mcp_session(wait.tab)),
                Some(TabState::Failed(failure)) if !self.user_retrying(wait.tab) => {
                    Some(tools::error(t!("mcp-open-failed", reason = failure.reason.as_str())))
                }
                _ if now >= wait.until => {
                    Some(tools::text(t!("mcp-open-still", session = wait.tab.number())))
                }
                _ => None,
            };
            match answer {
                Some(answer) => {
                    let _ = wait.reply.send(answer);
                }
                None => self.mcp_waits.push(wait),
            }
        }
        if !self.mcp_waits.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// The login of the tab is being asked of the user, who may still get
    /// it through.
    fn user_retrying(&self, tab: TabId) -> bool {
        self.login_prompt.as_ref().is_some_and(|prompt| prompt.tab == Some(tab))
            || (self.quick.is_some() && self.quick_tab == Some(tab))
    }

    /// The tab of `sessao`, or the one in front without it.
    fn mcp_tab(&self, arguments: &Value) -> Result<TabId, String> {
        let given = tools::session_arg(arguments);
        let tab = match given {
            Some(number) => self.sessions.iter().map(|(tab, _)| tab).find(|tab| tab.number() == number),
            None => self.sessions.active(),
        };
        match (tab, given) {
            (Some(tab), _) if self.mcp_reaches(tab) => Ok(tab),
            (_, Some(_)) => Err(t!("mcp-session-gone")),
            (_, None) => Err(t!("mcp-no-current-session")),
        }
    }

    /// A tab of a team connection the user has not let in stays out of
    /// sight, as the connection does.
    fn mcp_reaches(&self, tab: TabId) -> bool {
        let Some(tab) = self.sessions.get(tab) else { return false };
        match tab.connection.as_deref().and_then(|id| self.catalog.get(id)) {
            Some(connection) => tools::in_scope(&self.catalog, connection, &self.prefs.mcp),
            None => true,
        }
    }

    fn mcp_session(&self, tab: TabId) -> Value {
        tools::data(&self.mcp_session_entry(tab))
    }

    /// What the AI learns of a tab: the connection's notes, tags and group,
    /// the state of each service and the machine summary when read.
    fn mcp_session_entry(&self, id: TabId) -> Value {
        let Some(tab) = self.sessions.get(id) else { return Value::Null };
        let connection = tab.connection.as_deref().and_then(|id| self.catalog.get(id));
        let mut entry = json!({
            "sessao": id.number(),
            "nome": tab.name,
            "endereco": tab.host,
            "estado": tab_state(tab),
            "em_foco": self.sessions.active() == Some(id),
            "conexao": connection.map(|connection| connection.id.as_str()),
        });
        if let Some(connection) = connection {
            entry["grupo"] = json!(self.catalog.folder_label(&connection.folder));
            entry["tags"] = json!(connection.tags);
            entry["observacoes"] = json!(connection.notes);
        }
        match &tab.state {
            TabState::Open(session) => {
                let ssh = match (&session.ssh, &session.ssh_failed) {
                    (Some(ssh), _) if ssh.link.is_closed() => Some("lost"),
                    (Some(_), _) => Some("open"),
                    (None, Some(_)) => Some("failed"),
                    (None, None) => None,
                };
                let vnc = match (&session.vnc, &session.vnc_failed) {
                    (Some((_, view)), _) if view.status.is_some() => Some("reconnecting"),
                    (Some(_), _) => Some("open"),
                    (None, Some(_)) => Some("failed"),
                    (None, None) => None,
                };
                let sftp = session.sftp.as_ref().map(|_| "open");
                entry["servicos"] = json!({ "ssh": ssh, "sftp": sftp, "vnc": vnc });
                if let Some(summary) = &session.summary {
                    entry["resumo"] = summary_entry(summary);
                }
            }
            TabState::Failed(failure) => entry["falha"] = json!(failure.reason),
            TabState::Connecting(_) => {}
        }
        entry
    }

    /// `resumo_maquina`: the summary the header shows, or read now on a
    /// channel of its own when the preferences skip it.
    fn mcp_summary(&self, tab: TabId, reply: oneshot::Sender<Value>) {
        let Some(Tab { state: TabState::Open(session), .. }) = self.sessions.get(tab) else {
            let _ = reply.send(tools::error(t!("mcp-session-not-open")));
            return;
        };
        if let Some(summary) = &session.summary {
            let _ = reply.send(tools::data(&summary_entry(summary)));
            return;
        }
        let Some(link) = session.ssh.as_ref().map(|ssh| std::sync::Arc::clone(&ssh.link)) else {
            let _ = reply.send(tools::error(t!("mcp-session-no-ssh")));
            return;
        };
        self.runtime.spawn(async move {
            let ran = async { link.connection().await?.exec(machine_summary::COMMAND, None).await }.await;
            let answer = match ran {
                Ok(ran) => match MachineSummary::parse(&String::from_utf8_lossy(&ran.output)) {
                    Some(summary) => tools::data(&summary_entry(&summary)),
                    None => tools::error(t!("mcp-summary-unreadable")),
                },
                Err(error) => tools::error(error.to_string()),
            };
            let _ = reply.send(answer);
        });
    }

    /// "Claude está usando o Trinect" over everything while an AI client is
    /// connected.
    pub(crate) fn mcp_banner(&self, ui: &mut egui::Ui) {
        if self.mcp_clients.is_empty() {
            return;
        }
        let mut names: Vec<&str> =
            self.mcp_clients.values().map(String::as_str).filter(|name| !name.is_empty()).collect();
        names.sort_unstable();
        names.dedup();
        let text = if names.is_empty() {
            t!("mcp-using-unnamed")
        } else {
            t!("mcp-using", client = names.join(", "))
        };
        let theme = theme::current(ui.ctx());
        egui::Panel::top("mcp-banner")
            .exact_size(28.0)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(theme.accent_fill.color32())
                    .inner_margin(egui::Margin::symmetric(12, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = style::SPACE_2;
                    let color = theme.on_accent.color32();
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                    icons::paint(ui.painter(), rect, Icon::Activity, color);
                    ui.label(egui::RichText::new(text).font(style::strong(style::TEXT_BODY)).color(color));
                });
            });
    }
}

fn summary_entry(summary: &MachineSummary) -> Value {
    json!({
        "host": summary.host,
        "ligada_ha": summary.uptime_text(),
        "ligada_ha_minutos": summary.uptime_minutes,
        "disco_usado": summary.disk_used,
        "disco_tamanho": summary.disk_size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Connection;
    use crate::tests::open_session_tab;

    fn call(app: &mut Trinect, tool: &str, arguments: Value) -> Value {
        let (reply, mut answer) = oneshot::channel();
        let call = channel::Call { tool: tool.to_owned(), arguments, reply };
        app.mcp_call(&egui::Context::default(), 1, call);
        answer.try_recv().expect("answered at once")
    }

    fn text(result: &Value) -> &str {
        result["content"][0]["text"].as_str().unwrap()
    }

    fn app_with_pdv() -> (Trinect, TabId) {
        let mut app = Trinect::new(tokio::runtime::Runtime::new().unwrap(), None);
        let mut connection: Connection = toml::from_str(
            "id = \"pdv\"\nname = \"PDV 224501\"\nhost = \"192.0.2.10\"\nfolder = \"Loja 224\"",
        )
        .unwrap();
        connection.ssh.user = "suporte".into();
        connection.ssh.key_file = Some("/home/suporte/.ssh/id_pdv".into());
        connection.notes = "reiniciar fora do pico".into();
        app.catalog.connections.push(connection);
        app.catalog.normalize();
        let tab = open_session_tab(&mut app, false, true);
        app.sessions.get_mut(tab).unwrap().connection = Some("pdv".into());
        (app, tab)
    }

    #[test]
    fn the_current_session_brings_the_notes_but_no_login_or_key() {
        let (mut app, tab) = app_with_pdv();
        let result = call(&mut app, tools::CURRENT_SESSION, json!({}));
        let text = text(&result);
        assert!(!text.contains("suporte") && !text.contains("id_pdv"), "{text}");
        let entry: Value = serde_json::from_str(text).unwrap();
        assert_eq!(entry["sessao"], tab.number());
        assert_eq!(entry["observacoes"], "reiniciar fora do pico");
        assert_eq!(entry["grupo"], "Loja 224");
        assert_eq!(entry["servicos"]["ssh"], "open");
        assert_eq!(entry["em_foco"], true);
    }

    #[test]
    fn without_a_tab_in_front_the_current_session_says_so() {
        let (mut app, _) = app_with_pdv();
        app.sessions.show_catalog();
        let result = call(&mut app, tools::CURRENT_SESSION, json!({}));
        assert_eq!(result["isError"], true);
    }

    #[test]
    fn closing_takes_a_session_number() {
        let (mut app, tab) = app_with_pdv();
        let listed = call(&mut app, tools::LIST_SESSIONS, json!({}));
        assert!(text(&listed).contains("PDV") || text(&listed).contains("127.0.0.1"));
        assert_eq!(call(&mut app, tools::CLOSE_SESSION, json!({}))["isError"], true);
        assert!(app.sessions.get(tab).is_some(), "the tab in front stays");
        let closed = call(&mut app, tools::CLOSE_SESSION, json!({ "sessao": tab.number() }));
        assert_eq!(closed.get("isError"), None);
        assert!(app.sessions.get(tab).is_none());
        assert_eq!(call(&mut app, tools::CLOSE_SESSION, json!({ "sessao": tab.number() }))["isError"], true);
    }

    #[test]
    fn a_tab_of_a_team_not_let_in_stays_out_of_sight() {
        let (mut app, tab) = app_with_pdv();
        app.catalog.teams.push(toml::from_str("id = \"suporte\"\nname = \"Suporte\"\nsrc = \"/x\"").unwrap());
        let part =
            crate::catalog::Catalog { connections: app.catalog.connections.clone(), ..Default::default() };
        app.catalog.connections.clear();
        crate::team::attach(&mut app.catalog, "suporte", &part);
        assert_eq!(call(&mut app, tools::CURRENT_SESSION, json!({}))["isError"], true);
        let listed: Value =
            serde_json::from_str(text(&call(&mut app, tools::LIST_SESSIONS, json!({})))).unwrap();
        assert_eq!(listed["sessoes"], json!([]));
        app.prefs.mcp.teams.insert("suporte".into());
        let entry: Value =
            serde_json::from_str(text(&call(&mut app, tools::CURRENT_SESSION, json!({})))).unwrap();
        assert_eq!(entry["sessao"], tab.number());
    }

    #[test]
    fn an_open_call_needs_a_connection_or_an_address() {
        let (mut app, tab) = app_with_pdv();
        assert_eq!(call(&mut app, tools::OPEN_CONNECTION, json!({}))["isError"], true);
        assert_eq!(call(&mut app, tools::OPEN_CONNECTION, json!({ "conexao": "nada" }))["isError"], true);
        // The connection already open comes forward instead of a second tab.
        app.sessions.show_catalog();
        let (reply, mut answer) = oneshot::channel();
        let open = channel::Call {
            tool: tools::OPEN_CONNECTION.into(),
            arguments: json!({ "conexao": "PDV 224501" }),
            reply,
        };
        let ctx = egui::Context::default();
        app.mcp_call(&ctx, 1, open);
        assert_eq!(app.sessions.active(), Some(tab));
        app.mcp_answer_opened(&ctx);
        let entry: Value = serde_json::from_str(text(&answer.try_recv().unwrap())).unwrap();
        assert_eq!(entry["sessao"], tab.number());
    }
}
