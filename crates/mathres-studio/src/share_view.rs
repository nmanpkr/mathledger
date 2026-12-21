use crate::app::Cx;
use crate::theme;
use eframe::egui::{self, ScrollArea, TextEdit, Ui};
use mathres_core::{bundle, bundle_review, Project, Tone};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Default)]
pub struct ShareView {
    incoming: Option<PathBuf>,
    incoming_review: Option<bundle_review::Review>,
    incoming_worker: Option<Receiver<mathres_core::Result<bundle_review::Review>>>,
    incoming_error: Option<String>,
    incoming_apply: Option<Receiver<mathres_core::Result<String>>>,
    incoming_applied: Vec<String>,
    incoming_replace: std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
    plan: Option<bundle::Plan>,
    scanned: Option<bundle::Staged>,
    worker: Option<Receiver<mathres_core::Result<bundle::Staged>>>,
    parent: Option<PathBuf>,
    name: String,
    filter: String,
    folder: String,
    zip: bool,
    reviewed: bool,
    error: Option<String>,
    saved: Option<PathBuf>,
}

impl ShareView {
    fn target(&self) -> Option<PathBuf> {
        let name = self.name.trim();
        if name.is_empty() || name.contains(['/', '\\', ':']) || matches!(name, "." | "..") {
            return None;
        }
        let name =
            if self.zip && !name.to_ascii_lowercase().ends_with(".zip") { format!("{name}.zip") } else { name.into() };
        if !self.zip && name.to_ascii_lowercase().ends_with(".zip") {
            return None;
        }
        self.parent.as_ref().map(|parent| parent.join(name))
    }

    fn stage(&mut self, project: &Project, ui: &Ui) {
        let (Some(plan), Some(parent)) = (self.plan.clone(), self.parent.clone()) else { return };
        self.scanned = None;
        self.error = None;
        self.saved = None;
        self.reviewed = false;
        let project = project.clone();
        let context = ui.ctx().clone();
        let (send, recv) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(bundle::stage(&project, &plan, &parent));
            context.request_repaint();
        });
        self.worker = Some(recv);
    }
}

pub fn ui(cx: &mut Cx, ui: &mut Ui) {
    let view = &mut cx.v.share;
    let project = &cx.s.p;
    ui.heading("Share Project");
    ui.collapsing("Review an incoming bundle", |ui| incoming_review(view, project, ui));
    if let Some(worker) = &view.worker {
        match worker.try_recv() {
            Ok(result) => {
                view.worker = None;
                match result {
                    Ok(staged) => view.scanned = Some(staged),
                    Err(error) => view.error = Some(error.to_string()),
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                view.worker = None;
                view.error = Some("The staging worker exited before completing.".into());
            }
        }
    }
    if view.worker.is_some() {
        ui.spinner();
        ui.label("Copying project files, checking links, and scanning the staged copy…");
        return;
    }
    if view.plan.is_none() || ui.button("Refresh file list").clicked() {
        view.scanned = None;
        match bundle::plan(project, &cx.s.ix) {
            Ok(plan) => {
                view.error = None;
                view.plan = Some(plan);
                if view.name.is_empty() {
                    let slug = mathres_core::ids::slug(&project.manifest.title);
                    view.name = if slug.is_empty() { "mathledger-project".into() } else { format!("{slug}-share") };
                }
            }
            Err(error) => view.error = Some(error.to_string()),
        }
    }
    let mut changed = false;
    if let Some(plan) = &mut view.plan {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Required files only").clicked() {
                plan.minimum();
                changed = true;
            }
            if ui.button("Everything").clicked() {
                plan.everything();
                changed = true;
            }
            ui.label(format!(
                "{} of {} files selected",
                plan.files.values().filter(|file| file.selected).count(),
                plan.files.len()
            ));
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut view.folder)
                    .hint_text("Project-relative folder or file")
                    .desired_width(190.0),
            );
            for (label, on) in [("Include path", true), ("Exclude path", false)] {
                if ui.button(label).clicked() {
                    if plan.select_path(&view.folder, on) {
                        changed = true;
                        view.error = None;
                    } else {
                        view.error = Some(format!("No files match {}", view.folder));
                    }
                }
            }
        });
        ui.add(TextEdit::singleline(&mut view.filter).hint_text("Filter files by path or type").desired_width(235.0));
        let filter = view.filter.to_lowercase();
        let items: Vec<_> = plan
            .files
            .values_mut()
            .filter(|file| file.path.to_lowercase().contains(&filter) || file.category.to_lowercase().contains(&filter))
            .collect();
        let row_height = ui.spacing().interact_size.y;
        let mut items = items;
        ScrollArea::vertical().id_salt("share-file-list").max_height(270.0).show_rows(
            ui,
            row_height,
            items.len(),
            |ui, rows| {
                for item in &mut items[rows] {
                    ui.push_id(&item.path, |ui| {
                        let required = !item.required_by.is_empty();
                        let label = format!("{}  ·  {}", item.path, item.category);
                        let r = ui.add_enabled(!required, egui::Checkbox::new(&mut item.selected, label));
                        let r = if required {
                            r.on_disabled_hover_text(format!("Required by {}", item.required_by.join(", ")))
                        } else {
                            r
                        };
                        changed |= r.changed();
                    });
                }
            },
        );
        if !plan.missing.is_empty() {
            ui.collapsing(format!("Missing required files ({})", plan.missing.len()), |ui| {
                for missing in &plan.missing {
                    ui.label(missing);
                }
            });
        }
    }
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        if ui.button("Choose destination…").clicked() {
            if let Some(parent) = rfd::FileDialog::new().pick_folder() {
                view.parent = Some(parent);
                changed = true;
            }
        }
        if let Some(parent) = &view.parent {
            ui.label(parent.display().to_string());
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Export name");
        ui.add(TextEdit::singleline(&mut view.name).desired_width(180.0));
        ui.radio_value(&mut view.zip, false, "Folder");
        ui.radio_value(&mut view.zip, true, "ZIP");
    });
    if changed {
        view.scanned = None;
        view.reviewed = false;
        view.saved = None;
    }
    let pending = cx.s.unsaved().next().is_some();
    if pending {
        ui.label("Save project edits to include them in the export.");
    }
    if ui.add_enabled(view.target().is_some() && !pending, egui::Button::new("Stage and scan")).clicked() {
        view.stage(project, ui);
    }
    if let Some(error) = &view.error {
        ui.colored_label(theme::color(Tone::Red), error);
    }
    let target = view.target();
    if let Some(staged) = &view.scanned {
        ui.separator();
        ui.strong("Staged project opens in MathLedger");
        for warning in &staged.review.warnings {
            ui.label(warning);
        }
        if staged.review.findings.is_empty() {
            ui.label("No potential credentials found by the scan.");
        } else {
            ui.strong("Privacy review");
            for item in &staged.review.findings {
                let line = item.line.map(|line| format!(":{line}")).unwrap_or_default();
                ui.label(format!("{}{line} · {}", item.path, item.reason));
            }
            ui.checkbox(&mut view.reviewed, "I reviewed these files and want to include them");
        }
        let enabled = target.is_some() && (view.reviewed || staged.review.findings.is_empty());
        if ui.add_enabled(enabled, egui::Button::new("Export reviewed bundle")).clicked() {
            if let Some(target) = target {
                match staged.publish(&target, view.reviewed) {
                    Ok(()) => {
                        view.saved = Some(target);
                        view.scanned = None;
                        view.error = None;
                    }
                    Err(error) => view.error = Some(error.to_string()),
                }
            }
        }
    }
    if let Some(saved) = &view.saved {
        ui.label(format!("Exported to {}", saved.display()));
    }
}

fn incoming_review(view: &mut ShareView, project: &Project, ui: &mut Ui) {
    if let Some(worker) = &view.incoming_apply {
        match worker.try_recv() {
            Ok(result) => {
                view.incoming_apply = None;
                match result {
                    Ok(id) => view.incoming_applied.push(id),
                    Err(error) => view.incoming_error = Some(error.to_string()),
                }
            }
            Err(TryRecvError::Empty) => {
                ui.spinner();
                return;
            }
            Err(TryRecvError::Disconnected) => {
                view.incoming_apply = None;
                view.incoming_error = Some("Import ended early. Compare again to check the project.".into());
            }
        }
    }
    ui.horizontal_wrapped(|ui| {
        let chosen = if ui.button("Choose project folder…").clicked() {
            rfd::FileDialog::new().pick_folder()
        } else if ui.button("Choose ZIP…").clicked() {
            rfd::FileDialog::new().add_filter("MathLedger ZIP", &["zip"]).pick_file()
        } else {
            None
        };
        if let Some(path) = chosen {
            view.incoming = Some(path);
            view.incoming_review = None;
            view.incoming_worker = None;
            view.incoming_error = None;
            view.incoming_applied.clear();
            view.incoming_replace.clear();
        }
        if let Some(path) = &view.incoming {
            ui.label(path.display().to_string());
        }
        if ui
            .add_enabled(view.incoming.is_some() && view.incoming_worker.is_none(), egui::Button::new("Compare"))
            .clicked()
        {
            let Some(path) = view.incoming.clone() else { return };
            let project = project.clone();
            let context = ui.ctx().clone();
            let (send, receive) = mpsc::channel();
            view.incoming_worker = Some(receive);
            view.incoming_review = None;
            view.incoming_error = None;
            view.incoming_applied.clear();
            view.incoming_replace.clear();
            std::thread::spawn(move || {
                let result = bundle_review::compare_path(&project, &path);
                let _ = send.send(result);
                context.request_repaint();
            });
        }
    });
    if let Some(worker) = &view.incoming_worker {
        match worker.try_recv() {
            Ok(result) => {
                view.incoming_worker = None;
                match result {
                    Ok(review) => view.incoming_review = Some(review),
                    Err(error) => view.incoming_error = Some(error.to_string()),
                }
            }
            Err(TryRecvError::Empty) => {
                ui.spinner();
            }
            Err(TryRecvError::Disconnected) => {
                view.incoming_worker = None;
                view.incoming_error = Some("The comparison ended early.".into());
            }
        }
    }
    if let Some(error) = &view.incoming_error {
        ui.colored_label(theme::color(Tone::Red), error);
    }
    let Some(review) = &view.incoming_review else { return };
    let mut apply = None;
    ui.label(format!("{} · {} record differences", review.title, review.changes.len()));
    for issue in &review.issues {
        ui.colored_label(theme::color(Tone::Yellow), issue);
    }
    ScrollArea::vertical().id_salt("incoming-changes").max_height(360.0).show(ui, |ui| {
        for change in &review.changes {
            ui.push_id(&change.id, |ui| {
                ui.collapsing(format!("{} · {}", change.presence.label(), change.title), |ui| {
                    ui.monospace(&change.id);
                    if view.incoming_applied.contains(&change.id) {
                        ui.strong("Applied");
                    } else if change.presence != bundle_review::Presence::LocalOnly {
                        let label = if change.presence == bundle_review::Presence::Changed {
                            "Apply incoming version to local record"
                        } else {
                            "Add incoming record"
                        };
                        if ui.button(label).clicked() {
                            apply = Some(change.clone());
                        }
                    }
                    if change.proof_changed {
                        ui.strong("Attached proof differs");
                    }
                    if !change.files.is_empty() {
                        ui.strong("Linked files");
                        let chosen = view.incoming_replace.entry(change.id.clone()).or_default();
                        for file in &change.files {
                            ui.horizontal_wrapped(|ui| {
                                ui.monospace(&file.path);
                                if file.needs_choice() {
                                    let mut replace = chosen.contains(&file.path);
                                    if ui.checkbox(&mut replace, "Replace with incoming file").changed() {
                                        if replace {
                                            chosen.insert(file.path.clone());
                                        } else {
                                            chosen.remove(&file.path);
                                        }
                                    }
                                } else {
                                    ui.small(file.label());
                                }
                            });
                        }
                    }
                    for field in &change.fields {
                        ui.collapsing(&field.name, |ui| {
                            ui.columns(2, |columns| {
                                for (ui, (label, value)) in
                                    columns.iter_mut().zip([("Local", &field.local), ("Incoming", &field.incoming)])
                                {
                                    ui.strong(label);
                                    if let Some(value) = value {
                                        ui.monospace(
                                            value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string()),
                                        );
                                    } else {
                                        ui.weak("Absent");
                                    }
                                }
                            });
                        });
                    }
                });
            });
        }
    });
    if let (Some(change), Some(path)) = (apply, view.incoming.clone()) {
        let replace = view.incoming_replace.get(&change.id).cloned().unwrap_or_default();
        let project = project.clone();
        let context = ui.ctx().clone();
        let (send, receive) = mpsc::channel();
        view.incoming_apply = Some(receive);
        view.incoming_error = None;
        std::thread::spawn(move || {
            let result = bundle_review::apply_with_files(&project, &path, &change, &replace).map(|()| change.id);
            let _ = send.send(result);
            context.request_repaint();
        });
    }
}
