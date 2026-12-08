//! The port forwards of a session and the Ports dialog (`portsDialog` of
//! the mockup). Every forward goes through the session's SSH connection,
//! and so through its jump.

use std::sync::{Arc, mpsc};

use eframe::egui;
use trinect_ssh::{Direction, Forwarding, Link};

use crate::catalog::Forward;
use crate::components;
use crate::failure::ssh_error;
use crate::i18n::t;
use crate::icons::{self, Icon};
use crate::style;
use crate::theme;

enum State {
    Stopped,
    Starting(mpsc::Receiver<Result<Forwarding, String>>),
    /// Dropping the handle stops the listener.
    Active(Forwarding),
    Error(String),
}

pub struct RunningForward {
    pub forward: Forward,
    /// Added in the dialog: lives only in this session.
    adhoc: bool,
    state: State,
}

/// The fields of "Ad hoc, this session only".
struct Draft {
    remote: bool,
    listen: String,
    host: String,
    port: String,
    error: Option<String>,
}

pub struct Ports {
    pub forwards: Vec<RunningForward>,
    link: Arc<Link>,
    runtime: tokio::runtime::Handle,
    pub open: bool,
    draft: Draft,
}

/// What the dialog asks of the app.
pub enum PortsClick {
    Edit,
}

async fn forward_through(link: &Link, forward: &Forward) -> Result<Forwarding, String> {
    let direction = if forward.remote { Direction::Remote } else { Direction::Local };
    let connection = link.connection().await.map_err(|error| ssh_error(&error))?;
    connection
        .forward(direction, forward.listen, &forward.host, forward.port)
        .await
        .map_err(|error| ssh_error(&error))
}

/// `-L 8080 → host:80`, as `fwText` of the mockup.
pub fn forward_text(forward: &Forward) -> String {
    let kind = if forward.remote { "-R" } else { "-L" };
    format!("{kind} {} → {}:{}", forward.listen, forward.host, forward.port)
}

impl Ports {
    /// Starts each forward marked to start on connect.
    pub async fn connect(link: Arc<Link>, forwards: &[Forward]) -> Self {
        let mut running = Vec::new();
        for forward in forwards {
            let state = if forward.auto {
                match forward_through(&link, forward).await {
                    Ok(handle) => State::Active(handle),
                    Err(error) => State::Error(error),
                }
            } else {
                State::Stopped
            };
            running.push(RunningForward { forward: forward.clone(), adhoc: false, state });
        }
        Ports {
            forwards: running,
            link,
            runtime: tokio::runtime::Handle::current(),
            open: false,
            draft: Draft {
                remote: false,
                listen: String::new(),
                host: "127.0.0.1".into(),
                port: String::new(),
                error: None,
            },
        }
    }

    pub fn active(&self) -> usize {
        self.forwards.iter().filter(|running| matches!(running.state, State::Active(_))).count()
    }

    /// The forwards that failed to start on connect, for one notice.
    pub fn errors(&self) -> Vec<String> {
        self.forwards
            .iter()
            .filter_map(|running| match &running.state {
                State::Error(error) => Some(t!(
                    "ports-start-failed",
                    forward = forward_text(&running.forward),
                    error = error.as_str()
                )),
                _ => None,
            })
            .collect()
    }

    fn start(&mut self, index: usize, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        let link = Arc::clone(&self.link);
        let forward = self.forwards[index].forward.clone();
        let repaint = ctx.clone();
        self.runtime.spawn(async move {
            let _ = tx.send(forward_through(&link, &forward).await);
            repaint.request_repaint();
        });
        self.forwards[index].state = State::Starting(rx);
    }

    fn stop(&mut self, index: usize) {
        if let State::Active(handle) = std::mem::replace(&mut self.forwards[index].state, State::Stopped) {
            // `stop` also releases the server port of a `-R`.
            self.runtime.spawn(handle.stop());
        }
    }

    /// Picks up the forwards that finished starting, and starts again on
    /// the new connection those whose connection was replaced, which carry
    /// nothing any more. Runs every frame for every open session, in the
    /// background tabs and with the dialog closed too.
    pub fn poll(&mut self, ctx: &egui::Context) {
        for running in &mut self.forwards {
            if let State::Active(handle) = &running.state
                && handle.is_stale(&self.link)
                && let State::Active(stale) = std::mem::replace(&mut running.state, State::Stopped)
            {
                let (tx, rx) = mpsc::channel();
                let link = Arc::clone(&self.link);
                let forward = running.forward.clone();
                let repaint = ctx.clone();
                self.runtime.spawn(async move {
                    // The old `-L` listener holds the port until it stops.
                    stale.stop().await;
                    let _ = tx.send(forward_through(&link, &forward).await);
                    repaint.request_repaint();
                });
                running.state = State::Starting(rx);
            }
            if let State::Starting(rx) = &running.state {
                match rx.try_recv() {
                    Ok(Ok(handle)) => running.state = State::Active(handle),
                    Ok(Err(error)) => running.state = State::Error(error),
                    Err(mpsc::TryRecvError::Empty) => {}
                    Err(mpsc::TryRecvError::Disconnected) => running.state = State::Stopped,
                }
            }
        }
    }

    fn add_adhoc(&mut self, ctx: &egui::Context) {
        let parse = |text: &str| text.trim().parse::<u16>().ok().filter(|port| *port > 0);
        let draft = &mut self.draft;
        let (Some(listen), Some(port)) = (parse(&draft.listen), parse(&draft.port)) else {
            draft.error = Some(t!("ports-range"));
            return;
        };
        let host = draft.host.trim().to_string();
        if host.is_empty() {
            draft.error = Some(t!("ports-no-host"));
            return;
        }
        draft.error = None;
        draft.listen.clear();
        draft.port.clear();
        let forward = Forward { remote: draft.remote, listen, host, port, auto: false, note: String::new() };
        self.forwards.push(RunningForward { forward, adhoc: true, state: State::Stopped });
        self.start(self.forwards.len() - 1, ctx);
    }

    /// The dialog: `name` and `host` of the connection, `server` the name
    /// a `-R` listens on, `jump` the label of its jump, `editable` whether
    /// the connection is in the catalog.
    pub fn dialog(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        server: &str,
        jump: Option<&str>,
        editable: bool,
    ) -> Option<PortsClick> {
        if !self.open {
            return None;
        }
        let theme = theme::current(ctx);
        let mut click = None;
        let mut close = false;
        let mut action: Option<(usize, bool)> = None;
        let mut remove = None;
        let mut add = false;
        let response = components::dialog(ctx, egui::Id::unique("ports-dialog"), style::DIALOG_L, |ui| {
            close = components::dialog_header(ui, Icon::Plug, &t!("ports-title", name = name), None, true);
            components::dialog_body(ui, |ui| {
                let route = match jump {
                    Some(jump) => t!("ports-route-jump", host = server, jump = jump),
                    None => t!("ports-route", host = server),
                };
                components::note(ui, &route);
                if self.forwards.is_empty() {
                    boxed(ui, theme.panel.color32(), |ui| components::note(ui, &t!("ports-empty")));
                }
                let count = self.forwards.len();
                let list = egui::Frame::NONE
                    .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
                    .corner_radius(style::RADIUS_M);
                let mut list_ui = (count > 0).then(|| list.begin(ui));
                for (index, running) in self.forwards.iter().enumerate() {
                    let Some(prepared) = list_ui.as_mut() else { break };
                    let ui = &mut prepared.content_ui;
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let forward = &running.forward;
                    let (color, label) = match &running.state {
                        State::Active(_) => (theme.ok, t!("ports-active")),
                        State::Starting(_) => (theme.warn, t!("ports-starting")),
                        State::Stopped => (theme.text_weak, t!("ports-stopped")),
                        State::Error(error) => (theme.danger, error.clone()),
                    };
                    let tip = if forward.remote {
                        t!(
                            "ports-tip-remote",
                            listen = forward.listen,
                            host = forward.host.as_str(),
                            port = forward.port,
                            name = name
                        )
                    } else {
                        t!(
                            "ports-tip-local",
                            listen = forward.listen,
                            host = forward.host.as_str(),
                            port = forward.port,
                            name = name
                        )
                    };
                    let (row, _) =
                        ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW), egui::Sense::hover());
                    if index + 1 < count {
                        ui.painter().hline(
                            row.x_range(),
                            row.bottom() - 0.5,
                            egui::Stroke::new(style::STROKE_THIN, theme.border.color32()),
                        );
                    }
                    let layout = egui::Layout::left_to_right(egui::Align::Center);
                    let inner = row.shrink2(egui::vec2(style::SPACE_3, 0.0));
                    let mut row_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(layout));
                    row_ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = style::SPACE_2;
                        let (dot, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot.center(), 4.0, color.color32());
                        ui.allocate_ui_with_layout(
                            egui::vec2(96.0, 18.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_min_width(96.0);
                                ui.add(
                                    egui::Label::new(egui::RichText::new(label).size(style::TEXT_CAPTION))
                                        .truncate(),
                                )
                            },
                        );
                        let kind = if forward.remote { "-R" } else { "-L" };
                        badge(ui, kind);
                        let from = if forward.remote { server.to_string() } else { "localhost".into() };
                        ui.label(
                            egui::RichText::new(format!(
                                "{from}:{} → {}:{}",
                                forward.listen, forward.host, forward.port
                            ))
                            .monospace()
                            .color(theme.text_strong.color32()),
                        )
                        .on_hover_text(&tip);
                        if !forward.note.is_empty() {
                            ui.label(egui::RichText::new(&forward.note).weak());
                        }
                        if running.adhoc {
                            ui.label(egui::RichText::new(t!("ports-adhoc-mark")).weak());
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if running.adhoc
                                && components::icon_button(
                                    ui,
                                    Icon::Trash,
                                    t!("ports-remove", forward = forward_text(forward)),
                                )
                                .clicked()
                            {
                                remove = Some(index);
                            }
                            match running.state {
                                State::Active(_) => {
                                    if ui.add(components::button(t!("ports-stop")).small()).clicked() {
                                        action = Some((index, false));
                                    }
                                }
                                State::Starting(_) => {}
                                _ => {
                                    if ui.add(components::button(t!("ports-start")).small()).clicked() {
                                        action = Some((index, true));
                                    }
                                }
                            }
                            let side = if forward.remote { t!("ports-remote") } else { t!("ports-local") };
                            ui.label(egui::RichText::new(side).weak());
                        });
                    });
                }
                if let Some(prepared) = list_ui {
                    prepared.end(ui);
                }
                let draft = &mut self.draft;
                let fieldset = egui::Frame::NONE
                    .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
                    .corner_radius(style::RADIUS_M)
                    .inner_margin(egui::Margin::symmetric(12, 10));
                fieldset.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = style::SPACE_2;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                        icons::paint(ui.painter(), rect, Icon::Plus, theme.text.color32());
                        let legend =
                            egui::RichText::new(t!("ports-adhoc")).font(style::strong(style::TEXT_BODY));
                        ui.label(legend.color(theme.text_strong.color32()));
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = style::SPACE_1;
                        let kind =
                            if draft.remote { t!("ports-kind-remote") } else { t!("ports-kind-local") };
                        egui::ComboBox::from_id_salt("ports-kind").selected_text(kind).width(112.0).show_ui(
                            ui,
                            |ui| {
                                ui.selectable_value(&mut draft.remote, false, t!("ports-kind-local"));
                                ui.selectable_value(&mut draft.remote, true, t!("ports-kind-remote"));
                            },
                        );
                        let mono = egui::TextStyle::Monospace;
                        components::field(
                            ui,
                            egui::TextEdit::singleline(&mut draft.listen)
                                .hint_text(egui::RichText::new(t!("ports-port")).monospace())
                                .font(mono.clone())
                                .desired_width(64.0),
                            None,
                        );
                        ui.label(egui::RichText::new("→").weak());
                        // The host takes what the port, ":" and "Iniciar" leave.
                        let start = 2.0 * style::BUTTON_PADDING + 60.0;
                        let host_width = ui.available_width() - 76.0 - start - 3.0 * style::SPACE_1 - 8.0;
                        components::field(
                            ui,
                            egui::TextEdit::singleline(&mut draft.host)
                                .font(mono.clone())
                                .desired_width(host_width),
                            None,
                        );
                        ui.label(egui::RichText::new(":").weak());
                        components::field(
                            ui,
                            egui::TextEdit::singleline(&mut draft.port)
                                .hint_text(egui::RichText::new(t!("ports-port")).monospace())
                                .font(mono)
                                .desired_width(64.0),
                            None,
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            add = ui.add(components::primary(t!("ports-start"))).clicked();
                        });
                    });
                    if let Some(error) = &draft.error {
                        ui.label(
                            egui::RichText::new(error)
                                .size(style::TEXT_CAPTION)
                                .color(theme.danger.color32()),
                        );
                    }
                });
                if editable {
                    ui.horizontal(|ui| {
                        components::note(ui, &t!("ports-fixed"));
                        if ui.add(components::ghost(t!("ports-edit")).icon(Icon::Edit).small()).clicked() {
                            click = Some(PortsClick::Edit);
                        }
                    });
                }
            });
        });
        if let Some((index, start)) = action {
            if start {
                self.start(index, ctx);
            } else {
                self.stop(index);
            }
        }
        if let Some(index) = remove {
            self.stop(index);
            self.forwards.remove(index);
        }
        if add {
            self.add_adhoc(ctx);
        }
        if close || response.should_close() || click.is_some() {
            self.open = false;
        }
        click
    }
}

/// A row of the forwards list, `.port-row` of the mockup.
const ROW: f32 = 36.0;

/// `.note-box`: text in a bordered box on `fill`.
fn boxed(ui: &mut egui::Ui, fill: egui::Color32, content: impl FnOnce(&mut egui::Ui)) {
    let theme = theme::current(ui.ctx());
    egui::Frame::NONE
        .fill(fill)
        .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
        .corner_radius(style::RADIUS_M)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}

/// `.badge`: "-L" or "-R" in an outlined tag.
fn badge(ui: &mut egui::Ui, text: &str) {
    let theme = theme::current(ui.ctx());
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        egui::FontId::monospace(style::TEXT_CAPTION),
        theme.text.color32(),
    );
    let size = galley.size() + egui::vec2(8.0, 2.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let stroke = egui::Stroke::new(style::STROKE_THIN, theme.border_strong.color32());
    ui.painter().rect_stroke(rect, style::RADIUS_S, stroke, egui::StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, theme.text.color32());
}

#[cfg(test)]
#[path = "../../trinect-ssh/tests/common/mod.rs"]
pub(crate) mod ssh_server;

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    use super::ssh_server::*;
    use super::*;

    #[test]
    fn a_forward_whose_connection_dropped_starts_again_on_the_new_one() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _guard = runtime.enter();
        let (port, echo) =
            runtime.block_on(async { (start_server("host_a", ALL_METHODS).await, start_echo().await) });
        let dir = TempDir::new("ports-restart");
        let config = trinect_ssh::Config { password: Some(PASSWORD.into()), ..config(port, &dir) };
        let link = Arc::new(Link::new(config, accept_all()));
        let listen = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let forward = Forward {
            remote: false,
            listen,
            host: "127.0.0.1".into(),
            port: echo,
            auto: true,
            note: String::new(),
        };
        let mut ports = runtime.block_on(Ports::connect(Arc::clone(&link), &[forward]));
        assert_eq!(ports.active(), 1);

        runtime.block_on(async {
            let first = link.connection().await.unwrap();
            first.close().await;
            while !first.is_closed() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        let ctx = egui::Context::default();
        ports.poll(&ctx);
        assert_eq!(ports.active(), 0, "a forward that carries nothing is not counted as active");
        let deadline = Instant::now() + Duration::from_secs(10);
        while ports.active() == 0 {
            assert!(Instant::now() < deadline, "the forward did not start again");
            std::thread::sleep(Duration::from_millis(10));
            ports.poll(&ctx);
        }

        runtime.block_on(async {
            let mut socket = TcpStream::connect(("127.0.0.1", listen)).await.unwrap();
            socket.write_all(b"ping").await.unwrap();
            let mut reply = [0u8; 4];
            socket.read_exact(&mut reply).await.unwrap();
            assert_eq!(&reply, b"ping");
        });
    }
}
