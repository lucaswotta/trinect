//! The dialog of "Publicar para a equipe": where the team file goes, the
//! saved commands that go with it and the team password.

use std::sync::{Arc, Mutex};

use eframe::egui;
use tokio::runtime::Handle;

use crate::catalog::Catalog;
use crate::components::{self, PathPick};
use crate::i18n::t;
use crate::icons::Icon;
use crate::local_vault::MIN_PASSWORD;
use crate::style;
use crate::team_publish::{self, Publish};

pub struct PublishForm {
    group: String,
    label: String,
    to_machine: bool,
    path: String,
    connection: String,
    remote_path: String,
    commands: Vec<(String, bool)>,
    /// Key of the team password kept for this publish.
    id: String,
    typed: String,
    confirm: String,
    /// What the vault says, once it answers.
    vault: Arc<Mutex<Option<Kept>>>,
    error: Option<String>,
    publishing: bool,
}

/// What the vault holds for a publish.
#[derive(Clone, Copy)]
struct Kept {
    /// A team password is kept for it.
    password: bool,
    /// The group credentials have passwords, which go only sealed.
    sealed: bool,
}

pub enum PublishResult {
    Open,
    Cancel,
    Publish,
}

impl PublishForm {
    pub fn new(catalog: &Catalog, group: &str, runtime: &Handle) -> Self {
        let saved = catalog.publish.get(group).cloned().unwrap_or_default();
        let offered = team_publish::offered_commands(catalog, group);
        let commands = offered
            .into_iter()
            .map(|name| {
                let on = !catalog.publish.contains_key(group) || saved.commands.contains(&name);
                (name, on)
            })
            .collect();
        let id = if saved.id.is_empty() { crate::catalog::new_id() } else { saved.id.clone() };
        let vault = Arc::new(Mutex::new(None));
        let (answer, account) = (vault.clone(), id.clone());
        let part = team_publish::team_catalog(catalog, group, &[]);
        runtime.spawn_blocking(move || {
            // A vault that does not answer asks for the password: the
            // publish says what went wrong.
            let found = Kept {
                password: team_publish::has_password(&account).unwrap_or(false),
                sealed: team_publish::group_passwords(&part).map_or(true, |found| !found.is_empty()),
            };
            *answer.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(found);
        });
        let to_machine = !saved.connection.is_empty();
        Self {
            group: group.to_string(),
            label: catalog.folder_label(group),
            to_machine,
            path: if to_machine { String::new() } else { saved.path.clone() },
            remote_path: if to_machine { saved.path } else { String::new() },
            connection: saved.connection,
            commands,
            id,
            typed: String::new(),
            confirm: String::new(),
            vault,
            error: None,
            publishing: false,
        }
    }

    pub fn group(&self) -> &str {
        &self.group
    }

    /// The team password typed; empty to use the one kept.
    pub fn typed(&self) -> &str {
        &self.typed
    }

    pub fn publish(&self) -> Publish {
        Publish {
            id: self.id.clone(),
            path: if self.to_machine { self.remote_path.trim() } else { self.path.trim() }.to_string(),
            connection: if self.to_machine { self.connection.clone() } else { String::new() },
            commands: self.commands.iter().filter(|(_, on)| *on).map(|(name, _)| name.clone()).collect(),
        }
    }

    /// The publish ended: closes on success, shows the error otherwise.
    pub fn failed(&mut self, error: String) {
        self.publishing = false;
        self.error = Some(error);
    }

    fn kept(&self) -> Option<Kept> {
        *self.vault.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Why the dialog cannot publish yet, if it cannot.
    fn refused(&self, target: &Publish, kept: Option<Kept>) -> Option<String> {
        let kept_password = kept.is_some_and(|kept| kept.password);
        if target.path.is_empty() || (self.to_machine && target.connection.is_empty()) {
            Some(t!("publish-needs-target"))
        } else if !self.typed.is_empty() && self.typed.chars().count() < MIN_PASSWORD {
            Some(t!("team-seal-short", min = MIN_PASSWORD))
        } else if self.typed != self.confirm && !self.typed.is_empty() {
            Some(t!("publish-password-mismatch"))
        } else if self.typed.is_empty() && !kept_password && kept.is_none_or(|kept| kept.sealed) {
            Some(t!("publish-needs-password"))
        } else {
            None
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, runtime: &Handle, catalog: &Catalog) -> PublishResult {
        let title = t!("publish-title", group = self.label.as_str());
        let (mut publish, mut cancel) = (false, false);
        let kept = self.kept();
        let modal = components::dialog(ctx, egui::Id::unique("team-publish"), style::DIALOG_M, |ui| {
            cancel = components::dialog_header(ui, Icon::Export, &title, None, true);
            components::dialog_body(ui, |ui| {
                ui.spacing_mut().item_spacing.y = style::SPACE_2;
                components::note(ui, &t!("publish-note"));
                ui.add_enabled_ui(!self.publishing, |ui| {
                    ui.label(egui::RichText::new(t!("publish-where")).strong());
                    ui.radio_value(&mut self.to_machine, false, t!("publish-to-path"));
                    ui.radio_value(&mut self.to_machine, true, t!("publish-to-machine"));
                    if self.to_machine {
                        let machines: Vec<_> = catalog
                            .connections
                            .iter()
                            .filter(|c| c.services.uses_ssh_login())
                            .map(|c| (c.id.clone(), format!("{} ({})", c.name, c.host)))
                            .collect();
                        let chosen = machines
                            .iter()
                            .find(|(id, _)| *id == self.connection)
                            .map_or_else(|| t!("publish-pick-machine"), |(_, label)| label.clone());
                        egui::ComboBox::from_id_salt("publish-machine")
                            .width(ui.available_width())
                            .selected_text(chosen)
                            .show_ui(ui, |ui| {
                                for (id, label) in &machines {
                                    ui.selectable_value(&mut self.connection, id.clone(), label);
                                }
                            });
                        let edit = egui::TextEdit::singleline(&mut self.remote_path)
                            .font(style::monospace(style::TEXT_BODY))
                            .hint_text(
                                egui::RichText::new(t!("publish-remote-hint"))
                                    .font(style::monospace(style::TEXT_BODY)),
                            )
                            .desired_width(f32::INFINITY);
                        components::field(ui, edit, None);
                    } else {
                        components::path_field(
                            ui,
                            runtime,
                            "publish-path",
                            &mut self.path,
                            PathPick::Save(&["toml"]),
                            Some(&t!("publish-path-hint")),
                            false,
                        );
                    }
                    if !self.commands.is_empty() {
                        ui.label(egui::RichText::new(t!("publish-commands")).strong());
                        for (name, on) in &mut self.commands {
                            ui.checkbox(on, name.as_str());
                        }
                    }
                    ui.label(egui::RichText::new(t!("publish-password")).strong());
                    let hint = if kept.is_some_and(|kept| kept.password) {
                        t!("publish-password-kept")
                    } else {
                        t!("publish-password-hint")
                    };
                    let edit = egui::TextEdit::singleline(&mut self.typed)
                        .password(true)
                        .hint_text(hint)
                        .desired_width(f32::INFINITY);
                    components::field(ui, edit, None);
                    if !self.typed.is_empty() {
                        let edit = egui::TextEdit::singleline(&mut self.confirm)
                            .password(true)
                            .hint_text(t!("publish-password-confirm"))
                            .desired_width(f32::INFINITY);
                        components::field(ui, edit, None);
                    }
                    components::note(ui, &t!("publish-password-note"));
                });
                if let Some(error) = &self.error {
                    let color = crate::theme::current(ui.ctx()).danger.color32();
                    ui.add(egui::Label::new(egui::RichText::new(error).color(color)).wrap());
                }
            });
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    cancel |=
                        ui.add_enabled(!self.publishing, components::button(t!("app-cancel"))).clicked();
                    let label = if self.publishing { t!("publish-running") } else { t!("publish-go") };
                    publish = ui.add_enabled(!self.publishing, components::primary(label)).clicked();
                },
            );
        });
        if cancel || (modal.should_close() && !self.publishing) {
            return PublishResult::Cancel;
        }
        if !publish {
            return PublishResult::Open;
        }
        let target = self.publish();
        self.error = self.refused(&target, kept);
        if self.error.is_some() {
            return PublishResult::Open;
        }
        self.publishing = true;
        PublishResult::Publish
    }
}
