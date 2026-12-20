//! The window's side of MCP: the channel opened and closed with the
//! preference, the calls run on the open tabs, and the notice that an AI
//! client is connected.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use std::path::PathBuf;

use super::{channel, files, screen, tools};
use crate::catalog::Services;
use crate::catalog_list::QuickTarget;
use crate::form::{ConnectForm, Kind};
use crate::i18n::t;
use crate::icons::{self, Icon};
use crate::machine_summary::{self, MachineSummary};
use crate::tabs::TabId;
use crate::{Tab, TabState, Trinect, components, credentials, multi_run, style, tab_state, theme};

/// How long `abrir_conexao` waits for the tab: long enough for the user to
/// type a password or accept a host key in the window.
const OPEN_WAIT: Duration = Duration::from_secs(120);

/// What the AI asked to do that waits for Permitir in the window.
pub(crate) struct Ask {
    tab: TabId,
    /// The name the client gave, for the question.
    client: String,
    action: Action,
    reply: oneshot::Sender<Value>,
}

enum Action {
    File(super::files::Change),
    /// `confirm`: a saved command marked to ask before it runs.
    Run {
        command: String,
        timeout: Duration,
        confirm: bool,
    },
    Type {
        text: String,
        enter: bool,
    },
    /// The mouse or keyboard on the screen of the tab.
    Screen(screen::Control),
    /// `liberar_tela` on a tab whose screen is open.
    SeeScreen,
    /// `liberar_tela` on a tab without the screen: it opens in a tab of
    /// its own, with VNC only.
    OpenScreen {
        connection: String,
    },
    Task(screen::Task),
}

/// `aguardar`: the text looked for in the terminal of a tab.
pub(crate) struct TextWait {
    tab: TabId,
    text: String,
    reply: oneshot::Sender<Value>,
    until: Instant,
}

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
            self.mcp_tasks.clear();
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
                    // Nobody is left to carry a task on.
                    if self.mcp_clients.is_empty() {
                        self.mcp_tasks.clear();
                    }
                }
                channel::Event::Call(client, call) => self.mcp_call(ctx, client, call),
            }
        }
        self.mcp_answer_opened(ctx);
        self.mcp_answer_waits(ctx);
        self.mcp_screen_tick();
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
            tools::RUN_COMMAND | tools::RUN_SAVED | tools::TERMINAL_TYPE => {
                match self.mcp_action(&tool, &arguments) {
                    Ok((tab, action)) => return self.mcp_ask_or_do(ctx, client, tab, action, reply),
                    Err(text) => tools::error(text),
                }
            }
            tools::LIST_FILES | tools::READ_FILE | tools::DOWNLOAD_FILE => {
                match self.mcp_tab(&arguments).and_then(|tab| self.mcp_link(tab)) {
                    Err(text) => tools::error(text),
                    Ok(link) => {
                        let path = tools::string_arg(&arguments, "caminho").unwrap_or(".").to_owned();
                        let limit = arguments.get("limite_bytes").and_then(Value::as_u64);
                        let limit = limit.unwrap_or(files::DEFAULT_READ).clamp(1, files::MAX_READ);
                        let into = tools::string_arg(&arguments, "destino")
                            .map_or_else(crate::sftp::download_dir, PathBuf::from);
                        let tool = tool.clone();
                        self.runtime.spawn(async move {
                            let answer = match tool.as_str() {
                                tools::LIST_FILES => files::list(link, path).await,
                                tools::READ_FILE => files::read(link, path, limit).await,
                                _ => files::download(link, path, into).await,
                            };
                            let _ = reply.send(answer);
                        });
                        return;
                    }
                }
            }
            tools::UPLOAD_FILE | tools::DELETE_FILE | tools::RENAME_FILE => {
                match self.mcp_tab(&arguments).and_then(|tab| Ok((tab, file_change(&tool, &arguments)?))) {
                    Ok((tab, change)) => {
                        return self.mcp_ask_or_do(ctx, client, tab, Action::File(change), reply);
                    }
                    Err(text) => tools::error(text),
                }
            }
            tools::TERMINAL_READ => {
                let lines = arguments.get("linhas").and_then(Value::as_u64).map_or(0, |lines| lines as usize);
                match self.mcp_tab(&arguments).and_then(|tab| self.mcp_terminal_text(tab, lines)) {
                    Ok(text) => tools::text(text),
                    Err(text) => tools::error(text),
                }
            }
            tools::WAIT => match (self.mcp_tab(&arguments), tools::string_arg(&arguments, "texto")) {
                (Ok(tab), Some(text)) => {
                    let until = Instant::now() + tools::timeout_arg(&arguments);
                    return self.mcp_text_waits.push(TextWait { tab, text: text.to_owned(), reply, until });
                }
                (Err(text), _) => tools::error(text),
                (_, None) => tools::error(t!("mcp-text-missing")),
            },
            tools::RELEASE_SCREEN => match self.mcp_screen_release(&arguments) {
                Ok((tab, action)) => return self.mcp_ask_or_do(ctx, client, tab, action, reply),
                Err(text) => tools::error(text),
            },
            screen::CAPTURE => match self.mcp_capture(&arguments) {
                Ok((framebuffer, delay, width)) => {
                    self.runtime.spawn(async move {
                        tokio::time::sleep(delay).await;
                        let captured =
                            tokio::task::spawn_blocking(move || screen::capture(&framebuffer, width)).await;
                        let answer = match captured {
                            Ok(Ok((image, _))) => image,
                            Ok(Err(text)) => tools::error(text),
                            Err(error) => tools::error(error.to_string()),
                        };
                        let _ = reply.send(answer);
                    });
                    return;
                }
                Err(text) => tools::error(text),
            },
            screen::CLICK | screen::DRAG | screen::SCROLL | screen::TYPE | screen::KEY => {
                match self.mcp_control(&tool, &arguments) {
                    Ok((tab, control)) => {
                        return self.mcp_ask_or_do(ctx, client, tab, Action::Screen(control), reply);
                    }
                    Err(text) => tools::error(text),
                }
            }
            tools::START_TASK => match self.mcp_task_asked(&arguments) {
                Ok((tab, task)) => return self.mcp_ask_or_do(ctx, client, tab, Action::Task(task), reply),
                Err(text) => tools::error(text),
            },
            tools::END_TASK => match self.mcp_tab(&arguments) {
                Ok(tab) => match self.mcp_tasks.remove(&tab) {
                    Some(task) => {
                        log::info!("mcp.task.end {}", tab.number());
                        tools::text(t!("mcp-task-ended", task = task.description))
                    }
                    None => tools::error(t!("mcp-task-none")),
                },
                Err(text) => tools::error(text),
            },
            tool => tools::error(t!("mcp-error-tool", tool = tool)),
        };
        let _ = reply.send(result);
    }

    /// The command or text of a call that runs or types something, and the
    /// tab it goes to.
    fn mcp_action(&self, tool: &str, arguments: &Value) -> Result<(TabId, Action), String> {
        let tab = self.mcp_tab(arguments)?;
        let timeout = tools::timeout_arg(arguments);
        let action = match tool {
            tools::RUN_COMMAND => {
                let command =
                    tools::string_arg(arguments, "comando").ok_or_else(|| t!("mcp-command-missing"))?;
                Action::Run { command: command.to_owned(), timeout, confirm: false }
            }
            tools::RUN_SAVED => {
                let name =
                    tools::string_arg(arguments, "nome").ok_or_else(|| t!("mcp-saved-unknown", name = ""))?;
                let (command, confirm) = self.mcp_saved(tab, name)?;
                Action::Run { command, timeout, confirm }
            }
            _ => {
                // Control characters such as Ctrl+C come as they are.
                let text = arguments.get("texto").and_then(Value::as_str).unwrap_or_default();
                if text.is_empty() {
                    return Err(t!("mcp-text-missing"));
                }
                let enter = arguments.get("enter").and_then(Value::as_bool).unwrap_or(false);
                Action::Type { text: text.to_owned(), enter }
            }
        };
        Ok((tab, action))
    }

    /// The saved command `name` of the connection of the tab, its
    /// `{variables}` filled in as the terminal fills them, and whether it is
    /// marked to confirm.
    fn mcp_saved(&self, tab: TabId, name: &str) -> Result<(String, bool), String> {
        let open = self.sessions.get(tab).ok_or_else(|| t!("mcp-session-gone"))?;
        let connection = open.connection.as_deref().and_then(|id| self.catalog.get(id));
        let folder = connection.map_or("", |connection| connection.folder.as_str());
        let saved = self
            .catalog
            .commands
            .iter()
            .filter(|saved| !saved.is_blank() && saved.applies_to(folder))
            .find(|saved| saved.name.trim().eq_ignore_ascii_case(name))
            .ok_or_else(|| t!("mcp-saved-unknown", name = name))?;
        let vars = match connection {
            Some(connection) => crate::terminal::vars::Vars::of(connection),
            None => crate::terminal::vars::Vars::new(&open.name, &open.host, "", &[]),
        };
        Ok((crate::terminal::vars::expand(&saved.command, &vars), saved.confirm))
    }

    /// Runs or types what the AI asked when it needs no Permitir, or puts
    /// it in the queue of questions of the window.
    fn mcp_ask_or_do(
        &mut self,
        ctx: &egui::Context,
        client: channel::ClientId,
        tab: TabId,
        action: Action,
        reply: oneshot::Sender<Value>,
    ) {
        let allowed_here = self.mcp_session_allowed.contains(&tab);
        let task = self.mcp_task_uses(tab);
        let free = match &action {
            Action::Run { confirm: true, .. } => false,
            // A dangerous word or sudo asks even inside a task: the task
            // was let in for its description, not for any command.
            Action::Run { command, .. } => {
                let reads = tools::reads_only(command, &self.prefs.mcp.read_commands);
                reads
                    || ((allowed_here || task.commands)
                        && multi_run::danger_words(command).is_empty()
                        && !multi_run::has_sudo(command))
            }
            Action::Type { .. } => allowed_here || task.commands,
            // Deleting asks outside a task: it cannot be undone.
            Action::File(files::Change::Delete { .. }) => task.files,
            Action::File(_) => allowed_here || task.files,
            Action::Screen(_) => task.screen,
            Action::SeeScreen => self.mcp_screens.contains_key(&tab),
            Action::OpenScreen { .. } | Action::Task(_) => false,
        };
        if free {
            return self.mcp_do(ctx, tab, action, reply);
        }
        let client = self.mcp_client_name(client);
        self.mcp_asks.push_back(Ask { tab, client, action, reply });
    }

    fn mcp_client_name(&self, client: channel::ClientId) -> String {
        let name = self.mcp_clients.get(&client).filter(|name| !name.is_empty()).cloned();
        name.unwrap_or_else(|| t!("mcp-client-unnamed"))
    }

    fn mcp_do(&mut self, ctx: &egui::Context, tab: TabId, action: Action, reply: oneshot::Sender<Value>) {
        let action = match action {
            Action::SeeScreen => {
                self.mcp_screens.entry(tab).or_default();
                let _ = reply.send(self.mcp_screen_size(tab));
                return;
            }
            Action::OpenScreen { connection } => {
                let only = Services { ssh: false, sftp: false, vnc: true };
                self.open_connection_only(ctx, &connection, Some(only));
                match self.sessions.active() {
                    Some(opened) if opened != tab => {
                        self.mcp_screens.insert(opened, screen::Grant::default());
                        let until = Instant::now() + OPEN_WAIT;
                        self.mcp_waits.push(OpenWait { tab: opened, reply, until });
                    }
                    _ => {
                        let _ = reply.send(tools::error(t!("mcp-open-what")));
                    }
                }
                return;
            }
            Action::Task(task) => {
                if task.uses.screen {
                    self.mcp_screens.entry(tab).or_default();
                }
                log::info!("mcp.task {}", tab.number());
                self.mcp_tasks.insert(tab, task);
                let _ =
                    reply.send(tools::text(t!("mcp-task-started", minutes = self.prefs.mcp.task_minutes)));
                return;
            }
            action => action,
        };
        let Some(Tab { state: TabState::Open(session), .. }) = self.sessions.get_mut(tab) else {
            let _ = reply.send(tools::error(t!("mcp-session-not-open")));
            return;
        };
        match action {
            Action::File(change) => {
                let link = match session.ssh.as_ref() {
                    Some(ssh) => std::sync::Arc::clone(&ssh.link),
                    None => {
                        let _ = reply.send(tools::error(t!("mcp-session-no-ssh")));
                        return;
                    }
                };
                log::info!("mcp.file {}", tab.number());
                self.runtime.spawn(async move {
                    let _ = reply.send(change.apply(link).await);
                });
            }
            Action::Run { command, timeout, .. } => {
                let Some(link) = session.ssh.as_ref().map(|ssh| std::sync::Arc::clone(&ssh.link)) else {
                    let _ = reply.send(tools::error(t!("mcp-session-no-ssh")));
                    return;
                };
                log::info!("mcp.run {}: {}", tab.number(), command.len());
                self.runtime.spawn(async move {
                    let output = trinect_ssh::ExecOutput::default();
                    let run = async { link.connection().await?.exec_into(&command, None, &output).await };
                    let answer = match tokio::time::timeout(timeout, run).await {
                        Ok(Ok(exec)) => tools::exec_result(&exec, false),
                        Ok(Err(error)) => tools::error(error.to_string()),
                        Err(_) => tools::exec_result(&output.exec(None), true),
                    };
                    let _ = reply.send(answer);
                });
            }
            Action::Type { text, enter } => {
                let answer = match &mut session.terminal {
                    Some(column) => {
                        column.type_command(&text, enter);
                        tools::text(t!("mcp-typed"))
                    }
                    None => tools::error(t!("mcp-session-no-terminal")),
                };
                let _ = reply.send(answer);
            }
            Action::Screen(control) => {
                let answer = match &session.vnc {
                    Some((_, view)) if view.view_only => tools::error(t!("mcp-screen-view-only")),
                    Some((vnc, _)) => {
                        log::info!("mcp.screen {}", tab.number());
                        control.send(vnc);
                        tools::text(t!("mcp-screen-done"))
                    }
                    None => tools::error(t!("mcp-screen-none")),
                };
                let _ = reply.send(answer);
            }
            Action::SeeScreen | Action::OpenScreen { .. } | Action::Task(_) => unreachable!("done above"),
        }
    }

    /// The SSH login of the tab, which the file tools open SFTP on.
    fn mcp_link(&self, tab: TabId) -> Result<std::sync::Arc<trinect_ssh::Link>, String> {
        let Some(Tab { state: TabState::Open(session), .. }) = self.sessions.get(tab) else {
            return Err(t!("mcp-session-not-open"));
        };
        let ssh = session.ssh.as_ref().ok_or_else(|| t!("mcp-session-no-ssh"))?;
        Ok(std::sync::Arc::clone(&ssh.link))
    }

    fn mcp_terminal_text(&self, tab: TabId, lines: usize) -> Result<String, String> {
        let Some(Tab { state: TabState::Open(session), .. }) = self.sessions.get(tab) else {
            return Err(t!("mcp-session-not-open"));
        };
        let column = session.terminal.as_ref().ok_or_else(|| t!("mcp-session-no-terminal"))?;
        column.text(lines.min(tools::MAX_LINES)).ok_or_else(|| t!("mcp-session-no-terminal"))
    }

    /// What the task of the tab lets in without asking; nothing without a
    /// task, past its time or while the user holds the screen.
    fn mcp_task_uses(&mut self, tab: TabId) -> screen::Uses {
        if self.mcp_tasks.get(&tab).is_some_and(|task| Instant::now() >= task.until) {
            log::info!("mcp.task.expired {}", tab.number());
            self.mcp_tasks.remove(&tab);
        }
        match self.mcp_tasks.get(&tab) {
            Some(task) if !task.paused => task.uses,
            _ => screen::Uses::default(),
        }
    }

    /// The screen of the tab: its VNC session and view, when open.
    fn mcp_vnc(&self, tab: TabId) -> Result<&(trinect_rfb::Session, Box<crate::vnc_view::VncView>), String> {
        let Some(Tab { state: TabState::Open(session), .. }) = self.sessions.get(tab) else {
            return Err(t!("mcp-session-not-open"));
        };
        session.vnc.as_ref().ok_or_else(|| t!("mcp-screen-none"))
    }

    /// The tab of a `tela_*` call, whose screen the user let the AI see.
    fn mcp_screen_tab(&self, arguments: &Value) -> Result<TabId, String> {
        if !self.prefs.mcp.screen {
            return Err(t!("mcp-screen-off"));
        }
        let tab = self.mcp_tab(arguments)?;
        if !self.mcp_screens.contains_key(&tab) {
            return Err(t!("mcp-screen-ask"));
        }
        self.mcp_vnc(tab)?;
        Ok(tab)
    }

    fn mcp_screen_size(&self, tab: TabId) -> Value {
        match self.mcp_vnc(tab) {
            Ok((vnc, _)) => {
                let fb = vnc.framebuffer.lock().unwrap_or_else(PoisonError::into_inner);
                tools::data(&json!({
                    "sessao": tab.number(),
                    "largura_tela": fb.width(),
                    "altura_tela": fb.height(),
                }))
            }
            Err(text) => tools::error(text),
        }
    }

    /// What `liberar_tela` asks for: the screen of the tab, or a tab of its
    /// own for the screen of the connection.
    fn mcp_screen_release(&self, arguments: &Value) -> Result<(TabId, Action), String> {
        if !self.prefs.mcp.screen {
            return Err(t!("mcp-screen-off"));
        }
        let tab = self.mcp_tab(arguments)?;
        if self.mcp_vnc(tab).is_ok() {
            return Ok((tab, Action::SeeScreen));
        }
        let open = self.sessions.get(tab).ok_or_else(|| t!("mcp-session-gone"))?;
        let connection = open
            .connection
            .as_deref()
            .and_then(|id| self.catalog.get(id))
            .filter(|connection| connection.services.vnc)
            .ok_or_else(|| t!("mcp-screen-none"))?;
        Ok((tab, Action::OpenScreen { connection: connection.id.clone() }))
    }

    /// The framebuffer a capture reads, how long it waits for the gap
    /// between captures, and the width asked.
    fn mcp_capture(
        &mut self,
        arguments: &Value,
    ) -> Result<(Arc<Mutex<trinect_rfb::Framebuffer>>, Duration, u64), String> {
        let tab = self.mcp_screen_tab(arguments)?;
        let framebuffer = Arc::clone(&self.mcp_vnc(tab)?.0.framebuffer);
        let width = screen::width_arg(arguments);
        let screen_width = framebuffer.lock().unwrap_or_else(PoisonError::into_inner).width();
        let now = Instant::now();
        let grant = self.mcp_screens.entry(tab).or_default();
        let at = grant.last_capture.map_or(now, |last| (last + screen::CAPTURE_GAP).max(now));
        grant.last_capture = Some(at);
        grant.scale = screen::step(screen_width, width);
        Ok((framebuffer, at - now, width))
    }

    fn mcp_control(&self, tool: &str, arguments: &Value) -> Result<(TabId, screen::Control), String> {
        let tab = self.mcp_screen_tab(arguments)?;
        let (vnc, view) = self.mcp_vnc(tab)?;
        if view.view_only {
            return Err(t!("mcp-screen-view-only"));
        }
        if self.mcp_tasks.get(&tab).is_some_and(|task| task.paused && task.uses.screen) {
            return Err(t!("mcp-task-paused"));
        }
        let size = {
            let fb = vnc.framebuffer.lock().unwrap_or_else(PoisonError::into_inner);
            (fb.width(), fb.height())
        };
        let scale = self.mcp_screens.get(&tab).map_or(1, |grant| grant.scale);
        Ok((tab, screen::control(tool, arguments, scale, size)?))
    }

    /// The task `iniciar_tarefa` asks to let in.
    fn mcp_task_asked(&self, arguments: &Value) -> Result<(TabId, screen::Task), String> {
        let tab = self.mcp_tab(arguments)?;
        let description =
            tools::string_arg(arguments, "descricao").ok_or_else(|| t!("mcp-task-description"))?;
        let uses = screen::Uses::from_arg(arguments)?;
        if uses.screen {
            if !self.prefs.mcp.screen {
                return Err(t!("mcp-screen-off"));
            }
            self.mcp_vnc(tab).map_err(|_| t!("mcp-task-no-screen"))?;
        }
        let minutes = u64::from(self.prefs.mcp.task_minutes.max(1));
        Ok((
            tab,
            screen::Task {
                description: description.to_owned(),
                uses,
                until: Instant::now() + Duration::from_secs(minutes * 60),
                paused: false,
            },
        ))
    }

    /// Ends the tasks past their time or whose tab closed, pauses a task
    /// when the user clicks or types on its screen, and marks the screens
    /// the AI controls.
    fn mcp_screen_tick(&mut self) {
        let now = Instant::now();
        let sessions = &self.sessions;
        self.mcp_tasks.retain(|tab, _| sessions.get(*tab).is_some());
        self.mcp_tasks.retain(|_, task| now < task.until);
        self.mcp_screens.retain(|tab, _| sessions.get(*tab).is_some());
        for (tab, open) in self.sessions.iter_mut() {
            let TabState::Open(session) = &mut open.state else { continue };
            let Some((_, view)) = &mut session.vnc else { continue };
            let acted = std::mem::take(&mut view.user_acted);
            let task = self.mcp_tasks.get_mut(&tab).filter(|task| task.uses.screen);
            view.ai_control = match task {
                Some(task) => {
                    if acted && !task.paused {
                        log::info!("mcp.task.paused {}", tab.number());
                        task.paused = true;
                    }
                    !task.paused
                }
                None => false,
            };
        }
    }

    /// Answers the `aguardar` calls whose text showed up, whose time ran out
    /// or whose tab went away.
    fn mcp_answer_waits(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        for wait in std::mem::take(&mut self.mcp_text_waits) {
            if wait.reply.is_closed() {
                continue;
            }
            let answer = match self.mcp_terminal_text(wait.tab, tools::MAX_LINES) {
                Err(text) => Some(tools::error(text)),
                Ok(text) if text.contains(&wait.text) => Some(tools::data(&json!({ "encontrado": true }))),
                Ok(_) if now >= wait.until => Some(tools::data(&json!({ "encontrado": false }))),
                Ok(_) => None,
            };
            match answer {
                Some(answer) => {
                    let _ = wait.reply.send(answer);
                }
                None => self.mcp_text_waits.push(wait),
            }
        }
        if !self.mcp_text_waits.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// The question of the first action waiting for Permitir: the machine,
    /// the exact command or text and its dangerous words.
    pub(crate) fn mcp_ask_ui(&mut self, ctx: &egui::Context) {
        while self
            .mcp_asks
            .front()
            .is_some_and(|ask| ask.reply.is_closed() || self.sessions.get(ask.tab).is_none())
        {
            if let Some(ask) = self.mcp_asks.pop_front() {
                let _ = ask.reply.send(tools::error(t!("mcp-session-gone")));
            }
        }
        let Some(ask) = self.mcp_asks.front() else { return };
        let Some(tab) = self.sessions.get(ask.tab) else { return };
        let (question, shown, words) = match &ask.action {
            Action::Run { command, .. } => {
                let question = t!("mcp-ask-run", client = ask.client.as_str(), name = tab.name.as_str());
                (question, command.to_owned(), multi_run::danger_words(command))
            }
            Action::File(change) => {
                let (client, name) = (ask.client.as_str(), tab.name.as_str());
                let (question, words) = match change {
                    files::Change::Upload { .. } => {
                        (t!("mcp-ask-upload", client = client, name = name), Vec::new())
                    }
                    files::Change::Delete { .. } => {
                        (t!("mcp-ask-delete", client = client, name = name), vec![t!("mcp-ask-delete-word")])
                    }
                    files::Change::Rename { .. } => {
                        (t!("mcp-ask-rename", client = client, name = name), Vec::new())
                    }
                };
                (question, change.shown(), words)
            }
            Action::Type { text, enter } => {
                let question = t!("mcp-ask-type", client = ask.client.as_str(), name = tab.name.as_str());
                let mut shown = visible_controls(text);
                if *enter {
                    shown.push_str(" \u{23ce}");
                }
                (question, shown, Vec::new())
            }
            Action::Screen(control) => {
                let question = t!("mcp-ask-control", client = ask.client.as_str(), name = tab.name.as_str());
                let shown = match control {
                    screen::Control::Type(text) => visible_controls(text),
                    control => control.shown(),
                };
                (question, shown, Vec::new())
            }
            Action::SeeScreen | Action::OpenScreen { .. } => {
                let question = t!("mcp-ask-screen", client = ask.client.as_str(), name = tab.name.as_str());
                (question, t!("mcp-ask-screen-detail"), Vec::new())
            }
            Action::Task(task) => {
                let question = t!("mcp-ask-task", client = ask.client.as_str(), name = tab.name.as_str());
                let shown = t!(
                    "mcp-ask-task-detail",
                    task = task.description.as_str(),
                    uses = task.uses.shown(),
                    minutes = self.prefs.mcp.task_minutes
                );
                (question, shown, Vec::new())
            }
        };
        // "Permitir nesta sessão" lets in commands, typing and files of the
        // tab; the screen and tasks are let in one by one.
        let by_session = matches!(ask.action, Action::Run { .. } | Action::Type { .. } | Action::File(_));
        let mut choice = None;
        let mut allow_session = false;
        let modal = components::dialog(ctx, egui::Id::unique("mcp-ask"), style::DIALOG_M, |ui| {
            if components::dialog_header(ui, Icon::Alert, &t!("mcp-ask-title"), None, true) {
                choice = Some(Choice::Deny);
            }
            components::dialog_body(ui, |ui| {
                ui.label(question);
                ui.weak(egui::RichText::new(&tab.host).font(style::monospace(style::TEXT_CAPTION)));
                components::fingerprint_box(ui, &shown);
                if !words.is_empty() {
                    let bold = t!("terminal-confirm-contains");
                    components::danger_box(ui, &bold, &words.join(", "), &t!("terminal-confirm-danger"));
                }
            });
            components::dialog_footer(
                ui,
                |ui| {
                    if by_session
                        && words.is_empty()
                        && ui.add(components::ghost(t!("mcp-ask-allow-session"))).clicked()
                    {
                        allow_session = true;
                    }
                },
                |ui| {
                    if ui.add(components::button(t!("mcp-ask-deny"))).clicked() {
                        choice = Some(Choice::Deny);
                    }
                    let allow = t!("mcp-ask-allow");
                    let button =
                        if words.is_empty() { components::primary(allow) } else { components::danger(allow) };
                    if ui.add(button).clicked() {
                        choice = Some(Choice::Allow);
                    }
                },
            );
        });
        if allow_session {
            choice = Some(Choice::AllowSession);
        }
        if modal.should_close() && choice.is_none() {
            choice = Some(Choice::Deny);
        }
        let Some(choice) = choice else { return };
        let ask = self.mcp_asks.pop_front().expect("question shown");
        log::info!("mcp.ask {}: {choice:?}", ask.tab.number());
        match choice {
            Choice::Deny => {
                let _ = ask.reply.send(tools::error(t!("mcp-denied")));
            }
            Choice::AllowSession => {
                self.mcp_session_allowed.insert(ask.tab);
                self.mcp_do(ctx, ask.tab, ask.action, ask.reply);
            }
            Choice::Allow => self.mcp_do(ctx, ask.tab, ask.action, ask.reply),
        }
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
    /// connected, with the task under way and its Interromper.
    pub(crate) fn mcp_banner(&mut self, ui: &mut egui::Ui) {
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
        // The task of the tab in front, or any other.
        let task = self
            .sessions
            .active()
            .filter(|tab| self.mcp_tasks.contains_key(tab))
            .or_else(|| self.mcp_tasks.keys().next().copied());
        let task_text = task.and_then(|tab| self.mcp_tasks.get(&tab)).map(|task| {
            let description = task.description.as_str();
            if task.paused {
                t!("mcp-task-paused-banner", task = description)
            } else {
                t!("mcp-task-banner", task = description)
            }
        });
        let paused = task.and_then(|tab| self.mcp_tasks.get(&tab)).is_some_and(|task| task.paused);
        let (mut resume, mut stop) = (false, false);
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
                    if let Some(task_text) = task_text {
                        ui.label(egui::RichText::new(task_text).color(color));
                        if paused && ui.add(components::button(t!("mcp-task-resume")).small()).clicked() {
                            resume = true;
                        }
                        if ui.add(components::button(t!("mcp-task-stop")).small()).clicked() {
                            stop = true;
                        }
                    }
                });
            });
        let Some(tab) = task else { return };
        if stop {
            log::info!("mcp.task.stopped {}", tab.number());
            self.mcp_tasks.remove(&tab);
        } else if resume && let Some(task) = self.mcp_tasks.get_mut(&tab) {
            task.paused = false;
        }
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

    fn pending(app: &mut Trinect, tool: &str, arguments: Value) -> oneshot::Receiver<Value> {
        let (reply, answer) = oneshot::channel();
        let call = channel::Call { tool: tool.to_owned(), arguments, reply };
        app.mcp_call(&egui::Context::default(), 1, call);
        answer
    }

    #[test]
    fn a_command_that_writes_waits_for_permitir_and_one_that_reads_does_not() {
        let (mut app, _) = app_with_pdv();
        let _reading = pending(&mut app, tools::RUN_COMMAND, json!({ "comando": "df -h" }));
        assert!(app.mcp_asks.is_empty(), "df -h runs at once");
        let mut chained = pending(&mut app, tools::RUN_COMMAND, json!({ "comando": "df -h; rm x" }));
        assert_eq!(app.mcp_asks.len(), 1);
        assert!(chained.try_recv().is_err(), "waits for the user");
        let mut typed = pending(&mut app, tools::TERMINAL_TYPE, json!({ "texto": "q" }));
        assert_eq!(app.mcp_asks.len(), 2);
        assert!(typed.try_recv().is_err());
        let missing = call(&mut app, tools::RUN_COMMAND, json!({}));
        assert_eq!(missing["isError"], true);
    }

    #[test]
    fn allowed_for_the_session_types_at_once_but_a_dangerous_word_still_asks() {
        let (mut app, tab) = app_with_pdv();
        app.mcp_session_allowed.insert(tab);
        let typed = call(&mut app, tools::TERMINAL_TYPE, json!({ "texto": "q", "enter": true }));
        assert_eq!(typed.get("isError"), None);
        let _restart = pending(&mut app, tools::RUN_COMMAND, json!({ "comando": "systemctl restart nginx" }));
        assert_eq!(app.mcp_asks.len(), 1);
        let _sudo = pending(&mut app, tools::RUN_COMMAND, json!({ "comando": "sudo ls /root" }));
        assert_eq!(app.mcp_asks.len(), 2);
    }

    #[test]
    fn a_saved_command_marked_to_confirm_asks_and_an_unknown_one_fails() {
        let (mut app, _) = app_with_pdv();
        app.catalog.commands.push(crate::catalog::SavedCommand {
            name: "Reiniciar caixa".into(),
            command: "systemctl --user restart pdv@{nome}".into(),
            scope: String::new(),
            paste: false,
            confirm: true,
        });
        let _saved = pending(&mut app, tools::RUN_SAVED, json!({ "nome": "reiniciar caixa" }));
        assert_eq!(app.mcp_asks.len(), 1);
        let Some(Ask { action: Action::Run { command, .. }, .. }) = app.mcp_asks.front() else {
            panic!("a command")
        };
        assert_eq!(command, "systemctl --user restart pdv@PDV 224501");
        assert_eq!(call(&mut app, tools::RUN_SAVED, json!({ "nome": "nada" }))["isError"], true);
    }

    #[test]
    fn control_characters_show_in_the_question() {
        assert_eq!(visible_controls("\u{3}q\u{1b}"), "^Cq^[");
        assert_eq!(visible_controls("ls\r"), "ls\u{23ce}");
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

    #[test]
    fn the_screen_waits_for_the_setting_and_for_the_user() {
        let (mut app, tab) = app_with_pdv();
        assert_eq!(call(&mut app, tools::RELEASE_SCREEN, json!({}))["isError"], true, "off by default");
        app.prefs.mcp.screen = true;
        app.catalog.connections[0].services.vnc = false;
        assert_eq!(call(&mut app, tools::RELEASE_SCREEN, json!({}))["isError"], true);
        assert_eq!(call(&mut app, screen::CAPTURE, json!({}))["isError"], true, "not let in");
        assert_eq!(call(&mut app, screen::CLICK, json!({ "x": 1, "y": 1 }))["isError"], true);
        app.catalog.connections[0].services.vnc = true;
        let mut asked = pending(&mut app, tools::RELEASE_SCREEN, json!({}));
        assert!(matches!(app.mcp_asks.front(), Some(Ask { action: Action::OpenScreen { .. }, .. })));
        assert!(asked.try_recv().is_err(), "waits for the user");
        assert!(!app.mcp_screens.contains_key(&tab));
    }

    #[test]
    fn a_task_lets_its_commands_run_until_paused_or_over() {
        let (mut app, tab) = app_with_pdv();
        let started = pending(
            &mut app,
            tools::START_TASK,
            json!({ "descricao": "limpar a fila", "usa": ["comandos"] }),
        );
        assert_eq!(app.mcp_asks.len(), 1, "a task is always asked");
        let Some(Ask { action: Action::Task(task), .. }) = app.mcp_asks.pop_front() else { panic!("a task") };
        drop(started);
        app.mcp_tasks.insert(tab, task);
        let _writes = pending(&mut app, tools::RUN_COMMAND, json!({ "comando": "touch /tmp/fila" }));
        assert!(app.mcp_asks.is_empty(), "inside the task");
        let _sudo = pending(&mut app, tools::RUN_COMMAND, json!({ "comando": "sudo touch /tmp/fila" }));
        assert_eq!(app.mcp_asks.len(), 1, "sudo still asks");
        app.mcp_tasks.get_mut(&tab).unwrap().paused = true;
        let _paused = pending(&mut app, tools::RUN_COMMAND, json!({ "comando": "touch /tmp/fila" }));
        assert_eq!(app.mcp_asks.len(), 2, "a paused task lets nothing in");
        let task = app.mcp_tasks.get_mut(&tab).unwrap();
        (task.paused, task.until) = (false, Instant::now());
        let _over = pending(&mut app, tools::RUN_COMMAND, json!({ "comando": "touch /tmp/fila" }));
        assert_eq!(app.mcp_asks.len(), 3, "past its time");
        assert!(app.mcp_tasks.is_empty());
        assert_eq!(call(&mut app, tools::END_TASK, json!({}))["isError"], true);
    }

    #[test]
    fn a_task_on_the_screen_needs_the_screen_open() {
        let (mut app, _) = app_with_pdv();
        app.prefs.mcp.screen = true;
        let asked = json!({ "descricao": "sangria", "usa": ["tela"] });
        assert_eq!(call(&mut app, tools::START_TASK, asked)["isError"], true);
        assert_eq!(
            call(&mut app, tools::START_TASK, json!({ "descricao": "x", "usa": [] }))["isError"],
            true
        );
    }

    #[test]
    fn a_task_ends_with_its_tab() {
        let (mut app, tab) = app_with_pdv();
        let until = Instant::now() + Duration::from_secs(60);
        let uses = screen::Uses { commands: true, ..Default::default() };
        app.mcp_tasks.insert(tab, screen::Task { description: "x".into(), uses, until, paused: false });
        let ended = call(&mut app, tools::END_TASK, json!({}));
        assert_eq!(ended.get("isError"), None);
        app.mcp_tasks.insert(tab, screen::Task { description: "x".into(), uses, until, paused: false });
        app.close_tab(tab);
        app.mcp_screen_tick();
        assert!(app.mcp_tasks.is_empty());
    }
}

/// The file change of an `enviar_arquivo`, `apagar_arquivo` or
/// `renomear_arquivo` call.
fn file_change(tool: &str, arguments: &Value) -> Result<files::Change, String> {
    let path = |name: &str| {
        tools::string_arg(arguments, name)
            .map(str::to_owned)
            .ok_or_else(|| t!("mcp-path-missing", name = name))
    };
    Ok(match tool {
        tools::UPLOAD_FILE => {
            files::Change::Upload { from: PathBuf::from(path("origem")?), to: path("destino")? }
        }
        tools::DELETE_FILE => files::Change::Delete { path: path("caminho")? },
        _ => files::Change::Rename { from: path("de")?, to: path("para")? },
    })
}

#[derive(Debug, Clone, Copy)]
enum Choice {
    Allow,
    AllowSession,
    Deny,
}

/// Control characters as `^C`, so typing Ctrl+C or Esc shows in the question.
fn visible_controls(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\r' | '\n' => "\u{23ce}".to_owned(),
            c if (c as u32) < 0x20 => format!("^{}", char::from(b'@' + c as u8)),
            '\u{7f}' => "^?".to_owned(),
            c => c.to_string(),
        })
        .collect()
}
