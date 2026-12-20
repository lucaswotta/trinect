//! "Executar em várias máquinas": targets, command, review and result, as
//! the mockup's `renderMulti`. Nothing is sent before the review.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{self, Color32, FontId, RichText, Sense, Stroke, vec2};
use tokio::runtime::Handle;
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use trinect_ssh::HostKeyPrompt;

use crate::catalog::{Catalog, Connection};
use crate::components;
use crate::i18n::t;
use crate::icons::{self, Icon};
use crate::multi_run::{self, Failure, MachineRun, Order, Plan, RunState, Runs};
use crate::prefs::{HostKeys, Preferences};
use crate::style;
use crate::target::{Jump, Secrets, Target};

/// What one machine runs after its login: a command or a download.
type Job = std::pin::Pin<Box<dyn std::future::Future<Output = multi_run::Outcome> + Send>>;

const WIDTH: f32 = 760.0;
const LIST_HEIGHT: f32 = 252.0;
const RESULT_HEIGHT: f32 = 300.0;
/// Machines named in the review sentence before "and N more".
const REVIEW_NAMES: usize = 5;
/// Room of the danger warning in step 2, so it does not push the buttons.
const DANGER_ROOM: f32 = 52.0;
/// Seconds the review lets each machine take, up to an hour for an update.
const TIMEOUT_RANGE: std::ops::RangeInclusive<u64> = 5..=3600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Sessions,
    /// Groups of the catalog, each with its subgroups; `""` is the
    /// connections in no group.
    Groups(Vec<String>),
}

/// Height of the list of groups to pick from.
const GROUPS_HEIGHT: f32 = 120.0;

/// An open session: its connection and, when it ended, why.
pub struct OpenSession {
    pub id: String,
    pub ended: Option<String>,
}

pub enum MultiAction {
    Close,
    Notice(String),
}

pub struct MultiWizard {
    step: usize,
    source: Source,
    /// Picked connection ids, in the order they were added.
    picked: Vec<String>,
    command: String,
    /// Downloads `remote` from each machine instead of running `command`.
    fetch: bool,
    remote: String,
    /// Where the files go, in `<group>/<name>`; the system dialog writes
    /// the folder picked here.
    fetch_to: Arc<Mutex<std::path::PathBuf>>,
    order: Order,
    stop_on_fail: bool,
    /// Seconds each machine has to end the command.
    timeout_secs: u64,
    typed: String,
    sudo_password: String,
    no_password: bool,
    runs: Runs,
    /// The connections of the result, for "Repetir nas que falharam".
    ran: Vec<Connection>,
    task: Option<JoinHandle<()>>,
    /// Ends the running batch, leaving the result of each machine.
    stop: Arc<Notify>,
    /// Set when the batch ends early. A host key question waits in a task of
    /// russh that outlives the aborted login, so the question is withdrawn
    /// here; it would otherwise stay on screen for a machine already ended.
    abandoned: watch::Sender<bool>,
    /// Closing while machines run asks first whether to stop them.
    confirm_stop: bool,
    /// The review lists every marked machine, by group.
    show_all: bool,
    /// The groups picked last, kept while the source is the open sessions.
    groups: Vec<String>,
    /// Filters the list of groups by name.
    group_filter: String,
    /// Records the host keys never seen of this run's machines without
    /// asking, as "Aceitar e gravar" does, for this run only.
    trust_new_keys: bool,
}

/// The groups with a connection with SSH, `""` first when a connection is
/// in no group: what "Escolher em" offers.
pub fn ssh_groups(catalog: &Catalog) -> Vec<String> {
    let ungrouped = catalog.connections.iter().any(|c| c.services.ssh && c.folder.is_empty());
    let mut groups: Vec<String> = catalog
        .folders
        .iter()
        .filter(|g| catalog.connections.iter().any(|c| c.services.ssh && in_folder(c, g)))
        .cloned()
        .collect();
    groups.sort();
    if ungrouped {
        groups.insert(0, String::new());
    }
    groups
}

/// The SSH connections of `groups`, each under the first group that holds
/// it, so one in a group and in its subgroup is listed and run once.
fn by_source_group<'a, 'g>(
    catalog: &'a Catalog,
    groups: &'g [String],
) -> Vec<(&'g str, Vec<&'a Connection>)> {
    let mut seen = std::collections::HashSet::new();
    let mut sorted: Vec<&'g String> = groups.iter().collect();
    sorted.sort();
    sorted
        .into_iter()
        .filter_map(|group| {
            let rows: Vec<&Connection> = catalog
                .connections
                .iter()
                .filter(|c| c.services.ssh && in_folder(c, group) && seen.insert(c.id.as_str()))
                .collect();
            (!rows.is_empty()).then_some((group.as_str(), rows))
        })
        .collect()
}

fn in_folder(connection: &Connection, folder: &str) -> bool {
    connection.folder == folder
        || connection.folder.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

impl MultiWizard {
    pub fn new(
        source: Source,
        ids: Option<Vec<String>>,
        catalog: &Catalog,
        sessions: &[OpenSession],
    ) -> Self {
        let mut wizard = Self {
            step: 1,
            source,
            picked: Vec::new(),
            command: String::new(),
            fetch: false,
            remote: String::new(),
            fetch_to: Arc::new(Mutex::new(
                directories::UserDirs::new()
                    .and_then(|dirs| dirs.download_dir().map(std::path::Path::to_path_buf))
                    .unwrap_or_else(|| std::path::PathBuf::from(".")),
            )),
            order: Order::Serial,
            stop_on_fail: true,
            timeout_secs: multi_run::TIMEOUT.as_secs(),
            typed: String::new(),
            sudo_password: String::new(),
            no_password: false,
            runs: Arc::new(Mutex::new(Vec::new())),
            ran: Vec::new(),
            task: None,
            stop: Arc::default(),
            abandoned: watch::Sender::new(false),
            confirm_stop: false,
            show_all: false,
            groups: Vec::new(),
            group_filter: String::new(),
            trust_new_keys: false,
        };
        if let Source::Groups(groups) = &wizard.source {
            wizard.groups = groups.clone();
        }
        let ids = ids.unwrap_or_else(|| wizard.source_ids(catalog, sessions, false));
        wizard.picked = ids.into_iter().filter(|id| ended(sessions, id).is_none()).collect();
        wizard
    }

    /// Connections with SSH of the source; `all` keeps the ended sessions.
    fn source_ids(&self, catalog: &Catalog, sessions: &[OpenSession], all: bool) -> Vec<String> {
        let ssh = |id: &str| catalog.connections.iter().any(|c| c.id == id && c.services.ssh);
        match &self.source {
            Source::Sessions => {
                let mut ids: Vec<String> = Vec::new();
                for session in sessions {
                    if ssh(&session.id) && (all || session.ended.is_none()) && !ids.contains(&session.id) {
                        ids.push(session.id.clone());
                    }
                }
                ids
            }
            Source::Groups(groups) => by_source_group(catalog, groups)
                .into_iter()
                .flat_map(|(_, rows)| rows)
                .map(|c| c.id.clone())
                .collect(),
        }
    }

    fn targets<'a>(&self, catalog: &'a Catalog) -> Vec<&'a Connection> {
        self.picked
            .iter()
            .filter_map(|id| catalog.connections.iter().find(|c| &c.id == id && c.services.ssh))
            .collect()
    }

    fn busy(&self) -> bool {
        self.runs.lock().expect("runs lock poisoned").iter().any(MachineRun::busy)
    }

    fn blocked(&self, catalog: &Catalog) -> bool {
        if self.fetch {
            return false;
        }
        let count = self.targets(catalog).len();
        (!multi_run::danger_words(&self.command).is_empty() && self.typed != count.to_string())
            || (multi_run::has_sudo(&self.command) && !self.no_password && self.sudo_password.is_empty())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        catalog: &Catalog,
        sessions: &[OpenSession],
        prefs: &Preferences,
        runtime: &Handle,
        prompt: &HostKeyPrompt,
    ) -> Option<MultiAction> {
        let mut action = None;
        let modal = components::dialog(ctx, egui::Id::unique("multi-run"), WIDTH, |ui| {
            if components::dialog_header(ui, Icon::Many, &t!("multi-title"), None, true) {
                action = Some(MultiAction::Close);
            }
            // The steps scroll inside the window, so the buttons below stay
            // in reach with hundreds of machines or a low window.
            let header = ui.cursor().min.y - ui.min_rect().top();
            let room = ctx.content_rect().height() * components::DIALOG_MAX_HEIGHT
                - header
                - components::DIALOG_FOOTER_HEIGHT;
            egui::ScrollArea::vertical()
                .id_salt("multi-steps")
                .max_height(room.max(0.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    components::dialog_body(ui, |ui| {
                        stepper(ui, self.step);
                        match self.step {
                            1 => self.targets_ui(ui, catalog, sessions),
                            2 => self.command_ui(ui, catalog, runtime),
                            3 => self.review_ui(ui, catalog, prefs),
                            _ => {
                                if let Some(notice) = self.result_ui(ui, prefs, runtime, prompt) {
                                    action = Some(notice);
                                }
                            }
                        }
                    })
                });
            let count = self.targets(catalog).len();
            let danger = !self.fetch && !multi_run::danger_words(&self.command).is_empty();
            let mut go = None;
            let mut cancel = false;
            let mut close = false;
            let running = self.busy();
            self.confirm_stop &= running;
            let mut keep_running = false;
            let mut stop = false;
            let confirm_stop = self.confirm_stop;
            components::dialog_footer(
                ui,
                |ui| {
                    if confirm_stop {
                        let count =
                            self.runs.lock().expect("runs lock poisoned").iter().filter(|r| r.busy()).count();
                        ui.label(RichText::new(t!("multi-stop-question", count = count)).strong());
                    } else {
                        cancel = self.step < 4 && ui.add(components::button(t!("app-cancel"))).clicked();
                    }
                },
                |ui| {
                    if confirm_stop {
                        keep_running = ui.add(components::button(t!("multi-keep-running"))).clicked();
                        stop = ui.add(components::danger(t!("multi-stop"))).clicked();
                        return;
                    }
                    if (2..4).contains(&self.step) && ui.add(components::button(t!("multi-back"))).clicked() {
                        go = Some(self.step - 1);
                    }
                    match self.step {
                        1 => {
                            let next = components::primary(t!("multi-next-command"));
                            if ui.add_enabled(count > 0, next).clicked() {
                                go = Some(2);
                            }
                        }
                        2 => {
                            let next = components::primary(t!("multi-next-review"));
                            if ui.add_enabled(!self.asked().trim().is_empty(), next).clicked() {
                                go = Some(3);
                            }
                        }
                        3 => {
                            let label = if self.fetch {
                                t!("multi-fetch-run", count = count)
                            } else {
                                t!("multi-run", count = count)
                            };
                            let run =
                                if danger { components::danger(label) } else { components::primary(label) };
                            if ui.add_enabled(!self.blocked(catalog), run).clicked() {
                                go = Some(4);
                            }
                        }
                        _ => {
                            if ui
                                .add_enabled(!running, components::button(t!("multi-other-command")))
                                .clicked()
                            {
                                go = Some(2);
                            }
                            close |= ui.add(components::primary(t!("app-close"))).clicked();
                        }
                    }
                },
            );
            if cancel || close {
                action = Some(MultiAction::Close);
            }
            if keep_running {
                self.confirm_stop = false;
            }
            if stop {
                self.confirm_stop = false;
                self.stop.notify_one();
                self.abandoned.send_replace(true);
            }
            match go {
                Some(4) => {
                    self.ran = self.targets(catalog).into_iter().cloned().collect();
                    let all = (0..self.ran.len()).collect();
                    self.start(all, ctx, catalog, prefs, runtime, prompt);
                }
                Some(2) if self.step == 4 => {
                    self.runs.lock().expect("runs lock poisoned").clear();
                    self.typed.clear();
                    self.step = 2;
                }
                Some(step) => self.step = step,
                None => {}
            }
        });
        if modal.should_close() && action.is_none() {
            action = Some(MultiAction::Close);
        }
        // The batch would end with the window and lose what each machine
        // did, while a command already sent may go on in its machine.
        if matches!(action, Some(MultiAction::Close)) && self.busy() {
            self.confirm_stop = true;
            action = None;
        }
        if matches!(action, Some(MultiAction::Close))
            && let Some(task) = self.task.take()
        {
            task.abort();
            self.abandoned.send_replace(true);
        }
        action
    }

    fn start(
        &mut self,
        picked: Vec<usize>,
        ctx: &egui::Context,
        catalog: &Catalog,
        prefs: &Preferences,
        runtime: &Handle,
        prompt: &HostKeyPrompt,
    ) {
        {
            let mut runs = self.runs.lock().expect("runs lock poisoned");
            if runs.len() != self.ran.len() {
                *runs = self.ran.iter().map(|c| MachineRun::new(&c.id, &c.name, &c.host)).collect();
            }
            for &index in &picked {
                runs[index].reset();
            }
        }
        self.step = 4;
        let sudo = (!self.fetch && multi_run::has_sudo(&self.command) && !self.no_password)
            .then(|| self.sudo_password.clone())
            .filter(|password| !password.is_empty());
        let machines: Vec<(Connection, Option<Jump>)> =
            self.ran.iter().map(|c| (c.clone(), Jump::resolve(&c.ssh.jump, &catalog.connections))).collect();
        let machines = Arc::new(machines);
        self.abandoned = watch::Sender::new(false);
        let prompt = withdrawn_on(prompt.clone(), self.abandoned.subscribe());
        let (command, mut prefs) = (self.asked().trim().to_string(), prefs.clone());
        let trust_new_keys = self.trust_new_keys;
        if trust_new_keys {
            prefs.host_keys = HostKeys::AcceptNew;
        }
        let fetch_to = self.fetch.then(|| self.fetch_to.lock().expect("fetch folder lock poisoned").clone());
        let login = move |index: usize, output| {
            let (mut connection, mut jump) = machines[index].clone();
            // The choice of this run goes over that of the groups too; a
            // changed key is still refused.
            if trust_new_keys {
                connection.group_host_keys = None;
                if let Some(jump) = jump.as_mut() {
                    jump.host_keys = None;
                }
            }
            // Each machine gets its own `{host}`, `{nome}` and tags, in a
            // command or in the path of a download.
            let command =
                crate::terminal::vars::expand(&command, &crate::terminal::vars::Vars::of(&connection));
            let (prefs, prompt, sudo) = (prefs.clone(), prompt.clone(), sudo.clone());
            let folder = fetch_to
                .as_ref()
                .map(|base| multi_run::machine_folder(base, &connection.folder, &connection.name));
            async move {
                let (target, vault_error) = tokio::task::spawn_blocking(move || {
                    let (secrets, vault_error) = Secrets::load(&connection.id, &connection.inherited_vaults);
                    Target::from_connection(&connection, &prefs, secrets, jump)
                        .map(|target| (target, vault_error))
                })
                .await
                .map_err(|error| error.to_string())??;
                let config = target.ssh.ok_or_else(|| t!("multi-no-ssh-login"))?;
                let job = match folder {
                    Some(folder) => multi_run::fetch(&config, prompt, command, folder)
                        .await
                        .map(|job| Box::pin(job) as Job),
                    None => multi_run::login(&config, prompt, command, sudo, output)
                        .await
                        .map(|job| Box::pin(job) as Job),
                };
                job.map_err(|error| with_vault_error(error, vault_error.as_deref()))
            }
        };
        let plan = Plan {
            order: self.order,
            stop_on_fail: self.stop_on_fail && self.order == Order::Serial,
            limit: multi_run::MAX_PARALLEL,
            timeout: if self.fetch {
                multi_run::FETCH_TIMEOUT
            } else {
                Duration::from_secs(self.timeout_secs)
            },
        };
        let repaint = ctx.clone();
        let runs = self.runs.clone();
        self.stop = Arc::default();
        let batch = multi_run::run_batch(runs, picked, plan, self.stop.clone(), login, move || {
            repaint.request_repaint()
        });
        self.task = Some(runtime.spawn(batch));
    }

    fn targets_ui(&mut self, ui: &mut egui::Ui, catalog: &Catalog, sessions: &[OpenSession]) {
        let theme = crate::theme::current(ui.ctx());
        let groups = ssh_groups(catalog);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(t!("multi-pick-in"));
            let options = [(None, t!("multi-source-sessions")), (None, t!("multi-source-groups"))];
            let chosen = usize::from(matches!(self.source, Source::Groups(_)));
            if let Some(index) = components::segmented(ui, &options, chosen, &t!("multi-pick-in")) {
                self.source = match index {
                    0 => Source::Sessions,
                    _ => Source::Groups(self.groups.clone()),
                };
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(components::button(t!("multi-none")).small()).clicked() {
                    self.picked.clear();
                }
                let all = match self.source {
                    Source::Sessions => t!("multi-all-open"),
                    Source::Groups(_) => t!("multi-all-groups"),
                };
                if ui.add(components::button(all).small()).clicked() {
                    for id in self.source_ids(catalog, sessions, false) {
                        if !self.picked.contains(&id) {
                            self.picked.push(id);
                        }
                    }
                }
            });
        });
        if matches!(self.source, Source::Groups(_)) {
            self.groups_ui(ui, catalog, &groups);
            self.source = Source::Groups(self.groups.clone());
        }
        let ids = self.source_ids(catalog, sessions, true);
        if ids.is_empty() {
            ui.add_sized(
                [ui.available_width(), 48.0],
                egui::Label::new(RichText::new(t!("multi-no-ssh")).weak()),
            );
        } else {
            let sections: Vec<(Option<String>, Vec<&Connection>)> = match &self.source {
                Source::Sessions => {
                    let rows = ids.iter().filter_map(|id| catalog.connections.iter().find(|c| &c.id == id));
                    vec![(None, rows.collect())]
                }
                Source::Groups(groups) => by_source_group(catalog, groups)
                    .into_iter()
                    .map(|(folder, rows)| {
                        let label = if folder.is_empty() {
                            t!("catalog-ungrouped")
                        } else {
                            catalog.folder_label(folder)
                        };
                        (Some(format!("{label} ({})", rows.len())), rows)
                    })
                    .collect(),
            };
            bordered(ui, |ui| {
                egui::ScrollArea::vertical().max_height(LIST_HEIGHT).auto_shrink([false, true]).show(
                    ui,
                    |ui| {
                        let mut first = true;
                        for (heading, rows) in &sections {
                            if let Some(heading) = heading {
                                if !first {
                                    separator(ui);
                                }
                                egui::Frame::NONE
                                    .inner_margin(egui::Margin::symmetric(
                                        style::SPACE_3 as i8,
                                        style::SPACE_1 as i8,
                                    ))
                                    .show(ui, |ui| {
                                        let text =
                                            RichText::new(heading).font(style::strong(style::TEXT_CAPTION));
                                        ui.label(text.color(theme.text.color32()));
                                    });
                                first = false;
                            }
                            for connection in rows {
                                let why = match self.source {
                                    Source::Sessions => ended(sessions, &connection.id),
                                    Source::Groups(_) => None,
                                };
                                if !first {
                                    separator(ui);
                                }
                                first = false;
                                self.target_row(ui, connection, why, &theme);
                            }
                        }
                    },
                );
            });
        }
        let outside = self.picked.iter().filter(|id| !ids.contains(id)).count();
        let mut note = t!("multi-picked", count = self.picked.len());
        if outside > 0 {
            note.push_str(&t!("multi-picked-outside", count = outside));
        }
        note.push_str(&t!("multi-only-ssh"));
        components::note(ui, &note);
    }

    /// The groups to pick from, filtered by name, with a count of their
    /// connections with SSH.
    fn groups_ui(&mut self, ui: &mut egui::Ui, catalog: &Catalog, groups: &[String]) {
        let label = |group: &String| {
            if group.is_empty() { t!("catalog-ungrouped") } else { catalog.folder_label(group) }
        };
        let filter = self.group_filter.trim().to_lowercase();
        let shown: Vec<&String> =
            groups.iter().filter(|group| label(group).to_lowercase().contains(&filter)).collect();
        bordered(ui, |ui| {
            egui::Frame::NONE.inner_margin(egui::Margin::same(style::SPACE_2 as i8)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = style::SPACE_2;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = style::SPACE_2;
                    let edit = egui::TextEdit::singleline(&mut self.group_filter)
                        .hint_text(t!("multi-groups-filter"))
                        .desired_width(220.0);
                    components::field(ui, edit, None);
                    let every = shown.iter().all(|group| self.groups.contains(group));
                    let toggle = if every { t!("multi-groups-none") } else { t!("multi-groups-all") };
                    if ui.add_enabled(!shown.is_empty(), components::button(toggle).small()).clicked() {
                        for group in &shown {
                            let marked = self.groups.contains(group);
                            if every && marked {
                                self.groups.retain(|g| g != *group);
                            } else if !every && !marked {
                                self.groups.push((*group).clone());
                            }
                        }
                    }
                    let marked = t!("multi-groups-marked", count = self.groups.len());
                    ui.label(RichText::new(marked).size(style::TEXT_CAPTION).weak());
                });
                egui::ScrollArea::vertical()
                    .id_salt("multi-groups")
                    .max_height(GROUPS_HEIGHT)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for group in &shown {
                                let count = catalog
                                    .connections
                                    .iter()
                                    .filter(|c| c.services.ssh && in_folder(c, group))
                                    .count();
                                let mut on = self.groups.contains(group);
                                let text = format!("{} ({count})", label(group));
                                if ui.checkbox(&mut on, text).changed() {
                                    if on {
                                        self.groups.push((*group).clone());
                                    } else {
                                        self.groups.retain(|g| g != *group);
                                    }
                                }
                            }
                        });
                    });
            });
        });
    }

    fn target_row(
        &mut self,
        ui: &mut egui::Ui,
        c: &Connection,
        why: Option<&str>,
        theme: &crate::theme::AppTheme,
    ) {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), style::ROW_HEIGHT), Sense::click());
        if response.hovered() && why.is_none() {
            ui.painter().rect_filled(rect, 0.0, theme.hover.color32());
        }
        let inner = rect.shrink2(vec2(style::SPACE_3, 0.0));
        let mut row = ui.new_child(
            egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        row.spacing_mut().item_spacing.x = style::SPACE_2;
        let mut on = why.is_none() && self.picked.contains(&c.id);
        let column = (inner.width() - 24.0 - 96.0 - 3.0 * style::SPACE_2) / 2.0;
        let toggled = row.add_enabled(why.is_none(), egui::Checkbox::without_text(&mut on)).changed()
            || (response.clicked() && why.is_none() && {
                on = !on;
                true
            });
        let cell = |ui: &mut egui::Ui, width: f32, text: RichText| {
            let (rect, _) = ui.allocate_exact_size(vec2(width, style::ROW_HEIGHT), Sense::hover());
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
            child.add(egui::Label::new(text).truncate());
        };
        let size = style::TEXT_CAPTION;
        let name =
            RichText::new(&c.name).font(style::strong(style::TEXT_BODY)).color(theme.text_strong.color32());
        cell(&mut row, column, name);
        cell(&mut row, column, RichText::new(&c.host).font(FontId::monospace(size)).weak());
        let user = if c.ssh.user.is_empty() { "root" } else { c.ssh.user.as_str() };
        match why {
            Some(why) => cell(&mut row, 96.0, RichText::new(why).size(size).color(theme.danger.color32())),
            None => cell(&mut row, 96.0, RichText::new(user).font(FontId::monospace(size))),
        }
        if let Some(why) = why {
            response.on_hover_text(t!("multi-ended-hint", reason = why));
        }
        if toggled {
            if on {
                self.picked.push(c.id.clone());
            } else {
                self.picked.retain(|id| id != &c.id);
            }
        }
    }

    /// The command, or the path of the files to download.
    fn asked(&self) -> &str {
        if self.fetch { &self.remote } else { &self.command }
    }

    fn command_ui(&mut self, ui: &mut egui::Ui, catalog: &Catalog, runtime: &Handle) {
        let options = [(None, t!("multi-kind-command")), (None, t!("multi-kind-fetch"))];
        if let Some(index) = components::segmented(ui, &options, usize::from(self.fetch), &t!("multi-kind")) {
            self.fetch = index == 1;
        }
        if self.fetch {
            return self.fetch_ui(ui, runtime);
        }
        let theme = crate::theme::current(ui.ctx());
        components::note(ui, &t!("multi-channel-note"));
        let words = multi_run::danger_words(&self.command);
        let edit = egui::TextEdit::multiline(&mut self.command)
            .font(egui::TextStyle::Monospace)
            .desired_width(f32::INFINITY)
            .hint_text(RichText::new(t!("multi-placeholder")).monospace());
        let response = command_field(ui, edit);
        if !words.is_empty() {
            ui.painter().rect_stroke(
                response.rect,
                style::RADIUS_M,
                Stroke::new(style::STROKE_THIN, theme.danger.color32()),
                egui::StrokeKind::Inside,
            );
        }
        if ui.memory(|m| m.focused().is_none()) {
            response.request_focus();
        }
        ui.allocate_ui(vec2(ui.available_width(), DANGER_ROOM), |ui| {
            ui.set_min_height(DANGER_ROOM);
            if words.is_empty() {
                components::note(ui, &t!("multi-danger-note"));
            } else {
                danger_note(ui, &words, &t!("multi-danger-step2"));
            }
        });
        let folders: Vec<String> = self.targets(catalog).iter().map(|c| c.folder.clone()).collect();
        let saved: Vec<_> = catalog
            .commands
            .iter()
            .filter(|x| !x.is_blank() && folders.iter().all(|f| x.applies_to(f)))
            .collect();
        if !saved.is_empty() {
            ui.label(RichText::new(t!("multi-saved")).size(style::TEXT_CAPTION).weak());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for x in saved {
                    let mut chip = components::button(&x.name).small();
                    if x.needs_confirm() {
                        chip = chip.icon(Icon::Alert);
                    }
                    if ui.add(chip).on_hover_text(&x.command).clicked() {
                        self.command = x.command.clone();
                    }
                }
            });
        }
    }

    fn fetch_ui(&mut self, ui: &mut egui::Ui, runtime: &Handle) {
        components::note(ui, &t!("multi-fetch-note"));
        let edit = egui::TextEdit::singleline(&mut self.remote)
            .font(egui::TextStyle::Monospace)
            .desired_width(f32::INFINITY)
            .hint_text(RichText::new(t!("multi-fetch-placeholder")).monospace());
        let response = components::field(ui, edit, None);
        if ui.memory(|m| m.focused().is_none()) {
            response.request_focus();
        }
        let folder = self.fetch_to.lock().expect("fetch folder lock poisoned").clone();
        ui.horizontal(|ui| {
            ui.label(t!("multi-fetch-to"));
            ui.label(RichText::new(folder.display().to_string()).monospace());
            if ui.add(components::button(t!("multi-fetch-pick")).small()).clicked() {
                let (chosen, repaint) = (Arc::clone(&self.fetch_to), ui.ctx().clone());
                let dialog =
                    rfd::AsyncFileDialog::new().set_title(t!("multi-fetch-to")).set_directory(&folder);
                runtime.spawn(async move {
                    if let Some(picked) = dialog.pick_folder().await {
                        *chosen.lock().expect("fetch folder lock poisoned") = picked.path().to_path_buf();
                        repaint.request_repaint();
                    }
                });
            }
        });
        components::note(ui, &t!("multi-fetch-layout"));
    }

    fn review_ui(&mut self, ui: &mut egui::Ui, catalog: &Catalog, prefs: &Preferences) {
        let theme = crate::theme::current(ui.ctx());
        let targets = self.targets(catalog);
        let count = targets.len();
        let users = users(&targets);
        let mut job = egui::text::LayoutJob::default();
        let plain = egui::TextFormat::simple(FontId::proportional(style::TEXT_BODY), theme.text.color32());
        let code = egui::TextFormat {
            background: theme.background.color32(),
            ..egui::TextFormat::simple(FontId::monospace(style::TEXT_CAPTION), theme.text_strong.color32())
        };
        let strong = egui::TextFormat::simple(style::strong(style::TEXT_BODY), theme.text_strong.color32());
        if self.fetch {
            job.append(&t!("multi-review-fetch"), 0.0, plain.clone());
        } else {
            job.append(&t!("multi-review-run"), 0.0, plain.clone());
        }
        job.append(self.asked().trim(), 0.0, code.clone());
        job.append(&t!("multi-review-as"), 0.0, plain.clone());
        job.append(&users, 0.0, code);
        job.append(&t!("multi-review-on"), 0.0, plain.clone());
        job.append(&t!("multi-machines", count = count), 0.0, strong);
        let names: Vec<&str> = targets.iter().map(|c| c.name.as_str()).collect();
        job.append(&format!(": {}.", names_summary(&names)), 0.0, plain);
        job.wrap.max_width = ui.available_width();
        ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Wrap));
        if count > REVIEW_NAMES {
            let label = if self.show_all { t!("multi-review-hide-all") } else { t!("multi-review-show-all") };
            if ui.add(components::button(label).small().on(self.show_all)).clicked() {
                self.show_all = !self.show_all;
            }
            if self.show_all {
                bordered(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("multi-review-all")
                        .max_height(LIST_HEIGHT)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            egui::Frame::NONE.inner_margin(egui::Margin::same(style::SPACE_3 as i8)).show(
                                ui,
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = style::SPACE_2;
                                    for (folder, names) in by_group(&targets) {
                                        let group = if folder.is_empty() {
                                            t!("catalog-ungrouped")
                                        } else {
                                            catalog.folder_label(folder)
                                        };
                                        let heading = format!("{group} ({})", names.len());
                                        ui.label(
                                            RichText::new(heading).font(style::strong(style::TEXT_BODY)),
                                        );
                                        ui.add(
                                            egui::Label::new(names.join(", "))
                                                .wrap_mode(egui::TextWrapMode::Wrap),
                                        );
                                    }
                                },
                            );
                        });
                });
            }
        }
        if self.fetch {
            let folder = self.fetch_to.lock().expect("fetch folder lock poisoned").display().to_string();
            components::note(ui, &t!("multi-review-fetch-to", folder = folder));
        }
        let danger = if self.fetch { Vec::new() } else { multi_run::danger_words(&self.command) };
        egui::Grid::new("multi-review")
            .num_columns(2)
            .spacing([style::SPACE_4, style::SPACE_2])
            .min_col_width(LABEL_WIDTH - style::SPACE_4)
            .show(ui, |ui| {
                ui.label(t!("multi-order"));
                let options = [(None, t!("multi-serial")), (None, t!("multi-parallel"))];
                let chosen = usize::from(self.order == Order::Parallel);
                if let Some(index) = components::segmented(ui, &options, chosen, &t!("multi-order")) {
                    self.order = if index == 0 { Order::Serial } else { Order::Parallel };
                }
                ui.end_row();
                ui.label("");
                ui.add_enabled(
                    self.order == Order::Serial,
                    egui::Checkbox::new(&mut self.stop_on_fail, t!("multi-stop-on-fail")),
                );
                ui.end_row();
                ui.label("");
                let hint = match self.order {
                    Order::Serial => t!("multi-serial-hint"),
                    Order::Parallel => t!("multi-parallel-hint", max = multi_run::MAX_PARALLEL),
                };
                components::note(ui, &hint);
                ui.end_row();
                // Only where some machine would still ask: with "Aceitar e
                // gravar" in force the box would change nothing.
                if asks_host_keys(&targets, prefs) {
                    ui.label("");
                    ui.checkbox(&mut self.trust_new_keys, t!("multi-trust-new-keys"));
                    ui.end_row();
                    ui.label("");
                    components::note(ui, &t!("multi-trust-new-keys-hint"));
                    ui.end_row();
                }
                // A download has its own, longer limit: a log of the day
                // can take minutes on a slow link.
                if !self.fetch {
                    ui.label(t!("multi-timeout"));
                    ui.add(egui::DragValue::new(&mut self.timeout_secs).range(TIMEOUT_RANGE).suffix(" s"));
                    ui.end_row();
                }
            });
        if !danger.is_empty() {
            danger_note(ui, &danger, &t!("multi-danger-review"));
            egui::Grid::new("multi-confirm")
                .num_columns(2)
                .spacing([style::SPACE_4, style::SPACE_2])
                .min_col_width(LABEL_WIDTH - style::SPACE_4)
                .show(ui, |ui| {
                    ui.label(t!("multi-confirm"));
                    let edit = egui::TextEdit::singleline(&mut self.typed)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(120.0)
                        .hint_text(t!("multi-type-count", count = count));
                    let response = components::field(ui, edit, None);
                    if ui.memory(|m| m.focused().is_none()) {
                        response.request_focus();
                    }
                    ui.end_row();
                    ui.label("");
                    components::note(ui, &t!("multi-type-hint", count = count));
                    ui.end_row();
                });
            self.typed = self.typed.trim().to_string();
        }
        if !self.fetch && multi_run::has_sudo(&self.command) {
            bordered(ui, |ui| {
                egui::Frame::NONE.inner_margin(egui::Margin::same(style::SPACE_3 as i8)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = style::SPACE_2;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                        icons::paint(ui.painter(), rect, Icon::Key, theme.text.color32());
                        let legend =
                            RichText::new(t!("multi-sudo-legend")).font(style::strong(style::TEXT_BODY));
                        ui.label(legend.color(theme.text_strong.color32()));
                    });
                    egui::Grid::new("multi-sudo")
                        .num_columns(2)
                        .spacing([style::SPACE_4, style::SPACE_2])
                        .min_col_width(LABEL_WIDTH - style::SPACE_4 - style::SPACE_3)
                        .show(ui, |ui| {
                            ui.label(t!("multi-sudo-password"));
                            let edit = egui::TextEdit::singleline(&mut self.sudo_password)
                                .password(true)
                                .desired_width(f32::INFINITY);
                            ui.add_enabled_ui(!self.no_password, |ui| components::field(ui, edit, None));
                            ui.end_row();
                            ui.label("");
                            ui.checkbox(&mut self.no_password, t!("multi-nopasswd"));
                            ui.end_row();
                            ui.label("");
                            components::note(ui, &t!("multi-sudo-hint", users = users.as_str()));
                            ui.end_row();
                        });
                });
            });
        }
    }

    fn result_ui(
        &mut self,
        ui: &mut egui::Ui,
        prefs: &Preferences,
        runtime: &Handle,
        prompt: &HostKeyPrompt,
    ) -> Option<MultiAction> {
        let theme = crate::theme::current(ui.ctx());
        let mode = match self.order {
            Order::Serial => t!("multi-mode-serial"),
            Order::Parallel => t!("multi-mode-parallel"),
        };
        let mut job = egui::text::LayoutJob::default();
        let code = egui::TextFormat {
            background: theme.background.color32(),
            ..egui::TextFormat::simple(FontId::monospace(style::TEXT_CAPTION), theme.text_strong.color32())
        };
        job.append(self.asked().trim(), 0.0, code);
        let caption =
            egui::TextFormat::simple(FontId::proportional(style::TEXT_CAPTION), theme.text.color32());
        job.append(&format!(" · {mode}"), 0.0, caption);
        ui.label(job);
        let comma = crate::i18n::locale() == crate::i18n::Locale::PtBr;
        let mut runs = self.runs.lock().expect("runs lock poisoned").clone();
        bordered(ui, |ui| {
            egui::ScrollArea::vertical().max_height(RESULT_HEIGHT).auto_shrink([false, true]).show(
                ui,
                |ui| {
                    for (index, run) in runs.iter_mut().enumerate() {
                        if index > 0 {
                            separator(ui);
                        }
                        if result_row(ui, run, comma, &theme) {
                            self.runs.lock().expect("runs lock poisoned")[index].open = !run.open;
                        }
                    }
                },
            );
        });
        let count = |f: &dyn Fn(&MachineRun) -> bool| runs.iter().filter(|r| f(r)).count();
        let busy = count(&MachineRun::busy);
        let ok = count(&|r| r.state == RunState::Ok);
        let failed = count(&MachineRun::failed);
        let skipped = count(&|r| r.state == RunState::Skipped);
        let mut action = None;
        let mut retry = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let status = if busy > 0 {
                t!("multi-progress", done = ok + failed, total = runs.len())
            } else {
                let mut text = t!("multi-summary", ok = ok, failed = failed);
                if skipped > 0 {
                    text.push_str(&t!("multi-summary-skipped", count = skipped));
                }
                text.push('.');
                text
            };
            ui.add(egui::Label::new(RichText::new(status).size(style::TEXT_CAPTION).weak()).truncate());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let copy = components::button(t!("multi-copy-report")).icon(Icon::Copy).small();
                if ui.add_enabled(busy == 0, copy).clicked() {
                    ui.ctx().copy_text(report(&runs, comma));
                    action = Some(MultiAction::Notice(t!("multi-report-copied")));
                }
                let again = components::button(t!("multi-retry")).icon(Icon::Refresh).small();
                retry = ui.add_enabled(busy == 0 && failed + skipped > 0, again).clicked();
            });
        });
        if retry {
            let again: Vec<usize> = runs
                .iter()
                .enumerate()
                .filter(|(_, r)| r.failed() || r.state == RunState::Skipped)
                .map(|(i, _)| i)
                .collect();
            let ctx = ui.ctx().clone();
            let catalog = Catalog { connections: self.ran.clone(), ..Catalog::default() };
            self.start(again, &ctx, &catalog, prefs, runtime, prompt);
        }
        action
    }
}

/// A login refused may come from a password the vault did not give: the
/// vault error goes with it, as when a session opens.
fn with_vault_error(error: String, vault_error: Option<&str>) -> String {
    match vault_error {
        Some(vault) => t!("multi-error-with-vault", error = error, vault = vault),
        None => error,
    }
}

/// `prompt`, answered "no" once `abandoned` is set. The question's own
/// answer is then dropped, which takes it off the queue of the window.
fn withdrawn_on(prompt: HostKeyPrompt, abandoned: watch::Receiver<bool>) -> HostKeyPrompt {
    Arc::new(move |question| {
        let (answer, mut abandoned) = (prompt(question), abandoned.clone());
        Box::pin(async move {
            tokio::select! {
                trust = answer => trust,
                _ = abandoned.wait_for(|set| *set) => false,
            }
        })
    })
}

fn ended<'a>(sessions: &'a [OpenSession], id: &str) -> Option<&'a str> {
    let mut of_id = sessions.iter().filter(|s| s.id == id).peekable();
    of_id.peek()?;
    let mut reason = None;
    for session in of_id {
        reason = Some(session.ended.as_deref()?);
    }
    reason
}

/// The review sentence names a few machines and counts the rest, so it
/// stays short with hundreds of them.
fn names_summary(names: &[&str]) -> String {
    match names.len().checked_sub(REVIEW_NAMES) {
        Some(more) if more > 0 => {
            t!("multi-review-names-more", names = names[..REVIEW_NAMES].join(", "), count = more)
        }
        _ => names.join(", "),
    }
}

/// The marked machines by group, the groups in the order they first come.
fn by_group<'a>(targets: &[&'a Connection]) -> Vec<(&'a str, Vec<&'a str>)> {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for connection in targets {
        match groups.iter_mut().find(|(folder, _)| *folder == connection.folder) {
            Some((_, names)) => names.push(&connection.name),
            None => groups.push((&connection.folder, vec![&connection.name])),
        }
    }
    groups
}

/// Whether a machine of the run would ask about a host key never seen,
/// under the preference and the "Chave de host nova" of its group.
fn asks_host_keys(targets: &[&Connection], prefs: &Preferences) -> bool {
    targets.iter().any(|c| !HostKeys::accept_new(prefs.host_keys, c.group_host_keys))
}

/// "root", or "root (2), ops (1)" when the logins differ.
fn users(targets: &[&Connection]) -> String {
    let mut by: Vec<(String, usize)> = Vec::new();
    for c in targets {
        let user = if c.ssh.user.is_empty() { "root".to_string() } else { c.ssh.user.clone() };
        match by.iter_mut().find(|(u, _)| *u == user) {
            Some((_, n)) => *n += 1,
            None => by.push((user, 1)),
        }
    }
    if by.len() == 1 {
        return by.remove(0).0;
    }
    by.iter().map(|(u, n)| format!("{u} ({n})")).collect::<Vec<_>>().join(", ")
}

fn state_label(run: &MachineRun) -> String {
    match &run.state {
        RunState::Waiting => t!("multi-waiting"),
        RunState::Connecting => t!("multi-connecting"),
        RunState::Running => t!("multi-running"),
        RunState::Ok => t!("multi-ok"),
        RunState::Failed(Failure::Exit(Some(code))) => t!("multi-failed-code", code = code.to_string()),
        RunState::Failed(Failure::Exit(None)) => t!("multi-failed-nocode"),
        RunState::Failed(Failure::Connect) => t!("multi-failed-code", code = "255"),
        RunState::Failed(Failure::Timeout) => t!("multi-failed-timeout"),
        RunState::Failed(Failure::Interrupted) => t!("multi-interrupted"),
        RunState::Skipped => t!("multi-skipped"),
    }
}

fn cut_note(run: &MachineRun) -> Option<String> {
    (run.cut > 0).then(|| t!("multi-output-cut", kb = run.cut.div_ceil(1024)))
}

/// One line per machine with its result, time and output.
fn report(runs: &[MachineRun], comma: bool) -> String {
    runs.iter()
        .map(|r| {
            let lines = r.output.lines().map(str::trim_end).filter(|l| !l.is_empty());
            let output =
                cut_note(r).into_iter().chain(lines.map(str::to_string)).collect::<Vec<_>>().join(" | ");
            let time = multi_run::seconds(r.elapsed, comma);
            format!("{}\t{}\t{}\t{time}\t{output}", r.name, r.host, state_label(r))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `label` from the left of a column `width` wide. `add_sized` would centre
/// a text shorter than the column, leaving a gap after the state icon.
fn left_cell(row: &mut egui::Ui, width: f32, label: egui::Label) {
    let (rect, _) = row.allocate_exact_size(vec2(width, style::CONTROL_HEIGHT), Sense::hover());
    let mut cell = row.new_child(
        egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    cell.add(label);
}

/// `.res-row`: icon, name and host, state, time and the output toggle.
/// Returns whether the toggle was clicked.
fn result_row(ui: &mut egui::Ui, run: &MachineRun, comma: bool, theme: &crate::theme::AppTheme) -> bool {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, style::CONTROL_HEIGHT), Sense::hover());
    let inner = rect.shrink2(vec2(style::SPACE_3, 0.0));
    let mut row = ui.new_child(
        egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    row.spacing_mut().item_spacing.x = style::SPACE_2;
    let (icon_rect, _) = row.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
    let center = icon_rect.center();
    match run.state {
        RunState::Ok => icons::paint(row.painter(), icon_rect.shrink(2.0), Icon::Check, theme.ok.color32()),
        RunState::Failed(_) => {
            icons::paint(row.painter(), icon_rect.shrink(2.0), Icon::X, theme.danger.color32())
        }
        RunState::Running => {
            row.painter().circle_filled(center, 4.0, theme.warn.color32());
        }
        _ => {
            row.painter().circle_filled(center, 4.0, theme.text_weak.color32().gamma_multiply(0.5));
        }
    }
    let fixed = 120.0 + 56.0 + 24.0 + 3.0 * style::SPACE_2;
    let name_width = (inner.width() - 16.0 - style::SPACE_2 - fixed).max(40.0);
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &run.name,
        0.0,
        egui::TextFormat::simple(style::strong(style::TEXT_CAPTION), theme.text_strong.color32()),
    );
    job.append(
        &format!(" {}", run.host),
        0.0,
        egui::TextFormat::simple(FontId::monospace(style::TEXT_CAPTION), theme.text_weak.color32()),
    );
    left_cell(&mut row, name_width, egui::Label::new(job).truncate());
    let color = if run.failed() { theme.danger.color32() } else { theme.text_weak.color32() };
    let label = RichText::new(state_label(run)).size(style::TEXT_CAPTION).color(color);
    left_cell(&mut row, 120.0, egui::Label::new(label).truncate());
    let time = if run.busy() { String::new() } else { multi_run::seconds(run.elapsed, comma) };
    row.add_sized(
        [56.0, style::CONTROL_HEIGHT],
        egui::Label::new(RichText::new(time).font(FontId::monospace(style::TEXT_CAPTION)).weak()),
    );
    let mut clicked = false;
    if !run.output.is_empty() {
        let (icon, hint) = if run.open {
            (Icon::Down, t!("multi-hide-output"))
        } else {
            (Icon::Right, t!("multi-show-output"))
        };
        clicked = components::icon_button(&mut row, icon, hint).clicked();
    }
    if run.open {
        let colors = crate::terminal::palette::current();
        let rgb = |c: alacritty_terminal::vte::ansi::Rgb| Color32::from_rgb(c.r, c.g, c.b);
        let foreground = rgb(colors.foreground);
        egui::Frame::new()
            .fill(rgb(colors.background))
            .corner_radius(egui::CornerRadius::same(style::RADIUS_M))
            .inner_margin(egui::Margin::symmetric(8, 6))
            .outer_margin(egui::Margin {
                left: (style::SPACE_3 + 16.0 + style::SPACE_2) as i8,
                right: style::SPACE_3 as i8,
                top: 0,
                bottom: 8,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                let font = FontId::monospace(style::TEXT_CAPTION);
                if let Some(note) = cut_note(run) {
                    ui.label(RichText::new(note).font(font.clone()).color(foreground.gamma_multiply(0.6)));
                }
                // Only the lines in view are laid out: the output may hold
                // thousands, redrawn every frame.
                let lines: Vec<&str> = run.output.trim_end().lines().collect();
                let height = ui.fonts_mut(|fonts| fonts.row_height(&font));
                egui::ScrollArea::both()
                    .id_salt(("multi-out", &run.id))
                    .max_height(120.0)
                    .auto_shrink([false, true])
                    .show_rows(ui, height, lines.len(), |ui, range| {
                        for line in &lines[range] {
                            let text = RichText::new(*line).font(font.clone()).color(foreground);
                            ui.add(egui::Label::new(text).extend().selectable(true));
                        }
                    });
            });
    }
    clicked
}

/// The label column of `.form`.
const LABEL_WIDTH: f32 = 136.0;
/// `#multi-cmd`: room for four lines and a half.
const COMMAND_HEIGHT: f32 = 86.0;

/// The command field: 86 points, text and placeholder from the top left,
/// with the outline of a field.
fn command_field(ui: &mut egui::Ui, edit: egui::TextEdit<'_>) -> egui::Response {
    let theme = crate::theme::current(ui.ctx());
    let background = ui.painter().add(egui::Shape::Noop);
    let response = ui.add(
        edit.frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8, 6)))
            .min_size(vec2(0.0, COMMAND_HEIGHT))
            .text_color(theme.text_strong.color32()),
    );
    let radius = egui::CornerRadius::same(style::RADIUS_M);
    ui.painter().set(background, egui::Shape::rect_filled(response.rect, radius, theme.background.color32()));
    let (width, color) = if response.has_focus() {
        (style::STROKE_FOCUS, theme.accent)
    } else {
        (style::STROKE_THIN, theme.border_strong)
    };
    ui.painter().rect_stroke(
        response.rect,
        radius,
        Stroke::new(width, color.color32()),
        egui::StrokeKind::Inside,
    );
    response
}

/// `.danger-box` of a dangerous command: the words in `.code` tags.
fn danger_note(ui: &mut egui::Ui, words: &[String], after: &str) {
    let theme = crate::theme::current(ui.ctx());
    egui::Frame::NONE
        .fill(theme.danger_bg.color32())
        .stroke(Stroke::new(style::STROKE_THIN, theme.danger.color32()))
        .corner_radius(style::RADIUS_M)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut job = egui::text::LayoutJob::default();
            let plain =
                egui::TextFormat::simple(FontId::proportional(style::TEXT_BODY), theme.text_strong.color32());
            let code = egui::TextFormat {
                background: theme.background.color32(),
                ..egui::TextFormat::simple(
                    FontId::monospace(style::TEXT_CAPTION),
                    theme.text_strong.color32(),
                )
            };
            job.append(&t!("multi-danger-bold"), 0.0, plain.clone());
            for (index, word) in words.iter().enumerate() {
                if index > 0 {
                    job.append(", ", 0.0, plain.clone());
                }
                job.append(word, 0.0, code.clone());
            }
            job.append(after, 0.0, plain);
            job.wrap.max_width = ui.available_width();
            ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Wrap));
        });
}

fn bordered<R>(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let theme = crate::theme::current(ui.ctx());
    egui::Frame::new()
        .stroke(Stroke::new(style::STROKE_THIN, theme.border.color32()))
        .corner_radius(egui::CornerRadius::same(style::RADIUS_M))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            content(ui)
        })
        .inner
}

fn separator(ui: &mut egui::Ui) {
    let theme = crate::theme::current(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(style::STROKE_THIN, theme.border.color32()),
    );
}

fn stepper(ui: &mut egui::Ui, current: usize) {
    let labels = [
        t!("multi-step-targets"),
        t!("multi-step-command"),
        t!("multi-step-review"),
        t!("multi-step-result"),
    ];
    steps(ui, &labels, current);
}

/// The mockup's `.steps`: a numbered pill per step, the done ones with a
/// check; `current` counts from 1.
pub fn steps(ui: &mut egui::Ui, labels: &[String], current: usize) {
    let theme = crate::theme::current(ui.ctx());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = style::SPACE_1;
        for (index, label) in labels.iter().enumerate() {
            let number = index + 1;
            let (on, done) = (number == current, number < current);
            let color = if on {
                theme.text_strong.color32()
            } else if done {
                theme.text.color32()
            } else {
                theme.text_weak.color32()
            };
            let font = if on {
                style::strong(style::TEXT_CAPTION)
            } else {
                FontId::proportional(style::TEXT_CAPTION)
            };
            let galley = ui.painter().layout_no_wrap(label.clone(), font, color);
            let size = vec2(18.0 + 6.0 + galley.size().x + 2.0 * style::SPACE_2, 28.0);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            if on {
                ui.painter().rect_filled(rect, style::RADIUS_M, theme.selection.color32());
            }
            let circle = egui::Rect::from_center_size(
                egui::pos2(rect.left() + style::SPACE_2 + 9.0, rect.center().y),
                vec2(18.0, 18.0),
            );
            ui.painter().circle_stroke(circle.center(), 8.5, Stroke::new(1.0, color));
            if done {
                icons::paint(ui.painter(), circle.shrink(3.0), Icon::Check, color);
            } else {
                ui.painter().text(
                    circle.center(),
                    egui::Align2::CENTER_CENTER,
                    number.to_string(),
                    FontId::proportional(style::TEXT_CAPTION),
                    color,
                );
            }
            ui.painter().galley(
                egui::pos2(circle.right() + 6.0, rect.center().y - galley.size().y / 2.0),
                galley,
                color,
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_login_says_the_vault_did_not_answer() {
        assert_eq!(with_vault_error("recusado".into(), None), "recusado");
        let text = with_vault_error("recusado".into(), Some("cofre bloqueado"));
        assert!(text.contains("recusado") && text.contains("cofre bloqueado"), "{text}");
    }

    #[tokio::test]
    async fn stopping_withdraws_the_host_key_question() {
        // As the window's prompt: the question waits on the user's answer.
        let (asked_tx, mut asked) = tokio::sync::mpsc::unbounded_channel();
        let prompt: HostKeyPrompt = Arc::new(move |_| {
            let (reply, answer) = tokio::sync::oneshot::channel::<bool>();
            asked_tx.send(reply).unwrap();
            Box::pin(async move { answer.await.unwrap_or(false) })
        });
        let abandoned = watch::Sender::new(false);
        let wrapped = withdrawn_on(prompt, abandoned.subscribe());
        let question = trinect_ssh::UnknownHostKey {
            protocol: "SSH",
            host: "h".into(),
            port: 22,
            algorithm: "ssh-ed25519".into(),
            fingerprint: "SHA256:x".into(),
        };
        let trust = tokio::spawn(wrapped(question.clone()));
        let reply = asked.recv().await.unwrap();
        assert!(!reply.is_closed());
        abandoned.send_replace(true);
        assert!(!trust.await.unwrap());
        assert!(reply.is_closed());
        // A login that reaches the question after the stop has it withdrawn
        // at once.
        assert!(!wrapped(question).await);
        assert!(asked.recv().await.unwrap().is_closed());
    }

    #[test]
    fn result_names_start_right_after_the_icon() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 600.0))),
            ..Default::default()
        };
        let run = MachineRun::new("a", "PDV 1", "192.0.2.10");
        let mut output = ctx.run_ui(input, |ui| {
            let theme = crate::theme::current(ui.ctx());
            result_row(ui, &run, false, &theme);
        });
        output.textures_delta.clear();
        let left_of = |needle: &str| {
            output.shapes.iter().find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.job.text.contains(needle) => {
                    Some(text.visual_bounding_rect().left())
                }
                _ => None,
            })
        };
        let name = left_of("PDV 1").expect("the name is drawn");
        // Row margin, icon and gap, plus the margin of the frame's panel.
        assert!(name < style::SPACE_3 + 16.0 + style::SPACE_2 + 12.0, "name starts at {name}");
        let state = left_of(&state_label(&run)).expect("the state is drawn");
        assert!(state < 900.0 - 120.0 - 56.0, "state starts at {state}");
    }

    fn session(id: &str, ended: Option<&str>) -> OpenSession {
        OpenSession { id: id.to_string(), ended: ended.map(str::to_string) }
    }

    #[test]
    fn an_ended_session_blocks_only_without_a_live_one() {
        let sessions = [session("a", Some("caiu")), session("b", None), session("b", Some("caiu"))];
        assert_eq!(ended(&sessions, "a"), Some("caiu"));
        assert_eq!(ended(&sessions, "b"), None);
        assert_eq!(ended(&sessions, "c"), None);
    }

    #[test]
    fn a_group_source_picks_its_ssh_connections_and_subgroups() {
        let connection = |id: &str, folder: &str, ssh: bool| {
            format!(
                "[[connection]]\nid = \"{id}\"\nname = \"{id}\"\nhost = \"192.0.2.1\"\nfolder = \"{folder}\"\n\
                 [connection.services]\nsftp = true\nvnc = true\nssh = {ssh}\n"
            )
        };
        let text = [
            connection("arquivos", "Filiais", true),
            connection("web", "Filiais/Filial 117", true),
            connection("tela", "Filiais", false),
            connection("outra", "Filiais2", true),
            connection("srv", "Servidores", true),
        ]
        .concat();
        let catalog: Catalog = toml::from_str(&text).unwrap();
        let sessions = [session("srv", None)];
        let group = MultiWizard::new(Source::Groups(vec!["Filiais".into()]), None, &catalog, &sessions);
        assert_eq!(group.picked, ["arquivos", "web"]);
        let open = MultiWizard::new(Source::Sessions, None, &catalog, &sessions);
        assert_eq!(open.picked, ["srv"]);
    }

    #[test]
    fn a_download_asks_for_no_danger_confirmation() {
        let catalog: Catalog = toml::from_str(
            "[[connection]]\nid = \"a\"\nname = \"a\"\nhost = \"192.0.2.1\"\n\
             [connection.services]\nsftp = true\nvnc = false\nssh = true\n",
        )
        .unwrap();
        let mut wizard = MultiWizard::new(Source::Sessions, Some(vec!["a".into()]), &catalog, &[]);
        wizard.command = "sudo rm -rf /tmp/x".into();
        assert!(wizard.blocked(&catalog));
        wizard.fetch = true;
        wizard.remote = "/var/log/rm.log".into();
        assert!(!wizard.blocked(&catalog), "a path is not run");
        assert_eq!(wizard.asked(), "/var/log/rm.log");
    }

    #[test]
    fn the_report_has_one_line_per_machine() {
        let mut ok = MachineRun::new("1", "web301", "192.0.2.1");
        ok.state = RunState::Ok;
        ok.elapsed = std::time::Duration::from_millis(1240);
        ok.output = "a\n\nb\n".into();
        let mut down = MachineRun::new("2", "web303", "192.0.2.3");
        down.state = RunState::Failed(Failure::Connect);
        let text = report(&[ok, down], true);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("web301\t192.0.2.1\t") && lines[0].ends_with("\t1,2 s\ta | b"));
        assert!(lines[1].starts_with("web303\t192.0.2.3\t"));
    }

    #[test]
    fn the_report_shows_an_interrupted_machine_and_a_cut_output() {
        let mut stopped = MachineRun::new("1", "web301", "192.0.2.1");
        stopped.state = RunState::Failed(Failure::Interrupted);
        stopped.output = "fim\n".into();
        stopped.cut = 3000;
        let text = report(&[stopped], true);
        assert!(text.contains(&format!("\t{}\t", t!("multi-interrupted"))), "{text}");
        assert!(text.ends_with(&format!("{} | fim", t!("multi-output-cut", kb = 3))), "{text}");
    }

    #[test]
    fn the_review_names_a_few_machines_and_counts_the_rest() {
        let names: Vec<String> = (1..=412).map(|n| format!("PDV {n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        assert_eq!(names_summary(&names[..5]), "PDV 1, PDV 2, PDV 3, PDV 4, PDV 5");
        let summary = names_summary(&names);
        assert!(summary.starts_with("PDV 1, PDV 2, PDV 3, PDV 4, PDV 5 "), "{summary}");
        assert!(summary.ends_with(" 407"), "{summary}");
        assert!(!summary.contains("PDV 6"), "{summary}");
    }

    #[test]
    fn the_full_list_keeps_each_group_together() {
        let text = [("a", "Loja 202"), ("b", "Loja 203"), ("c", "Loja 202"), ("d", "")]
            .map(|(id, folder)| {
                format!("[[connection]]\nid = \"{id}\"\nname = \"{id}\"\nhost = \"192.0.2.1\"\nfolder = \"{folder}\"\n")
            })
            .concat();
        let catalog: Catalog = toml::from_str(&text).unwrap();
        let targets: Vec<&Connection> = catalog.connections.iter().collect();
        assert_eq!(
            by_group(&targets),
            [("Loja 202", vec!["a", "c"]), ("Loja 203", vec!["b"]), ("", vec!["d"])]
        );
    }

    #[tokio::test]
    async fn four_hundred_machines_fit_a_low_window() {
        let text: String = (0..400)
            .map(|n| {
                format!(
                    "[[connection]]\nid = \"pdv{n}\"\nname = \"PDV {n}\"\nhost = \"192.0.2.1\"\n\
                     folder = \"Lojas/Loja {}\"\n[connection.services]\nsftp = true\nvnc = false\nssh = true\n",
                    n / 25
                )
            })
            .collect();
        let mut catalog: Catalog = toml::from_str(&text).unwrap();
        catalog.folders =
            std::iter::once("Lojas".to_string()).chain((0..16).map(|n| format!("Lojas/Loja {n}"))).collect();
        let mut wizard = MultiWizard::new(Source::Groups(vec!["Lojas".into()]), None, &catalog, &[]);
        assert_eq!(wizard.targets(&catalog).len(), 400);
        wizard.command = "uptime".into();
        wizard.show_all = true;
        let prompt: HostKeyPrompt = Arc::new(|_| Box::pin(async { false }));
        let prefs = Preferences::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 600.0));
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, None).unwrap();
        for step in [1, 3] {
            wizard.step = step;
            // The modal is measured in one frame and placed in the next.
            for _ in 0..3 {
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let mut output = ctx.run_ui(input, |ui| {
                    wizard.show(ui.ctx(), &catalog, &[], &prefs, &tokio::runtime::Handle::current(), &prompt);
                });
                output.textures_delta.clear();
            }
            let dialog = ctx.memory(|memory| memory.area_rect(egui::Id::unique("multi-run"))).unwrap();
            assert!(screen.contains_rect(dialog), "step {step}: {dialog:?} out of {screen:?}");
        }
    }

    #[test]
    fn two_groups_run_each_machine_once() {
        let connection = |id: &str, folder: &str| {
            format!(
                "[[connection]]\nid = \"{id}\"\nname = \"{id}\"\nhost = \"192.0.2.1\"\nfolder = \"{folder}\"\n\
                 [connection.services]\nsftp = true\nvnc = false\nssh = true\n"
            )
        };
        let text = [
            connection("a1", "Loja 202"),
            connection("a2", "Loja 202/Caixas"),
            connection("b1", "Loja 203"),
            connection("c1", "Loja 204"),
            connection("solta", ""),
        ]
        .concat();
        let mut catalog: Catalog = toml::from_str(&text).unwrap();
        catalog.folders = ["Loja 202", "Loja 202/Caixas", "Loja 203", "Loja 204"].map(String::from).to_vec();
        let groups = vec!["Loja 203".to_string(), "Loja 202/Caixas".into(), "Loja 202".into()];
        let wizard = MultiWizard::new(Source::Groups(groups.clone()), None, &catalog, &[]);
        assert_eq!(wizard.picked, ["a1", "a2", "b1"]);
        let sections: Vec<(&str, Vec<&str>)> = by_source_group(&catalog, &groups)
            .into_iter()
            .map(|(group, rows)| (group, rows.iter().map(|c| c.id.as_str()).collect()))
            .collect();
        assert_eq!(sections, [("Loja 202", vec!["a1", "a2"]), ("Loja 203", vec!["b1"])]);
        assert_eq!(ssh_groups(&catalog), ["", "Loja 202", "Loja 202/Caixas", "Loja 203", "Loja 204"]);
        let everything = MultiWizard::new(Source::Groups(ssh_groups(&catalog)), None, &catalog, &[]);
        assert_eq!(everything.picked.len(), 5);
    }

    #[test]
    fn the_run_offers_to_trust_new_keys_only_where_one_would_ask() {
        let mut asking = Connection::new();
        asking.group_host_keys = Some(HostKeys::Ask);
        let plain = Connection::new();
        let accept = Preferences { host_keys: HostKeys::AcceptNew, ..Preferences::default() };
        let ask = Preferences { host_keys: HostKeys::Ask, ..Preferences::default() };
        assert!(!asks_host_keys(&[&plain], &accept));
        assert!(asks_host_keys(&[&plain, &asking], &accept));
        assert!(asks_host_keys(&[&plain], &ask));
    }
}
