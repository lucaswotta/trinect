//! "Importar de outro programa" and "Várias conexões": source, CSV
//! columns, preview with a box per entry and a summary with Undo. The
//! catalog is written by `main.rs`, as one undo step.

use std::path::{Path, PathBuf};

use eframe::egui;
use tokio::runtime::Handle;

use crate::catalog::{self, Catalog, Connection, Services};
use crate::components::{self, PathPick};
use crate::i18n::t;
use crate::import::{
    self, CsvTable, Entry, Field, Ignored, OnDuplicate, Outcome, Protocol, RangeError, Row, Source,
};
use crate::style;
use crate::theme::AppTheme;

const WIDTH: f32 = style::DIALOG_L;
/// `.imp-list`: rows scroll past 236 px.
const LIST_HEIGHT: f32 = 236.0;
const ROW_HEIGHT: f32 = 36.0;
/// `.imp-row .st .field`: the duplicate choice on each row.
const CHOICE_WIDTH: f32 = 150.0;

/// A column of `.imp-row`: fixed pixels, or a share of what is left
/// with a floor, as `minmax(min, Nfr)`.
#[derive(Debug, Clone, Copy)]
enum Track {
    Fixed(f32),
    Share(f32, f32),
}

/// Check, name, host, services, group, situation. The mockup's situation
/// floor is 200 px, which cuts "já existe" beside the 150 px choice; 210
/// keeps it whole.
const PREVIEW_TRACKS: [Track; 6] = [
    Track::Fixed(20.0),
    Track::Share(1.4, 0.0),
    Track::Fixed(120.0),
    Track::Fixed(24.0),
    Track::Share(1.0, 0.0),
    Track::Share(1.3, 210.0),
];
/// `.imp-row.bk`: name, host, situation.
const BULK_TRACKS: [Track; 3] = [Track::Share(1.0, 0.0), Track::Fixed(120.0), Track::Share(1.0, 0.0)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Source,
    Columns,
    Preview,
    Summary,
}

pub enum WizardAction {
    Close,
    Apply,
    Undo,
    /// Shows the group of the first imported connection.
    Show(String),
}

pub struct ImportWizard {
    step: Step,
    source: Source,
    path: String,
    error: Option<String>,
    csv: CsvTable,
    fields: Vec<Field>,
    pub rows: Vec<Row>,
    ignored: Vec<Ignored>,
    pub choices: Vec<(bool, OnDuplicate)>,
    duplicates: OnDuplicate,
    pub destination: String,
    pub outcome: Option<Outcome>,
}

impl ImportWizard {
    pub fn new(source: Source) -> Self {
        Self {
            step: Step::Source,
            source,
            path: home_short(&source.default_path()),
            error: None,
            csv: CsvTable::default(),
            fields: Vec::new(),
            rows: Vec::new(),
            ignored: Vec::new(),
            choices: Vec::new(),
            duplicates: OnDuplicate::Skip,
            destination: String::new(),
            outcome: None,
        }
    }

    /// "from PuTTY", "da planilha CSV": the source with the words before
    /// it, which in Portuguese change with the name.
    pub fn source_from(&self) -> String {
        source_from(self.source)
    }

    /// The source file was written into the catalog.
    pub fn applied(&mut self, outcome: Outcome) {
        self.outcome = Some(outcome);
        self.step = Step::Summary;
    }

    fn read(&mut self, catalog: &Catalog) {
        self.error = None;
        let expanded = catalog::expand_home(&self.path);
        let path = expanded.as_path();
        if self.source == Source::Csv && self.step == Step::Source {
            match import::read_csv(path) {
                Ok(table) => {
                    self.fields = table.head.iter().map(|name| import::guess_field(name)).collect();
                    self.csv = table;
                    self.step = Step::Columns;
                }
                Err(error) => self.error = Some(t!("import-read-failed", error = error)),
            }
            return;
        }
        let entries: Result<Vec<Entry>, String> = if self.source == Source::Csv {
            Ok(import::csv_entries(&self.csv, &self.fields))
        } else {
            import::read(self.source, path)
        };
        match entries {
            Ok(entries) if entries.is_empty() => {
                self.error = Some(t!("import-nothing", path = self.path.trim()))
            }
            Ok(entries) => {
                (self.rows, self.ignored) = import::plan(&entries, catalog);
                self.choices = vec![(true, OnDuplicate::Skip); self.rows.len()];
                self.step = Step::Preview;
            }
            Err(error) => self.error = Some(t!("import-read-failed", error = error)),
        }
    }

    pub fn ui(&mut self, ctx: &egui::Context, runtime: &Handle, catalog: &Catalog) -> Option<WizardAction> {
        let mut action = None;
        let modal = components::dialog(ctx, egui::Id::unique("import-wizard"), WIDTH, |ui| {
            if components::dialog_header(ui, crate::icons::Icon::Import, &t!("import-title"), None, true) {
                action = Some(WizardAction::Close);
            }
            components::dialog_body(ui, |ui| {
                self.stepper(ui);
                match self.step {
                    Step::Source => self.source_ui(ui, runtime),
                    Step::Columns => self.columns_ui(ui),
                    Step::Preview => self.preview_ui(ui, catalog),
                    Step::Summary => {
                        if let Some(done) = self.summary_ui(ui) {
                            action = Some(done);
                        }
                    }
                }
                if let Some(error) = &self.error {
                    ui.colored_label(crate::theme::current(ui.ctx()).danger.color32(), error);
                }
            });
            let picked = self.picked(catalog);
            let mut next = false;
            let mut back = false;
            components::dialog_footer(
                ui,
                |ui| {
                    if self.step != Step::Summary && ui.add(components::button(t!("app-cancel"))).clicked() {
                        action = Some(WizardAction::Close);
                    }
                },
                |ui| {
                    if matches!(self.step, Step::Columns | Step::Preview)
                        && ui.add(components::button(t!("import-back"))).clicked()
                    {
                        back = true;
                    }
                    let (label, enabled) = match self.step {
                        Step::Source if self.source == Source::Csv => (t!("import-next-columns"), true),
                        Step::Source => (t!("import-next-preview"), true),
                        Step::Columns => (t!("import-next-preview"), self.fields.contains(&Field::Host)),
                        Step::Preview => (t!("import-run", count = picked), picked > 0),
                        Step::Summary => (t!("app-close"), true),
                    };
                    if ui.add_enabled(enabled, components::primary(label)).clicked() {
                        next = true;
                    }
                },
            );
            if back {
                self.error = None;
                self.step = match self.step {
                    Step::Preview if self.source == Source::Csv => Step::Columns,
                    _ => Step::Source,
                };
            }
            if next {
                match self.step {
                    Step::Source | Step::Columns => self.read(catalog),
                    Step::Preview => action = Some(WizardAction::Apply),
                    Step::Summary => action = Some(WizardAction::Close),
                }
            }
        });
        if modal.should_close() && action.is_none() {
            action = Some(WizardAction::Close);
        }
        action
    }

    fn picked(&self, catalog: &Catalog) -> usize {
        self.rows
            .iter()
            .zip(&self.choices)
            .filter(|(row, (on, how))| {
                *on && (row.duplicate.is_none() || self.choice(catalog, row, *how) != OnDuplicate::Skip)
            })
            .count()
    }

    /// The choice of a row, or the one for every duplicate, as applied.
    fn choice(&self, catalog: &Catalog, row: &import::Row, how: OnDuplicate) -> OnDuplicate {
        import::effective(catalog, row, if how == OnDuplicate::Skip { self.duplicates } else { how })
    }

    fn stepper(&self, ui: &mut egui::Ui) {
        let mut steps = vec![(Step::Source, t!("import-step-source"))];
        if self.source == Source::Csv {
            steps.push((Step::Columns, t!("import-step-columns")));
        }
        steps.push((Step::Preview, t!("import-step-preview")));
        steps.push((Step::Summary, t!("import-step-summary")));
        let current = steps.iter().position(|(step, _)| *step == self.step).unwrap_or(0);
        let labels: Vec<String> = steps.into_iter().map(|(_, label)| label).collect();
        crate::multi_view::steps(ui, &labels, current + 1);
    }

    /// `importStep1`: the programs in a bordered list, then the file with
    /// its label in the 136 point column.
    fn source_ui(&mut self, ui: &mut egui::Ui, runtime: &Handle) {
        let theme = crate::theme::current(ui.ctx());
        egui::Frame::NONE
            .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
            .corner_radius(style::RADIUS_M)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.spacing_mut().interact_size.y = style::CONTROL_HEIGHT_SMALL;
                for source in Source::ALL {
                    ui.horizontal(|ui| {
                        ui.set_height(style::CONTROL_HEIGHT_SMALL);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let name = egui::RichText::new(source_name(source))
                            .font(style::strong(style::TEXT_BODY))
                            .color(theme.text_strong.color32());
                        if ui.radio(self.source == source, name).clicked() {
                            self.source = source;
                            self.path = home_short(&source.default_path());
                            self.error = None;
                        }
                        ui.label(egui::RichText::new(source_what(source)).color(theme.text_weak.color32()));
                    });
                }
            });
        form_grid(ui, "import-source-form", |ui| {
            ui.label(t!("import-path"));
            let pick = source_pick(self.source);
            components::path_field(ui, runtime, "import-path", &mut self.path, pick, None, false);
            ui.end_row();
            ui.label("");
            components::note(ui, &t!("import-path-hint", from = source_from(self.source)));
            ui.end_row();
            // The row stays, empty, for the other sources, so that picking
            // CSV neither grows the dialog nor moves the fields.
            ui.label("");
            let template =
                components::button(t!("import-template")).icon(crate::icons::Icon::Download).small();
            if ui.add_visible(self.source == Source::Csv, template).clicked() {
                let dir = directories::UserDirs::new()
                    .and_then(|dirs| {
                        dirs.download_dir()
                            .map(Path::to_path_buf)
                            .or_else(|| Some(dirs.home_dir().to_path_buf()))
                    })
                    .unwrap_or_default();
                self.error = match save_template(&dir) {
                    Ok(path) => Some(t!("import-template-saved", path = home_short(&path))),
                    Err(error) => Some(error),
                };
            }
            ui.end_row();
        });
    }

    /// `importStep2`: each column of the sheet, its first value and what
    /// it is, across the width.
    fn columns_ui(&mut self, ui: &mut egui::Ui) {
        let separator = match self.csv.separator {
            '\t' => t!("import-separator-tab"),
            ';' => t!("import-separator-semicolon"),
            ',' => t!("import-separator-comma"),
            other => other.to_string(),
        };
        components::note(ui, &t!("import-columns-note", separator = separator, count = self.csv.rows.len()));
        let first = self.csv.rows.first().cloned().unwrap_or_default();
        let theme = crate::theme::current(ui.ctx());
        let width = ui.available_width();
        let tracks = [Track::Share(1.0, 0.0), Track::Share(1.0, 0.0), Track::Fixed(MAP_SELECT)];
        let widths = track_widths(&tracks, width, style::SPACE_3);
        ui.spacing_mut().item_spacing.y = style::SPACE_1 + 2.0;
        for (index, head) in self.csv.head.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = style::SPACE_3;
                let mono = |text: &str, color: egui::Color32| {
                    let text =
                        egui::RichText::new(text).font(style::monospace(style::TEXT_BODY)).color(color);
                    egui::Label::new(text).truncate()
                };
                let size = |width: f32| egui::vec2(width, style::CONTROL_HEIGHT);
                let (head_cell, _) = ui.allocate_exact_size(size(widths[0]), egui::Sense::hover());
                cell(ui, head_cell, egui::Align::Min, |ui| {
                    ui.add(mono(head, theme.text_strong.color32()));
                });
                let sample = first.get(index).cloned().unwrap_or_default();
                let (sample_cell, _) = ui.allocate_exact_size(size(widths[1]), egui::Sense::hover());
                cell(ui, sample_cell, egui::Align::Min, |ui| {
                    ui.add(mono(&sample, theme.text_weak.color32()));
                });
                let field = &mut self.fields[index];
                egui::ComboBox::from_id_salt(("import-field", index))
                    .width(MAP_SELECT - style::SPACE_4)
                    .selected_text(field_name(*field))
                    .show_ui(ui, |ui| {
                        for option in Field::ALL {
                            ui.selectable_value(field, option, field_name(option));
                        }
                    });
            });
        }
        if !self.fields.contains(&Field::Host) {
            ui.colored_label(theme.danger.color32(), t!("import-columns-need-host"));
        }
    }

    fn preview_ui(&mut self, ui: &mut egui::Ui, catalog: &Catalog) {
        let duplicates = self.rows.iter().filter(|row| row.duplicate.is_some()).count();
        components::note(
            ui,
            &t!(
                "import-read-note",
                total = self.rows.len() + self.ignored.len(),
                path = self.path.trim(),
                new = self.rows.len() - duplicates,
                duplicates = duplicates,
                ignored = self.ignored.len()
            ),
        );
        form_grid(ui, "import-options", |ui| {
            ui.label(t!("import-destination")).on_hover_text(t!("import-destination-hint"));
            let shown = if self.destination.is_empty() {
                t!("import-top")
            } else {
                catalog.folder_label(&self.destination)
            };
            let wide = ui.available_width() - style::SPACE_4;
            egui::ComboBox::from_id_salt("import-destination").width(wide).selected_text(shown).show_ui(
                ui,
                |ui| {
                    ui.selectable_value(&mut self.destination, String::new(), t!("import-top"));
                    for folder in catalog.folders.iter().filter(|folder| !catalog.read_only(folder)) {
                        ui.selectable_value(
                            &mut self.destination,
                            folder.clone(),
                            catalog.folder_label(folder),
                        );
                    }
                },
            );
            ui.end_row();
            if duplicates > 0 {
                ui.label(t!("import-duplicates"));
                let before = self.duplicates;
                egui::ComboBox::from_id_salt("import-duplicates")
                    .width(DUPLICATES_WIDTH)
                    .selected_text(duplicate_all_name(self.duplicates))
                    .show_ui(ui, |ui| {
                        for option in [OnDuplicate::Skip, OnDuplicate::Update, OnDuplicate::Copy] {
                            ui.selectable_value(&mut self.duplicates, option, duplicate_all_name(option));
                        }
                    });
                if before != self.duplicates {
                    self.choices.iter_mut().for_each(|choice| choice.1 = OnDuplicate::Skip);
                }
                ui.end_row();
            }
        });
        let weak = crate::theme::current(ui.ctx()).text_weak.color32();
        let warn = crate::theme::current(ui.ctx()).warn.color32();
        let theme = crate::theme::current(ui.ctx());
        let all = self.duplicates;
        let count = self.rows.len();
        list_frame(ui, "import-rows", |ui| {
            for (index, row) in self.rows.iter().enumerate() {
                let (on, how) = &mut self.choices[index];
                let cells = list_row(ui, &PREVIEW_TRACKS, index + 1 == count);
                cell(ui, cells[0], egui::Align::Center, |ui| {
                    ui.checkbox(on, "").on_hover_text(t!("import-row-check", name = row.name.clone()));
                });
                cell(ui, cells[1], egui::Align::Min, |ui| {
                    let name = caption(&row.name)
                        .font(style::strong(style::TEXT_CAPTION))
                        .color(theme.text_strong.color32());
                    let merged =
                        row.merged.then(|| caption(format!("· {}", t!("import-merged"))).color(weak));
                    tagged_label(ui, name, merged);
                });
                cell(ui, cells[2], egui::Align::Min, |ui| {
                    ui.add(egui::Label::new(caption(&row.host).monospace()).truncate());
                });
                let services = cells[3];
                services_glyph(ui.painter(), &theme, services, row.services);
                ui.interact(services, ui.scope_id().with(("import-services", index)), egui::Sense::hover())
                    .on_hover_text(services_text(row.services));
                let group = import::target_group(catalog, &self.destination, &row.group);
                let group_text =
                    if group.is_empty() { t!("import-top") } else { catalog.folder_label(&group) };
                let new_group = (!group.is_empty() && !catalog.folders.contains(&group))
                    .then(|| caption(t!("import-new-group")).color(weak));
                cell(ui, cells[4], egui::Align::Min, |ui| {
                    tagged_label(ui, caption(group_text).color(weak), new_group);
                });
                cell(ui, cells[5], egui::Align::Max, |ui| match &row.duplicate {
                    Some(id) => {
                        let existing = catalog.get(id).map(|c| c.name.clone()).unwrap_or_default();
                        let shown = import::effective(
                            catalog,
                            row,
                            if *how == OnDuplicate::Skip { all } else { *how },
                        );
                        let updatable = import::updatable(catalog, row);
                        egui::ComboBox::from_id_salt(("import-dup", index))
                            .width(CHOICE_WIDTH)
                            .selected_text(duplicate_name(shown))
                            .show_ui(ui, |ui| {
                                for option in [OnDuplicate::Skip, OnDuplicate::Update, OnDuplicate::Copy] {
                                    if option != OnDuplicate::Update || updatable {
                                        ui.selectable_value(how, option, duplicate_name(option));
                                    }
                                }
                            });
                        ui.label(caption(t!("import-exists")).color(warn))
                            .on_hover_text(t!("import-exists-hint", name = existing));
                    }
                    None => {
                        ui.label(caption(t!("import-new")).color(weak));
                    }
                });
            }
        });
        if !self.ignored.is_empty() {
            fieldset(ui, None, &t!("import-ignored", count = self.ignored.len()), |ui| {
                egui::CollapsingHeader::new(t!("import-ignored-show")).id_salt("import-ignored").show(
                    ui,
                    |ui| {
                        for entry in &self.ignored {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = style::SPACE_2;
                                let name = caption(&entry.name).font(style::strong(style::TEXT_CAPTION));
                                ui.label(name.color(theme.text_strong.color32()));
                                badge(ui, &protocol_badge(&entry.protocol));
                                ui.add(egui::Label::new(caption(why(&entry.protocol)).color(weak)).wrap());
                            });
                        }
                    },
                );
            });
        }
        fieldset(ui, Some(crate::icons::Icon::Key), &t!("import-passwords-legend"), |ui| {
            components::note(ui, &t!("import-passwords"));
        });
    }

    /// `importStep4`: what happened, one row with a check or a dot each,
    /// then Undo and the way to the imported connections.
    fn summary_ui(&self, ui: &mut egui::Ui) -> Option<WizardAction> {
        let outcome = self.outcome.as_ref()?;
        let groups: Vec<String> = outcome
            .groups
            .iter()
            .map(|group| {
                if group.is_empty() {
                    t!("import-top")
                } else {
                    group.replace(catalog::FOLDER_SEPARATOR, " / ")
                }
            })
            .collect();
        let mut rows =
            vec![(true, t!("import-done-added", count = outcome.added, groups = groups.join(", ")))];
        if outcome.updated > 0 {
            rows.push((true, t!("import-done-updated", count = outcome.updated)));
        }
        if outcome.skipped > 0 {
            rows.push((false, t!("import-done-skipped", count = outcome.skipped)));
        }
        if !self.ignored.is_empty() {
            rows.push((false, t!("import-done-ignored", count = self.ignored.len())));
        }
        rows.push((false, t!("import-done-no-passwords")));
        let theme = crate::theme::current(ui.ctx());
        list_frame(ui, "import-summary", |ui| {
            let count = rows.len();
            for (index, (ok, text)) in rows.iter().enumerate() {
                let cells = list_row(ui, &SUMMARY_TRACKS, index + 1 == count);
                let mark = egui::Rect::from_center_size(cells[0].center(), egui::Vec2::splat(12.0));
                if *ok {
                    crate::icons::paint(ui.painter(), mark, crate::icons::Icon::Check, theme.ok.color32());
                } else {
                    ui.painter().circle_filled(
                        mark.center(),
                        style::STATE_DOT / 2.0,
                        theme.border_strong.color32(),
                    );
                }
                let color = if *ok { theme.text } else { theme.text_weak };
                cell(ui, cells[1], egui::Align::Min, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(text).color(color.color32())).truncate());
                });
            }
        });
        let mut action = None;
        ui.horizontal(|ui| {
            if ui.add(components::button(t!("import-undo")).icon(crate::icons::Icon::Refresh)).clicked() {
                action = Some(WizardAction::Undo);
            }
            if outcome.added > 0
                && let Some(first) = outcome.groups.first()
                && ui.add(components::button(t!("import-show"))).clicked()
            {
                action = Some(WizardAction::Show(first.clone()));
            }
        });
        action
    }
}

/// `.svc`: SFTP, VNC and SSH as bars 3, 9 and 6 px wide, 2 apart, full
/// when the row has the service.
fn services_glyph(painter: &egui::Painter, theme: &AppTheme, cell: egui::Rect, services: Services) {
    let mut left = cell.left();
    for (on, width) in [(services.sftp, 3.0), (services.vnc, 9.0), (services.ssh, 6.0)] {
        let bar = egui::Rect::from_min_size(egui::pos2(left, cell.center().y - 6.0), egui::vec2(width, 12.0));
        if on {
            painter.rect_filled(bar, 0.0, theme.text.color32());
        } else {
            painter.rect_stroke(
                bar,
                0.0,
                egui::Stroke::new(style::STROKE_THIN, theme.border_strong.color32()),
                egui::StrokeKind::Inside,
            );
        }
        left += width + 2.0;
    }
}

/// Rows of the summary: the mark and the text.
const SUMMARY_TRACKS: [Track; 2] = [Track::Fixed(20.0), Track::Share(1.0, 0.0)];
/// `.map-table` select and the "Duplicatas" select.
const MAP_SELECT: f32 = 180.0;
const DUPLICATES_WIDTH: f32 = 220.0;
/// The label column of `.form`.
const LABEL_WIDTH: f32 = 136.0;

/// `.form`: labels in a 136 point column, controls after them.
fn form_grid(ui: &mut egui::Ui, id: &str, rows: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([style::SPACE_4, style::SPACE_2])
        .min_col_width(LABEL_WIDTH - style::SPACE_4)
        .show(ui, rows);
}

/// `.fieldset` with its `.legend`: a bordered box, an optional 12 point
/// icon and the legend in 13/600.
fn fieldset(
    ui: &mut egui::Ui,
    icon: Option<crate::icons::Icon>,
    legend: &str,
    content: impl FnOnce(&mut egui::Ui),
) {
    let theme = crate::theme::current(ui.ctx());
    egui::Frame::NONE
        .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
        .corner_radius(style::RADIUS_M)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = style::SPACE_2;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if let Some(icon) = icon {
                    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(12.0), egui::Sense::hover());
                    crate::icons::paint(ui.painter(), rect, icon, theme.text.color32());
                }
                let legend = egui::RichText::new(legend).font(style::strong(style::TEXT_BODY));
                ui.label(legend.color(theme.text_strong.color32()));
            });
            content(ui);
        });
}

/// `.badge`: a small outlined tag, as the protocol of an ignored entry.
fn badge(ui: &mut egui::Ui, text: &str) {
    let theme = crate::theme::current(ui.ctx());
    egui::Frame::NONE
        .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border_strong.color32()))
        .corner_radius(style::RADIUS_S)
        .inner_margin(egui::Margin::symmetric(4, 0))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).monospace().size(11.0).color(theme.text.color32()));
        });
}

fn protocol_badge(protocol: &Protocol) -> String {
    match protocol {
        Protocol::Unsupported(name) => name.to_uppercase(),
        Protocol::Ssh => "SSH".into(),
        Protocol::Vnc => "VNC".into(),
        Protocol::Wildcard | Protocol::Defaults => "SSH".into(),
    }
}

/// `~/…` for a path under the home folder, as the mockup shows them.
fn home_short(path: &Path) -> String {
    let shown = path.display().to_string();
    match std::env::home_dir() {
        Some(home) if path.starts_with(&home) => {
            format!("~{}", shown.strip_prefix(&home.display().to_string()).unwrap_or_default())
        }
        _ => shown,
    }
}

/// `text` cut to the room `tag` leaves, then `tag` whole: a short marker
/// such as "juntou SSH e VNC" or "(novo)" must not be the part that goes
/// when a long name or group fills the column. The cut text shows whole
/// on hover.
fn tagged_label(ui: &mut egui::Ui, text: egui::RichText, tag: Option<egui::RichText>) {
    let tag = tag.map(|tag| {
        egui::WidgetText::from(tag).into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::FontSelection::Default,
        )
    });
    let gap = ui.spacing().item_spacing.x;
    let room = ui.available_width() - tag.as_ref().map_or(0.0, |tag| tag.size().x + gap);
    ui.scope(|ui| {
        ui.set_max_width(room.max(0.0));
        ui.add(egui::Label::new(text).truncate());
    });
    if let Some(tag) = tag {
        ui.add(egui::Label::new(tag));
    }
}

fn caption(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).size(style::TEXT_CAPTION)
}

/// Splits `width` into the tracks' widths, `gap` apart, as CSS grid does:
/// a share under its floor takes the floor and the rest is shared again.
fn track_widths(tracks: &[Track], width: f32, gap: f32) -> Vec<f32> {
    let mut free = width - gap * tracks.len().saturating_sub(1) as f32;
    let mut widths: Vec<Option<f32>> = tracks
        .iter()
        .map(|track| match track {
            Track::Fixed(size) => {
                free -= size;
                Some(*size)
            }
            Track::Share(..) => None,
        })
        .collect();
    loop {
        let shares: f32 = tracks
            .iter()
            .zip(&widths)
            .filter(|(_, width)| width.is_none())
            .map(|(track, _)| if let Track::Share(share, _) = track { *share } else { 0.0 })
            .sum();
        let floored = tracks.iter().zip(widths.iter_mut()).find_map(|(track, width)| match track {
            Track::Share(share, floor) if width.is_none() && free.max(0.0) * share / shares < *floor => {
                *width = Some(*floor);
                Some(*floor)
            }
            _ => None,
        });
        match floored {
            Some(floor) => free -= floor,
            None => {
                return tracks
                    .iter()
                    .zip(widths)
                    .map(|(track, width)| match (track, width) {
                        (_, Some(width)) => width,
                        (Track::Share(share, _), None) => free.max(0.0) * share / shares,
                        (Track::Fixed(size), None) => *size,
                    })
                    .collect();
            }
        }
    }
}

/// `.imp-list`: a bordered box whose rows scroll past `LIST_HEIGHT`.
fn list_frame(ui: &mut egui::Ui, id: &str, rows: impl FnOnce(&mut egui::Ui)) {
    let theme = crate::theme::current(ui.ctx());
    egui::Frame::NONE
        .stroke(egui::Stroke::new(style::STROKE_THIN, theme.border.color32()))
        .corner_radius(egui::CornerRadius::same(style::RADIUS_M))
        .show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt(id).max_height(LIST_HEIGHT).auto_shrink([false, true]).show(
                ui,
                |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                    rows(ui);
                },
            );
        });
}

/// One `.imp-row`: 36 px, 12 px at the sides, a line under all but the
/// last. Returns the cells, one per track.
fn list_row(ui: &mut egui::Ui, tracks: &[Track], last: bool) -> Vec<egui::Rect> {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_HEIGHT), egui::Sense::hover());
    if !last {
        let border = crate::theme::current(ui.ctx()).border.color32();
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            egui::Stroke::new(style::STROKE_THIN, border),
        );
    }
    let inner = rect.shrink2(egui::vec2(style::SPACE_3, 0.0));
    let mut left = inner.left();
    track_widths(tracks, inner.width(), style::SPACE_2)
        .into_iter()
        .map(|width| {
            let cell = egui::Rect::from_min_max(
                egui::pos2(left, rect.top()),
                egui::pos2(left + width, rect.bottom()),
            );
            left += width + style::SPACE_2;
            cell
        })
        .collect()
}

/// Lays `content` out inside `rect`, centred on the row, from the left
/// (`Min`), centred or from the right (`Max`); what does not fit is cut.
fn cell(ui: &mut egui::Ui, rect: egui::Rect, align: egui::Align, content: impl FnOnce(&mut egui::Ui)) {
    let layout = match align {
        egui::Align::Max => egui::Layout::right_to_left(egui::Align::Center),
        egui::Align::Center => egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
        egui::Align::Min => egui::Layout::left_to_right(egui::Align::Center),
    };
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing = egui::vec2(6.0, 0.0);
    content(&mut child);
}

fn source_name(source: Source) -> String {
    match source {
        Source::SshConfig => t!("import-source-ssh-config"),
        Source::Remmina => t!("import-source-remmina"),
        Source::MRemoteNg => t!("import-source-mremoteng"),
        Source::Putty => t!("import-source-putty"),
        Source::MobaXterm => t!("import-source-mobaxterm"),
        Source::Csv => t!("import-source-csv"),
    }
}

/// What "Procurar…" asks for: the default of each source, a folder of
/// sessions or the file of a program; PuTTY on Windows keeps its sessions
/// in the registry, exported to a `.reg` file.
fn source_pick(source: Source) -> PathPick {
    match source {
        Source::SshConfig => PathPick::File(&[]),
        Source::Remmina => PathPick::Folder,
        Source::MRemoteNg => PathPick::File(&["xml"]),
        Source::Putty if cfg!(windows) => PathPick::File(&["reg"]),
        Source::Putty => PathPick::Folder,
        Source::MobaXterm => PathPick::File(&["ini"]),
        Source::Csv => PathPick::File(&["csv"]),
    }
}

fn source_from(source: Source) -> String {
    match source {
        Source::SshConfig => t!("import-from-ssh-config"),
        Source::Remmina => t!("import-from-remmina"),
        Source::MRemoteNg => t!("import-from-mremoteng"),
        Source::Putty => t!("import-from-putty"),
        Source::MobaXterm => t!("import-from-mobaxterm"),
        Source::Csv => t!("import-from-csv"),
    }
}

fn source_what(source: Source) -> String {
    match source {
        Source::SshConfig => t!("import-source-ssh-config-what"),
        Source::Remmina => t!("import-source-remmina-what"),
        Source::MRemoteNg => t!("import-source-mremoteng-what"),
        Source::Putty => t!("import-source-putty-what"),
        Source::MobaXterm => t!("import-source-mobaxterm-what"),
        Source::Csv => t!("import-source-csv-what"),
    }
}

fn field_name(field: Field) -> String {
    match field {
        Field::Ignore => t!("import-field-ignore"),
        Field::Name => t!("import-field-name"),
        Field::Host => t!("import-field-host"),
        Field::Port => t!("import-field-port"),
        Field::User => t!("import-field-user"),
        Field::Group => t!("import-field-group"),
        Field::Tags => t!("import-field-tags"),
        Field::Services => t!("import-field-services"),
    }
}

fn duplicate_name(how: OnDuplicate) -> String {
    match how {
        OnDuplicate::Skip => t!("import-dup-skip"),
        OnDuplicate::Update => t!("import-dup-update"),
        OnDuplicate::Copy => t!("import-dup-copy"),
    }
}

fn duplicate_all_name(how: OnDuplicate) -> String {
    match how {
        OnDuplicate::Skip => t!("import-dup-all-skip"),
        OnDuplicate::Update => t!("import-dup-all-update"),
        OnDuplicate::Copy => t!("import-dup-all-copy"),
    }
}

fn why(protocol: &Protocol) -> String {
    match protocol {
        Protocol::Unsupported(name) => t!("import-why-unsupported", protocol = name.clone()),
        Protocol::Wildcard => t!("import-why-wildcard"),
        Protocol::Defaults => t!("import-why-defaults"),
        Protocol::Ssh | Protocol::Vnc => t!("import-why-no-host"),
    }
}

fn services_text(services: Services) -> String {
    [(services.sftp, "SFTP"), (services.vnc, "VNC"), (services.ssh, "SSH")]
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, name)| *name)
        .collect::<Vec<_>>()
        .join(" · ")
}

pub enum BulkAction {
    Close,
    Create(Vec<Connection>, String),
}

/// "Várias conexões": a range of IPs, a name pattern, group, services.
pub struct BulkForm {
    from: String,
    to: String,
    pattern: String,
    start: String,
    folder: String,
    services: Services,
    user: String,
    tags: String,
}

impl BulkForm {
    pub fn new(folder: String) -> Self {
        Self {
            from: String::new(),
            to: String::new(),
            pattern: "servidor-{n}".into(),
            start: "01".into(),
            folder,
            services: Services { sftp: true, vnc: true, ssh: true },
            user: String::new(),
            tags: String::new(),
        }
    }

    pub fn ui(&mut self, ctx: &egui::Context, catalog: &Catalog) -> Option<BulkAction> {
        let mut action = None;
        let range = import::ip_range(&self.from, &self.to);
        let planned: Vec<(String, String, Option<String>)> = range
            .as_ref()
            .map(|list| {
                list.iter()
                    .enumerate()
                    .map(|(index, ip)| {
                        let host = ip.to_string();
                        let duplicate = import::duplicate_of(
                            catalog,
                            &host,
                            self.services,
                            catalog::DEFAULT_SSH_PORT,
                            catalog::DEFAULT_VNC_PORT,
                        );
                        (import::bulk_name(&self.pattern, &self.start, index), host, duplicate)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let new = planned.iter().filter(|(_, _, duplicate)| duplicate.is_none()).count();
        let modal = components::dialog(ctx, egui::Id::unique("bulk-form"), WIDTH, |ui| {
            if components::dialog_header(ui, crate::icons::Icon::Many, &t!("bulk-title"), None, true) {
                action = Some(BulkAction::Close);
            }
            components::dialog_body(ui, |ui| {
                form_grid(ui, "bulk-grid", |ui| {
                    ui.label(t!("bulk-range"));
                    ui.horizontal(|ui| {
                        components::field(
                            ui,
                            egui::TextEdit::singleline(&mut self.from)
                                .hint_text("192.0.2.10")
                                .desired_width(150.0),
                            None,
                        );
                        ui.weak(t!("bulk-to"));
                        components::field(
                            ui,
                            egui::TextEdit::singleline(&mut self.to)
                                .hint_text("192.0.2.20")
                                .desired_width(150.0),
                            None,
                        );
                    });
                    ui.end_row();
                    ui.label(t!("bulk-name"));
                    ui.horizontal(|ui| {
                        components::field(
                            ui,
                            egui::TextEdit::singleline(&mut self.pattern).desired_width(180.0),
                            None,
                        );
                        ui.weak(t!("bulk-start"));
                        components::field(
                            ui,
                            egui::TextEdit::singleline(&mut self.start).desired_width(72.0),
                            None,
                        );
                    });
                    ui.end_row();
                    ui.label(t!("bulk-group"));
                    let shown = if self.folder.is_empty() {
                        t!("import-top")
                    } else {
                        catalog.folder_label(&self.folder)
                    };
                    let wide = ui.available_width() - style::SPACE_4;
                    egui::ComboBox::from_id_salt("bulk-folder").width(wide).selected_text(shown).show_ui(
                        ui,
                        |ui| {
                            ui.selectable_value(&mut self.folder, String::new(), t!("import-top"));
                            for folder in catalog.folders.iter().filter(|folder| !catalog.read_only(folder)) {
                                ui.selectable_value(
                                    &mut self.folder,
                                    folder.clone(),
                                    catalog.folder_label(folder),
                                );
                            }
                        },
                    );
                    ui.end_row();
                    ui.label(t!("bulk-services"));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = style::SPACE_2;
                        let width = ((ui.available_width() - 2.0 * style::SPACE_2) / 3.0).max(80.0);
                        for (name, on) in [
                            ("SFTP", &mut self.services.sftp),
                            ("VNC", &mut self.services.vnc),
                            ("SSH", &mut self.services.ssh),
                        ] {
                            service_box(ui, name, on, width);
                        }
                    });
                    ui.end_row();
                    ui.label(t!("bulk-credential"));
                    ui.horizontal(|ui| {
                        components::field(
                            ui,
                            egui::TextEdit::singleline(&mut self.user).desired_width(160.0),
                            None,
                        );
                        ui.weak(t!("bulk-user-hint"));
                    });
                    ui.end_row();
                    ui.label(t!("bulk-tags"));
                    components::field(
                        ui,
                        egui::TextEdit::singleline(&mut self.tags)
                            .hint_text(t!("bulk-tags-hint"))
                            .desired_width(f32::INFINITY),
                        None,
                    );
                    ui.end_row();
                });
                let danger = crate::theme::current(ui.ctx()).danger.color32();
                let warn = crate::theme::current(ui.ctx()).warn.color32();
                match &range {
                    Err(_) if self.from.trim().is_empty() || self.to.trim().is_empty() => {}
                    Err(error) => {
                        let text = match error {
                            RangeError::Network => t!("bulk-error-network"),
                            RangeError::Order => t!("bulk-error-order"),
                            RangeError::TooMany => t!("bulk-error-too-many"),
                        };
                        ui.colored_label(danger, text);
                    }
                    Ok(_) if !self.services.any() => {
                        ui.colored_label(danger, t!("bulk-error-service"));
                    }
                    Ok(_) => {
                        components::note(
                            ui,
                            &t!(
                                "bulk-summary",
                                total = planned.len(),
                                new = new,
                                duplicates = planned.len() - new
                            ),
                        );
                        let weak = crate::theme::current(ui.ctx()).text_weak.color32();
                        list_frame(ui, "bulk-rows", |ui| {
                            for (index, (name, host, duplicate)) in planned.iter().enumerate() {
                                let cells = list_row(ui, &BULK_TRACKS, index + 1 == planned.len());
                                cell(ui, cells[0], egui::Align::Min, |ui| {
                                    let strong = crate::theme::current(ui.ctx()).text_strong.color32();
                                    let name =
                                        caption(name).font(style::strong(style::TEXT_CAPTION)).color(strong);
                                    ui.add(egui::Label::new(name).truncate());
                                });
                                cell(ui, cells[1], egui::Align::Min, |ui| {
                                    ui.add(egui::Label::new(caption(host).monospace()).truncate());
                                });
                                cell(ui, cells[2], egui::Align::Max, |ui| {
                                    let text = match duplicate {
                                        Some(id) => caption(t!(
                                            "bulk-exists",
                                            name =
                                                catalog.get(id).map(|c| c.name.clone()).unwrap_or_default()
                                        ))
                                        .color(warn),
                                        None => caption(t!("import-new")).color(weak),
                                    };
                                    ui.add(egui::Label::new(text).truncate());
                                });
                            }
                        });
                    }
                }
            });
            let ready = new > 0 && self.services.any();
            components::dialog_footer(
                ui,
                |_| {},
                |ui| {
                    if ui.add(components::button(t!("app-cancel"))).clicked() {
                        action = Some(BulkAction::Close);
                    }
                    if ui.add_enabled(ready, components::primary(t!("bulk-create", count = new))).clicked() {
                        let tags = catalog::parse_tags(&self.tags);
                        let created = planned
                            .iter()
                            .filter(|(_, _, duplicate)| duplicate.is_none())
                            .map(|(name, host, _)| {
                                let mut connection = Connection::new();
                                connection.name = name.clone();
                                connection.host = host.clone();
                                connection.folder = self.folder.clone();
                                connection.tags = tags.clone();
                                connection.services = self.services;
                                connection.ssh.user = self.user.trim().to_string();
                                connection.vnc.tunnel = self.services.uses_ssh_login() && self.services.vnc;
                                connection
                            })
                            .collect();
                        action = Some(BulkAction::Create(created, self.folder.clone()));
                    }
                },
            );
        });
        if modal.should_close() && action.is_none() {
            action = Some(BulkAction::Close);
        }
        action
    }
}

/// `.svc-pick`: a service as a bordered 36 point box with its check.
fn service_box(ui: &mut egui::Ui, name: &str, on: &mut bool, width: f32) {
    let theme = crate::theme::current(ui.ctx());
    let border = if *on { theme.accent } else { theme.border_strong };
    egui::Frame::NONE
        .stroke(egui::Stroke::new(style::STROKE_THIN, border.color32()))
        .fill(if *on { theme.selection.color32() } else { egui::Color32::TRANSPARENT })
        .corner_radius(style::RADIUS_M)
        .inner_margin(egui::Margin::symmetric(10, 0))
        .show(ui, |ui| {
            ui.set_width(width - 20.0 - 2.0);
            ui.set_height(ROW_HEIGHT - 2.0);
            ui.centered_and_justified(|ui| {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.checkbox(on, egui::RichText::new(name).color(theme.text_strong.color32()));
                });
            });
        });
}

/// Writes the CSV template in `dir` under a free name: a template saved
/// before may already hold the sheet someone filled in.
fn save_template(dir: &Path) -> Result<PathBuf, String> {
    let path = catalog::free_path(dir, "modelo-trinect.csv");
    catalog::write_atomically(&path, import::CSV_TEMPLATE)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_template_does_not_overwrite_the_first() {
        let dir = std::env::temp_dir().join(format!("trinect-template-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = save_template(&dir).unwrap();
        std::fs::write(&first, "Nome;Host\nPDV 1;192.0.2.1\n").unwrap();
        let second = save_template(&dir).unwrap();
        assert_ne!(first, second);
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "Nome;Host\nPDV 1;192.0.2.1\n");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), import::CSV_TEMPLATE);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn preview_tracks_match_the_mockup_row() {
        // 760 px dialog, 24 px body sides, 1 px border, 12 px row sides.
        let widths = track_widths(&PREVIEW_TRACKS, 686.0, style::SPACE_2);
        // 1.3fr of the 482 px left would be 169, under the 210 floor.
        let expected = [20.0, 158.67, 120.0, 24.0, 113.33, 210.0];
        assert!(widths.iter().zip(expected).all(|(width, want)| (width - want).abs() < 0.01), "{widths:?}");
    }

    fn frame(run: impl FnMut(&mut egui::Ui)) -> egui::FullOutput {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 900.0))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, run);
        output.textures_delta.clear();
        output
    }

    #[test]
    fn picking_csv_keeps_the_source_step_height() {
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let height = |source: Source| {
            let mut wizard = ImportWizard::new(source);
            let mut height = 0.0;
            frame(|ui| {
                ui.set_width(WIDTH);
                height = ui.scope(|ui| wizard.source_ui(ui, runtime.handle())).response.rect.height();
            });
            height
        };
        let ssh = height(Source::SshConfig);
        assert!(ssh > 0.0);
        for source in Source::ALL {
            assert_eq!(height(source), ssh, "{source:?}");
        }
    }

    #[test]
    fn a_long_name_leaves_its_tag_whole() {
        let output = frame(|ui| {
            let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(160.0, ROW_HEIGHT));
            cell(ui, rect, egui::Align::Min, |ui| {
                tagged_label(
                    ui,
                    caption("Estação de atendimento 302 da filial 117"),
                    Some(caption("· juntou SSH e VNC")),
                );
            });
        });
        let texts: Vec<(String, bool, f32)> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.job.text.clone(),
                    text.galley.elided,
                    text.visual_bounding_rect().right(),
                )),
                _ => None,
            })
            .collect();
        let tag = texts.iter().find(|(text, ..)| text.contains("juntou")).expect("the tag is drawn");
        assert!(!tag.1 && tag.2 <= 160.5, "{texts:?}");
        assert!(texts.iter().any(|(text, elided, _)| text.starts_with("Estação") && *elided), "{texts:?}");
    }

    #[test]
    fn shares_split_evenly_without_floors() {
        assert_eq!(track_widths(&BULK_TRACKS, 528.0, 8.0), [196.0, 120.0, 196.0]);
    }
}
