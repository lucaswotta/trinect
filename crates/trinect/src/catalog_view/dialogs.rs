//! Windows the catalog opens over itself: deleting a group with the place
//! its connections go to, the color of a group and the warning before
//! opening a connection the last check found down.

use super::controls::btn;
use super::*;
use crate::color_picker::{self, ColorPicker};
use crate::theme::Hex;

pub(super) enum Dialog {
    DeleteGroup {
        path: String,
        destination: String,
    },
    GroupColor {
        path: String,
        picker: ColorPicker,
    },
    /// `batchTags`: tags to add to the picked connections and to take from
    /// all of them.
    Tags {
        ids: Vec<String>,
        add: String,
        remove: BTreeSet<String>,
    },
    /// `ids` wait for the answer; `rechecking` holds the connections a
    /// "Verificar de novo" is testing and `still` those it found down again.
    Down {
        ids: Vec<String>,
        rechecking: Vec<String>,
        still: Option<(Vec<String>, String)>,
    },
    /// "Abrir todas" with more connections than the preference lets open
    /// without asking.
    Many {
        ids: Vec<String>,
    },
    /// "Verificar tudo" over more connections than `CHECK_ALL_ASK_ABOVE`.
    CheckAll {
        count: usize,
        screens: bool,
    },
}

/// "Verificar tudo" opens a connection to every machine: past this many it
/// asks first, as a click by mistake on a large catalog costs minutes of
/// network on all of them.
pub(super) const CHECK_ALL_ASK_ABOVE: usize = 20;

/// The panel and page colors of the light and dark themes, where a group
/// color shows as a marker (`groupColorCheck` of the mockup).
fn marker_grounds() -> [(String, Hex); 4] {
    [
        (t!("color-on-side-light"), Hex([0xf2, 0xf6, 0xf6])),
        (t!("color-on-side-dark"), Hex([0x19, 0x1d, 0x1d])),
        (t!("color-on-section-light"), Hex([0xff, 0xff, 0xff])),
        (t!("color-on-section-dark"), Hex([0x13, 0x17, 0x17])),
    ]
}
const MARKER_CONTRAST: f32 = 3.0;

impl CatalogView {
    /// A window of the catalog is open, so the screen under it takes no key.
    pub fn dialog_open(&self) -> bool {
        self.dialog.is_some()
    }

    fn open_dialog(&mut self, dialog: Dialog) {
        self.dialog = Some(dialog);
        self.dialog_focus = 2;
    }

    /// The parent is the place offered first, as the mockup.
    pub(super) fn ask_delete_group(&mut self, path: &str) {
        let parent = catalog_list::parent_of(path).to_string();
        self.open_dialog(Dialog::DeleteGroup { path: path.to_string(), destination: parent });
    }

    pub(super) fn ask_group_color(&mut self, ctx: &egui::Context, catalog: &Catalog, path: &str) {
        let theme = theme::current(ctx);
        let palette = theme.groups.map(|hex| hex.0);
        let color = Hex(catalog_list::group_color(catalog, path, &palette));
        let picker = ColorPicker::new(color, theme.groups.to_vec());
        self.open_dialog(Dialog::GroupColor { path: path.to_string(), picker });
    }

    pub(super) fn ask_tags(&mut self, ids: Vec<String>) {
        self.open_dialog(Dialog::Tags { ids, add: String::new(), remove: BTreeSet::new() });
    }

    /// Opening goes through here: more connections than
    /// `open_many_ask_above` ask with their count, and those the last check
    /// found down ask after, as `downPrompt` of the mockup.
    pub(super) fn open_or_ask(&mut self, ids: Vec<String>) -> Option<CatalogAction> {
        if crate::open_queue::asks_first(ids.len(), self.open_many_ask_above) {
            self.open_dialog(Dialog::Many { ids });
            return None;
        }
        if self.any_down(&ids) {
            self.open_dialog(Dialog::Down { ids, rechecking: Vec::new(), still: None });
            return None;
        }
        Some(open_action(ids))
    }

    pub(super) fn check_all_or_ask(&mut self, count: usize, screens: bool) -> Option<CatalogAction> {
        if count > CHECK_ALL_ASK_ABOVE {
            self.open_dialog(Dialog::CheckAll { count, screens });
            return None;
        }
        Some(check_all_action(screens))
    }

    fn any_down(&self, ids: &[String]) -> bool {
        ids.iter().any(|id| self.checks.state(id) == Some(CheckState::Down))
    }

    pub(super) fn dialogs_ui(
        &mut self,
        ctx: &egui::Context,
        catalog: &Catalog,
        action: &mut Option<CatalogAction>,
    ) {
        let Some(dialog) = self.dialog.take() else { return };
        // The safe action or the first field takes the focus as the window opens.
        let fresh = self.dialog_focus > 0;
        self.dialog_focus = self.dialog_focus.saturating_sub(1);
        self.dialog = match dialog {
            Dialog::DeleteGroup { path, destination } => {
                delete_group_ui(ctx, catalog, path, destination, fresh, action)
            }
            Dialog::GroupColor { path, picker } => group_color_ui(ctx, catalog, path, picker, action),
            Dialog::Tags { ids, add, remove } => tags_ui(ctx, catalog, ids, add, remove, fresh, action),
            Dialog::Down { ids, rechecking, still } => {
                self.down_ui(ctx, catalog, ids, rechecking, still, fresh, action)
            }
            Dialog::Many { ids } => self.many_ui(ctx, ids, fresh, action),
            Dialog::CheckAll { count, screens } => check_all_ui(ctx, count, screens, fresh, action),
        };
    }

    fn many_ui(
        &mut self,
        ctx: &egui::Context,
        ids: Vec<String>,
        fresh: bool,
        action: &mut Option<CatalogAction>,
    ) -> Option<Dialog> {
        let count = ids.len();
        let mut open = false;
        let mut cancelled = false;
        let modal = components::dialog(ctx, egui::Id::unique("catalog-open-many"), style::DIALOG_S, |ui| {
            let title = t!("catalog-open-many-title", count = count);
            components::dialog_header(ui, Icon::Open, &title, None, false);
            components::dialog_body(ui, |ui| {
                let batch = crate::open_queue::BATCH;
                ui.label(t!("catalog-open-many-text", count = count, batch = batch));
            });
            components::dialog_footer(
                ui,
                |ui| {
                    let cancel = ui.add(btn(t!("app-cancel")));
                    if fresh && ui.is_visible() {
                        cancel.request_focus();
                    }
                    cancelled = cancel.clicked();
                },
                |ui| {
                    open = ui.add(btn(t!("catalog-open-many-yes", count = count)).primary()).clicked();
                },
            );
        });
        if open {
            if self.any_down(&ids) {
                self.dialog_focus = 2;
                return Some(Dialog::Down { ids, rechecking: Vec::new(), still: None });
            }
            *action = Some(open_action(ids));
            return None;
        }
        if cancelled || closed(&modal, false) {
            return None;
        }
        Some(Dialog::Many { ids })
    }

    #[allow(clippy::too_many_arguments)]
    fn down_ui(
        &mut self,
        ctx: &egui::Context,
        catalog: &Catalog,
        ids: Vec<String>,
        mut rechecking: Vec<String>,
        mut still: Option<(Vec<String>, String)>,
        fresh: bool,
        action: &mut Option<CatalogAction>,
    ) -> Option<Dialog> {
        let theme = theme::current(ctx);
        let is_down = |id: &String| self.checks.state(id) == Some(CheckState::Down);
        let downs: Vec<&Connection> =
            ids.iter().filter(|id| is_down(id)).filter_map(|id| catalog.get(id)).collect();
        let running = self.checks.progress.is_some();
        if !rechecking.is_empty() && !running {
            let again: Vec<String> = rechecking.drain(..).filter(|id| is_down(id)).collect();
            if again.is_empty() {
                *action = Some(open_action(ids));
                return None;
            }
            let names: Vec<&str> =
                again.iter().filter_map(|id| catalog.get(id)).map(|c| c.name.as_str()).collect();
            let text = t!(
                "catalog-down-still",
                count = again.len(),
                time = clock(self.checks.last_at),
                names = names.join(", ")
            );
            still = Some((again, text));
        }
        let Some(first) = downs.first() else {
            *action = Some(open_action(ids));
            return None;
        };
        let title = if downs.len() == 1 {
            t!("catalog-down-title", name = first.name.as_str())
        } else {
            t!("catalog-down-title-many", count = downs.len())
        };
        let up = ids.len() - downs.len();
        let mut answer = None;
        let mut cancelled = false;
        let modal = components::dialog(ctx, egui::Id::unique("catalog-down"), style::DIALOG_S, |ui| {
            components::dialog_header_colored(
                ui,
                Icon::Alert,
                Some(theme.danger.color32()),
                &title,
                None,
                false,
            );
            components::dialog_body(ui, |ui| {
                let mut job = egui::text::LayoutJob::default();
                let plain =
                    egui::TextFormat::simple(style::proportional(style::TEXT_BODY), theme.text.color32());
                if downs.len() == 1 {
                    let checked = checked_ports(first);
                    let ports = checked
                        .iter()
                        .map(|port| t!("catalog-down-port", port = *port))
                        .collect::<Vec<_>>()
                        .join(&t!("catalog-down-and"));
                    let time = clock(self.checks.last_at);
                    job.append(
                        &t!("catalog-down-one-before", time = time, ports = ports),
                        0.0,
                        plain.clone(),
                    );
                    job.append(
                        &first.host,
                        0.0,
                        egui::TextFormat::simple(
                            style::monospace(style::TEXT_MONO),
                            theme.text_strong.color32(),
                        ),
                    );
                    job.append(&t!("catalog-down-one-after", count = checked.len()), 0.0, plain.clone());
                } else {
                    let names = downs.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ");
                    job.append(&t!("catalog-down-many", names = names), 0.0, plain.clone());
                }
                let seconds = crate::CONNECT_TIMEOUT.as_secs();
                job.append(&t!("catalog-down-wait", seconds = seconds), 0.0, plain);
                job.wrap.max_width = ui.available_width();
                ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Wrap));
                if !rechecking.is_empty() {
                    ui.horizontal(|ui| {
                        let (dot, _) = ui.allocate_exact_size(
                            vec2(style::STATE_DOT, style::CONTROL_HEIGHT_SMALL),
                            Sense::hover(),
                        );
                        state_dot(ui.painter(), &theme, dot.center(), RowState::Checking);
                        components::note(ui, &t!("catalog-down-checking", count = rechecking.len()));
                    });
                } else if let Some((_, text)) = &still {
                    ui.horizontal(|ui| {
                        let (dot, _) = ui.allocate_exact_size(
                            vec2(style::STATE_DOT, style::CONTROL_HEIGHT_SMALL),
                            Sense::hover(),
                        );
                        state_dot(ui.painter(), &theme, dot.center(), RowState::Down);
                        components::note(ui, text);
                    });
                }
            });
            components::dialog_footer(
                ui,
                |ui| {
                    let cancel = ui.add(btn(t!("app-cancel")));
                    if fresh && ui.is_visible() {
                        cancel.request_focus();
                    }
                    cancelled = cancel.clicked();
                },
                |ui| {
                    let recheck = btn(t!("catalog-down-recheck")).icon(Icon::Refresh);
                    if ui.add_enabled(rechecking.is_empty() && !running, recheck).clicked() {
                        answer = Some(Down::Recheck);
                    }
                    if up > 0 && ui.add(btn(t!("catalog-down-open-up", count = up))).clicked() {
                        answer = Some(Down::OpenUp);
                    }
                    if ui.add(btn(t!("catalog-down-try")).primary()).clicked() {
                        answer = Some(Down::Open);
                    }
                },
            );
        });
        if cancelled || modal.should_close() && answer.is_none() {
            answer = Some(Down::Cancel);
        }
        match answer {
            Some(Down::Cancel) => None,
            Some(Down::Open) => {
                *action = Some(open_action(ids));
                None
            }
            Some(Down::OpenUp) => {
                let ids: Vec<String> = ids.into_iter().filter(|id| !is_down(id)).collect();
                *action = Some(open_action(ids));
                None
            }
            Some(Down::Recheck) => {
                let folders: BTreeSet<&str> = downs.iter().map(|c| c.folder.as_str()).collect();
                *action = Some(match folders.iter().next() {
                    Some(folder) if folders.len() == 1 => CatalogAction::CheckGroup(folder.to_string()),
                    _ => CatalogAction::CheckAll,
                });
                let rechecking = downs.iter().map(|c| c.id.clone()).collect();
                Some(Dialog::Down { ids, rechecking, still: None })
            }
            None => Some(Dialog::Down { ids, rechecking, still }),
        }
    }
}

fn check_all_action(screens: bool) -> CatalogAction {
    if screens { CatalogAction::CheckScreens(None) } else { CatalogAction::CheckAll }
}

fn check_all_ui(
    ctx: &egui::Context,
    count: usize,
    screens: bool,
    fresh: bool,
    action: &mut Option<CatalogAction>,
) -> Option<Dialog> {
    let mut check = false;
    let mut cancelled = false;
    let modal = components::dialog(ctx, egui::Id::unique("catalog-check-all"), style::DIALOG_S, |ui| {
        let title = t!("catalog-check-all-title", count = count);
        components::dialog_header(ui, Icon::Refresh, &title, None, false);
        components::dialog_body(ui, |ui| {
            ui.label(t!("catalog-check-all-text", count = count, max = crate::port_check::MAX_PARALLEL));
            if screens {
                ui.label(t!("catalog-check-screens-text"));
            }
        });
        components::dialog_footer(
            ui,
            |ui| {
                let cancel = ui.add(btn(t!("app-cancel")));
                if fresh && ui.is_visible() {
                    cancel.request_focus();
                }
                cancelled = cancel.clicked();
            },
            |ui| {
                check = ui.add(btn(t!("catalog-check-all-yes", count = count)).primary()).clicked();
            },
        );
    });
    if check {
        *action = Some(check_all_action(screens));
        return None;
    }
    if cancelled || closed(&modal, false) {
        return None;
    }
    Some(Dialog::CheckAll { count, screens })
}

enum Down {
    Cancel,
    Recheck,
    OpenUp,
    Open,
}

fn open_action(mut ids: Vec<String>) -> CatalogAction {
    if ids.len() == 1 { CatalogAction::Open(ids.remove(0)) } else { CatalogAction::OpenMany(ids) }
}

/// Esc closes any window; a click outside closes only one without a form,
/// as `modal` of the mockup.
fn closed<R>(modal: &egui::ModalResponse<R>, form: bool) -> bool {
    modal.should_close() && !(form && modal.backdrop_response.clicked())
}

/// The ports the check tests on a connection: one per login, as `checkPorts`.
fn checked_ports(connection: &Connection) -> Vec<u16> {
    let mut ports = Vec::new();
    if connection.services.uses_ssh_login() {
        ports.push(connection.ssh.port);
    }
    if connection.services.vnc {
        ports.push(connection.vnc.port);
    }
    ports
}

/// The groups a deleted group's connections may go to: the user's own,
/// outside the group itself.
pub(super) fn delete_destinations<'a>(catalog: &'a Catalog, path: &str) -> Vec<&'a str> {
    catalog
        .folders
        .iter()
        .map(String::as_str)
        .filter(|folder| catalog.team_of(folder).is_none() && !crate::catalog::is_within(folder, path))
        .collect()
}

fn delete_group_ui(
    ctx: &egui::Context,
    catalog: &Catalog,
    path: String,
    mut destination: String,
    fresh: bool,
    action: &mut Option<CatalogAction>,
) -> Option<Dialog> {
    let theme = theme::current(ctx);
    let name = path.rsplit(FOLDER_SEPARATOR).next().unwrap_or(&path).to_string();
    let inside = catalog.connections.iter().filter(|c| c.in_folder(&path)).count();
    let prefix = format!("{path}{FOLDER_SEPARATOR}");
    let subgroups = catalog.folders.iter().filter(|folder| folder.starts_with(&prefix)).count();
    let empty = inside == 0 && subgroups == 0;
    // The empty group only asks; with something inside, the window is a form.
    let form = !empty;
    let label_of = |folder: &str| {
        if folder.is_empty() { t!("catalog-ungrouped") } else { catalog.folder_label(folder) }
    };
    let title = if empty {
        t!("catalog-delete-group-title")
    } else {
        t!("catalog-delete-group-title-named", name = catalog.folder_label(&path))
    };
    let mut answer = None;
    let modal = components::dialog(ctx, egui::Id::unique("catalog-delete-group"), style::DIALOG_S, |ui| {
        components::dialog_header(ui, Icon::Trash, &title, None, false);
        components::dialog_body(ui, |ui| {
            let text = |text: String| egui::RichText::new(text).color(theme.text.color32());
            if empty {
                ui.label(text(t!("catalog-delete-group-empty", name = name.as_str())));
                return;
            }
            let has = if subgroups > 0 {
                t!("catalog-delete-group-has-subgroups", count = inside, subgroups = subgroups)
            } else {
                t!("catalog-delete-group-has", count = inside)
            };
            ui.label(text(has));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = style::SPACE_3;
                let (label, _) = ui.allocate_exact_size(vec2(136.0, style::CONTROL_HEIGHT), Sense::hover());
                ui.painter().text(
                    label.left_center(),
                    Align2::LEFT_CENTER,
                    t!("catalog-delete-group-move-to"),
                    style::proportional(style::TEXT_BODY),
                    theme.text.color32(),
                );
                egui::ComboBox::from_id_salt("catalog-delete-group-destination")
                    .selected_text(label_of(&destination))
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut destination, String::new(), t!("catalog-ungrouped"));
                        for folder in delete_destinations(catalog, &path) {
                            ui.selectable_value(&mut destination, folder.to_string(), label_of(folder));
                        }
                    });
            });
            components::note(ui, &t!("catalog-delete-group-undo"));
        });
        components::dialog_footer(
            ui,
            |_| {},
            |ui| {
                let cancel = ui.add(btn(t!("app-cancel")));
                // Cancel takes the focus first, as `autofocus` in the mockup.
                if fresh && ui.is_visible() {
                    cancel.request_focus();
                }
                if cancel.clicked() {
                    answer = Some(false);
                }
                let delete = if empty {
                    t!("catalog-delete-group-confirm")
                } else {
                    t!("catalog-delete-group-confirm-move", count = inside)
                };
                if ui.add(btn(delete).danger()).clicked() {
                    answer = Some(true);
                }
            },
        );
    });
    if closed(&modal, form) && answer.is_none() {
        answer = Some(false);
    }
    match answer {
        Some(true) => {
            *action = Some(CatalogAction::DeleteFolder(path, destination));
            None
        }
        Some(false) => None,
        None => Some(Dialog::DeleteGroup { path, destination }),
    }
}

fn tags_ui(
    ctx: &egui::Context,
    catalog: &Catalog,
    ids: Vec<String>,
    mut add: String,
    mut remove: BTreeSet<String>,
    fresh: bool,
    action: &mut Option<CatalogAction>,
) -> Option<Dialog> {
    let theme = theme::current(ctx);
    let picked: Vec<&Connection> = ids.iter().filter_map(|id| catalog.get(id)).collect();
    let have: BTreeSet<&str> = picked.iter().flat_map(|c| c.tags.iter().map(String::as_str)).collect();
    let form = true;
    let mut answer = None;
    let modal = components::dialog(ctx, egui::Id::unique("catalog-tags"), style::DIALOG_M, |ui| {
        let title = t!("catalog-tags-title", count = picked.len());
        if components::dialog_header(ui, Icon::Edit, &title, None, true) {
            answer = Some(false);
        }
        components::dialog_body(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = style::SPACE_3;
                let (label, _) = ui.allocate_exact_size(vec2(136.0, style::CONTROL_HEIGHT), Sense::hover());
                ui.painter().text(
                    label.left_center(),
                    Align2::LEFT_CENTER,
                    t!("catalog-tags-add"),
                    style::proportional(style::TEXT_BODY),
                    theme.text.color32(),
                );
                let field = components::field(
                    ui,
                    egui::TextEdit::singleline(&mut add)
                        .hint_text(t!("catalog-form-tags-hint"))
                        .desired_width(f32::INFINITY),
                    None,
                );
                if fresh && ui.is_visible() {
                    field.request_focus();
                }
                if field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                    answer = Some(true);
                }
            });
            if have.is_empty() {
                return;
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                components::note(ui, &t!("catalog-tags-remove"));
                for tag in &have {
                    let with = picked.iter().filter(|c| c.tags.iter().any(|known| known == tag)).count();
                    let (row, response) = ui.allocate_exact_size(
                        vec2(ui.available_width(), style::CONTROL_HEIGHT_SMALL),
                        Sense::click(),
                    );
                    let on = remove.contains(*tag);
                    let name = format!("#{tag}");
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, name.as_str())
                    });
                    let cell = Rect::from_min_size(row.min, vec2(14.0, row.height()));
                    checkbox(ui, &theme, cell, on, true);
                    ui.painter().text(
                        Pos2::new(cell.right() + style::SPACE_2, row.center().y),
                        Align2::LEFT_CENTER,
                        &name,
                        style::proportional(style::TEXT_BODY),
                        theme.text.color32(),
                    );
                    ui.painter().text(
                        row.right_center(),
                        Align2::RIGHT_CENTER,
                        t!("catalog-tags-count", with = with, total = picked.len()),
                        style::monospace(style::TEXT_CAPTION),
                        theme.text_weak.color32(),
                    );
                    components::focus_ring(ui, &response, style::FOCUS_OFFSET);
                    if response.clicked() && !remove.remove(*tag) {
                        remove.insert(tag.to_string());
                    }
                }
            });
        });
        components::dialog_footer(
            ui,
            |_| {},
            |ui| {
                if ui.add(btn(t!("app-cancel"))).clicked() {
                    answer = Some(false);
                }
                if ui.add(btn(t!("catalog-tags-apply")).primary()).clicked() {
                    answer = Some(true);
                }
            },
        );
    });
    if closed(&modal, form) && answer.is_none() {
        answer = Some(false);
    }
    match answer {
        Some(true) => {
            let added: Vec<String> = crate::catalog::parse_tags(&add)
                .into_iter()
                .map(|tag| tag.trim_start_matches('#').to_string())
                .filter(|tag| !tag.is_empty())
                .collect();
            if !added.is_empty() || !remove.is_empty() {
                *action = Some(CatalogAction::Tags(ids, added, remove.into_iter().collect()));
            }
            None
        }
        Some(false) => None,
        None => Some(Dialog::Tags { ids, add, remove }),
    }
}

/// "4,5:1" in Portuguese, "4.5:1" in English.
fn ratio_text(ratio: f32) -> String {
    let tenths = (ratio * 10.0).round() as u32;
    t!("color-ratio", whole = tenths / 10, tenth = tenths % 10)
}

fn group_color_ui(
    ctx: &egui::Context,
    catalog: &Catalog,
    path: String,
    mut picker: ColorPicker,
    action: &mut Option<CatalogAction>,
) -> Option<Dialog> {
    let theme = theme::current(ctx);
    let label = catalog.folder_label(&path);
    let name = path.rsplit(FOLDER_SEPARATOR).next().unwrap_or(&path).to_string();
    let form = true;
    let mut answer = None;
    let modal = components::dialog(ctx, egui::Id::unique("catalog-group-color"), style::DIALOG_M, |ui| {
        if components::dialog_header(ui, Icon::Edit, &t!("color-title", group = label.as_str()), None, true) {
            answer = Some(false);
        }
        components::dialog_body(ui, |ui| {
            picker.show(ui);
            let color = picker.color();
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(
                    egui::RichText::new(t!("color-where"))
                        .size(style::TEXT_CAPTION)
                        .color(theme.text_weak.color32()),
                );
                ui.add_space(6.0);
                for (place, ground) in marker_grounds() {
                    let ratio = theme::contrast(color, ground);
                    let fix = (ratio < MARKER_CONTRAST)
                        .then(|| color_picker::fixed_color(color, ground, MARKER_CONTRAST));
                    let clicked = contrast_row(
                        ui,
                        &theme,
                        |ui, cell| {
                            ui.painter().rect(
                                cell,
                                CornerRadius::same(style::RADIUS_M),
                                ground.color32(),
                                Stroke::new(style::STROKE_THIN, theme.border.color32()),
                                StrokeKind::Inside,
                            );
                            let swatch = Rect::from_center_size(cell.center(), vec2(SWATCH, SWATCH));
                            ui.painter().rect_filled(
                                swatch,
                                CornerRadius::same(style::RADIUS_S),
                                color.color32(),
                            );
                        },
                        &place,
                        &ratio_text(ratio),
                        fix,
                    );
                    if clicked && let Some(fix) = fix {
                        picker.set(fix);
                    }
                }
                let over = color_picker::text_over(color);
                let over_name = if over == Hex([0, 0, 0]) { t!("color-black") } else { t!("color-white") };
                let chosen = t!(
                    "color-text-chosen",
                    color = over_name,
                    ratio = ratio_text(theme::contrast(color, over))
                );
                contrast_row(
                    ui,
                    &theme,
                    |ui, cell| {
                        let font = style::strong(style::TEXT_CAPTION);
                        let galley =
                            elided(ui.painter(), name.clone(), font, over.color32(), cell.width() - 12.0);
                        let chip = Rect::from_min_size(
                            Pos2::new(cell.left(), cell.center().y - 11.0),
                            vec2(galley.size().x + 12.0, 22.0),
                        );
                        ui.painter().rect_filled(chip, CornerRadius::same(style::RADIUS_M), color.color32());
                        ui.painter().galley(
                            Pos2::new(chip.left() + 6.0, chip.center().y - galley.size().y / 2.0),
                            galley,
                            over.color32(),
                        );
                    },
                    &t!("color-text-over"),
                    &chosen,
                    None,
                );
            });
        });
        components::dialog_footer(
            ui,
            |_| {},
            |ui| {
                if ui.add(btn(t!("app-cancel"))).clicked() {
                    answer = Some(false);
                }
                if ui.add_enabled(!picker.hex_invalid, btn(t!("color-use")).primary()).clicked() {
                    answer = Some(true);
                }
            },
        );
    });
    if closed(&modal, form) && answer.is_none() {
        answer = Some(false);
    }
    match answer {
        Some(true) => {
            *action = Some(CatalogAction::GroupColor(path, Some(picker.color().0)));
            None
        }
        Some(false) => None,
        None => Some(Dialog::GroupColor { path, picker }),
    }
}

/// `.gc-row`: a 56 point preview, the place and the ratio, in 12 points;
/// below the minimum the ratio is in `danger` with the suggested color as
/// a button. Returns whether the suggestion was clicked.
fn contrast_row(
    ui: &mut egui::Ui,
    theme: &AppTheme,
    preview: impl FnOnce(&egui::Ui, Rect),
    place: &str,
    ratio: &str,
    fix: Option<Hex>,
) -> bool {
    let mut clicked = false;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), style::ROW_HEIGHT), Sense::hover());
    let cell = Rect::from_min_size(
        Pos2::new(row.left(), row.center().y - style::CONTROL_HEIGHT_SMALL / 2.0),
        vec2(56.0, style::CONTROL_HEIGHT_SMALL),
    );
    preview(ui, cell);
    let font = style::proportional(style::TEXT_CAPTION);
    let mut right = row.right();
    if let Some(fix) = fix {
        let suggestion = btn(fix.to_string()).ghost().small();
        let width = suggestion.natural_width(ui);
        let button = Rect::from_min_size(
            Pos2::new(right - width, row.center().y - style::CONTROL_HEIGHT_SMALL / 2.0),
            vec2(width, style::CONTROL_HEIGHT_SMALL),
        );
        clicked = controls::place(ui, button, suggestion).clicked();
        right = button.left() - style::SPACE_1;
    }
    let (text, color) = match fix {
        Some(_) => (t!("color-below", ratio = ratio), theme.danger),
        None => (ratio.to_string(), theme.text_weak),
    };
    let ratio = ui.painter().text(
        Pos2::new(right, row.center().y),
        Align2::RIGHT_CENTER,
        text,
        font.clone(),
        color.color32(),
    );
    // The place gives way to the ratio and its suggestion, as `minmax(0, 1fr)`.
    let left = cell.right() + style::SPACE_2;
    let place = elided(
        ui.painter(),
        place.to_string(),
        font,
        theme.text.color32(),
        ratio.left() - style::SPACE_2 - left,
    );
    ui.painter().galley(Pos2::new(left, row.center().y - place.size().y / 2.0), place, theme.text.color32());
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deleted_group_never_moves_into_itself_or_a_team() {
        let mut catalog = Catalog {
            folders: vec![
                "Filiais/Filial 117/Estações".into(),
                "Filiais/Filial 204".into(),
                "Servidores".into(),
                "@n2/Filial Norte".into(),
            ],
            ..Catalog::default()
        };
        catalog.teams.push(crate::team::Source {
            id: "n2".into(),
            name: "Suporte N2".into(),
            kind: crate::team::Kind::Folder,
            source: String::new(),
            mode: crate::team::Mode::Ro,
            synced: None,
            unloaded: false,
        });
        catalog.normalize();
        assert_eq!(
            delete_destinations(&catalog, "Filiais/Filial 117"),
            ["Filiais", "Filiais/Filial 204", "Servidores"]
        );
        assert_eq!(delete_destinations(&catalog, "Filiais"), ["Servidores"]);
    }

    #[test]
    fn opening_a_connection_found_down_asks_first() {
        let mut view = CatalogView::default();
        view.checks.states.insert("b".into(), CheckState::Down);
        assert!(matches!(view.open_or_ask(vec!["a".into()]), Some(CatalogAction::Open(id)) if id == "a"));
        assert!(view.dialog.is_none());
        assert!(view.open_or_ask(vec!["a".into(), "b".into()]).is_none());
        assert!(matches!(&view.dialog, Some(Dialog::Down { ids, .. }) if ids.len() == 2));
    }

    #[test]
    fn checking_a_large_catalog_asks_first() {
        let mut view = CatalogView::default();
        let small = view.check_all_or_ask(CHECK_ALL_ASK_ABOVE, false);
        assert!(matches!(small, Some(CatalogAction::CheckAll)));
        assert!(view.dialog.is_none());
        assert!(view.check_all_or_ask(CHECK_ALL_ASK_ABOVE + 1, false).is_none());
        assert!(
            matches!(view.dialog, Some(Dialog::CheckAll { count, screens: false }) if count == CHECK_ALL_ASK_ABOVE + 1)
        );
        let small = view.check_all_or_ask(CHECK_ALL_ASK_ABOVE, true);
        assert!(matches!(small, Some(CatalogAction::CheckScreens(None))));
    }

    #[test]
    fn opening_more_than_the_limit_asks_with_the_count() {
        let ids = |count: usize| (0..count).map(|index| format!("c{index}")).collect::<Vec<_>>();
        let mut view = CatalogView { open_many_ask_above: 3, ..CatalogView::default() };
        assert!(matches!(view.open_or_ask(ids(3)), Some(CatalogAction::OpenMany(ids)) if ids.len() == 3));
        assert!(view.dialog.is_none());
        assert!(view.open_or_ask(ids(4)).is_none());
        assert!(matches!(&view.dialog, Some(Dialog::Many { ids }) if ids.len() == 4));
    }
}
