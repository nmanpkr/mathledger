use crate::app::{Act, Cx};
use crate::theme;
use eframe::egui::{ComboBox, TextEdit, Ui};
use mathres_core::{bundle_review, git, snapshot, Tone};

#[derive(Default)]
pub struct CheckpointView {
    name: String,
    from: String,
    to: String,
    compared: Option<(String, String, Vec<snapshot::Event>)>,
    error: Option<String>,
    commits: Option<Vec<git::Commit>>,
    first_commit: String,
    second_commit: String,
    git_error: Option<String>,
    git_review: Option<bundle_review::Review>,
    git_worker: Option<std::sync::mpsc::Receiver<mathres_core::Result<bundle_review::Review>>>,
}

pub fn ui(cx: &mut Cx, ui: &mut Ui) {
    let view = &mut cx.v.checkpoints;
    let project = &cx.s.p;
    ui.heading("Compare Checkpoints");
    ui.collapsing("Compare Git commits", |ui| compare_git(view, project, ui));
    ui.horizontal_wrapped(|ui| {
        ui.add(TextEdit::singleline(&mut view.name).hint_text("New checkpoint name").desired_width(150.0));
        if ui.button("Save current state").clicked() {
            let name = view.name.trim();
            let existed = snapshot::checkpoints(project).iter().any(|saved| saved == name);
            if existed {
                view.error = Some("Choose a new name to keep the existing checkpoint.".into());
            } else {
                match snapshot::save_checkpoint(project, name, &cx.s.ix) {
                    Ok(()) => {
                        view.from = name.into();
                        view.name.clear();
                        view.error = None;
                    }
                    Err(error) => view.error = Some(error.to_string()),
                }
            }
        }
    });
    let names = snapshot::checkpoints(project);
    ui.horizontal_wrapped(|ui| {
        ui.label("From");
        ComboBox::from_id_salt("from")
            .selected_text(if view.from.is_empty() { "Choose checkpoint" } else { &view.from })
            .show_ui(ui, |ui| {
                for name in &names {
                    ui.selectable_value(&mut view.from, name.clone(), name);
                }
            });
        ui.label("To");
        ComboBox::from_id_salt("to")
            .selected_text(if view.to.is_empty() { "Current project" } else { &view.to })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut view.to, String::new(), "Current project");
                for name in &names {
                    ui.selectable_value(&mut view.to, name.clone(), name);
                }
            });
        if ui.add_enabled(!view.from.is_empty(), eframe::egui::Button::new("Compare")).clicked() {
            let compare = || {
                let from = snapshot::load_checkpoint(project, &view.from)?;
                let to = if view.to.is_empty() {
                    snapshot::Snapshot::take(&cx.s.ix)
                } else {
                    snapshot::load_checkpoint(project, &view.to)?
                };
                Ok::<_, mathres_core::Error>((from.at.clone(), to.at.clone(), snapshot::diff(&from, &to)))
            };
            match compare() {
                Ok(changes) => {
                    view.compared = Some(changes);
                    view.error = None;
                }
                Err(error) => view.error = Some(error.to_string()),
            }
        }
    });
    if let Some(error) = &view.error {
        ui.colored_label(theme::color(Tone::Red), error);
    }
    if let Some((from, to, changes)) = &view.compared {
        ui.separator();
        ui.strong(format!("{} changes · {from} → {to}", changes.len()));
        for event in changes {
            ui.horizontal_wrapped(|ui| {
                if cx.s.ix.get(&event.id).is_some() {
                    if ui.link(&event.title).clicked() {
                        cx.acts.push(Act::Select(event.id.clone()));
                    }
                } else {
                    ui.label(&event.title);
                }
                ui.small(&event.change);
                if !event.from.is_empty() || !event.to.is_empty() {
                    ui.small(format!("{} → {}", event.from, event.to));
                }
            });
        }
    }
}

fn compare_git(view: &mut CheckpointView, project: &mathres_core::Project, ui: &mut Ui) {
    if view.commits.is_none() || ui.small_button("Refresh commits").clicked() {
        view.commits = Some(match git::log(&project.root, None, 100) {
            Ok(commits) => {
                view.git_error = None;
                commits
            }
            Err(error) => {
                view.git_error = Some(error.to_string());
                vec![]
            }
        });
    }
    let commits = view.commits.as_deref().unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        for (label, selected) in [("From commit", &mut view.first_commit), ("To commit", &mut view.second_commit)] {
            let title =
                commits.iter().find(|commit| commit.hash == *selected).map_or(label, |commit| commit.subject.as_str());
            ComboBox::from_id_salt(label).selected_text(title).width(210.0).truncate().show_ui(ui, |ui| {
                for commit in commits {
                    let short = commit.hash.get(..8).unwrap_or(&commit.hash);
                    ui.selectable_value(selected, commit.hash.clone(), format!("{short} {}", commit.subject));
                }
            });
        }
        let enabled = !view.first_commit.is_empty() && !view.second_commit.is_empty() && view.git_worker.is_none();
        if ui.add_enabled(enabled, eframe::egui::Button::new("Compare commits")).clicked() {
            let (first, second, project) = (view.first_commit.clone(), view.second_commit.clone(), project.clone());
            let (send, receive) = std::sync::mpsc::channel();
            let context = ui.ctx().clone();
            view.git_review = None;
            view.git_error = None;
            view.git_worker = Some(receive);
            std::thread::spawn(move || {
                let _ = send.send(git::compare_project(&project, &first, &second));
                context.request_repaint();
            });
        }
    });
    if let Some(worker) = &view.git_worker {
        match worker.try_recv() {
            Ok(Ok(review)) => {
                view.git_review = Some(review);
                view.git_worker = None;
            }
            Ok(Err(error)) => {
                view.git_error = Some(error.to_string());
                view.git_worker = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ui.spinner();
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                view.git_error = Some("The Git comparison ended early.".into());
                view.git_worker = None;
            }
        }
    }
    if let Some(error) = &view.git_error {
        ui.colored_label(theme::color(Tone::Red), error);
    }
    let Some(review) = &view.git_review else { return };
    ui.label(format!("{} changed records", review.changes.len()));
    for issue in &review.issues {
        ui.colored_label(theme::color(Tone::Yellow), issue);
    }
    for change in &review.changes {
        let status = match change.presence {
            bundle_review::Presence::IncomingOnly => "Added",
            bundle_review::Presence::LocalOnly => "Removed",
            bundle_review::Presence::Changed => "Changed",
        };
        ui.push_id(&change.id, |ui| {
            ui.collapsing(format!("{status} · {} ({})", change.title, change.id), |ui| {
                if change.proof_changed {
                    ui.strong("Attached proof differs");
                }
                for field in &change.fields {
                    ui.collapsing(&field.name, |ui| {
                        ui.columns(2, |columns| {
                            for (ui, (label, value)) in
                                columns.iter_mut().zip([("From", &field.local), ("To", &field.incoming)])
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
}
