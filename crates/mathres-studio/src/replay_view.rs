use eframe::egui::{self, ComboBox, ScrollArea, Ui};
use mathres_core::{replay, Experiment, Project, Result};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

#[derive(Default)]
pub struct ReplayView {
    experiment: String,
    history: Vec<replay::Replay>,
    compared: usize,
    selected: usize,
    approval: Option<(Experiment, replay::Plan)>,
    active: Option<Active>,
    message: Option<String>,
}

struct Active {
    cancel: Arc<AtomicBool>,
    receive: mpsc::Receiver<Result<replay::Replay>>,
}

pub fn ui(view: &mut ReplayView, project: &Project, experiment: &Experiment, ui: &mut Ui) {
    ui.collapsing("Experiment replay", |ui| {
        if view.experiment != experiment.id {
            view.experiment.clone_from(&experiment.id);
            view.approval = None;
            reload(view, project);
        }
        if let Some(active) = &view.active {
            match active.receive.try_recv() {
                Ok(result) => {
                    view.active = None;
                    reload(view, project);
                    if let Err(error) = result {
                        view.message = Some(error.to_string());
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        if ui.button("Stop replay").clicked() {
                            active.cancel.store(true, Ordering::Relaxed);
                        }
                    });
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    view.active = None;
                    view.message = Some("The replay worker exited early.".into());
                }
            }
        }
        if ui.add_enabled(view.active.is_none(), egui::Button::new("Review replay command")).clicked() {
            match replay::plan(project, experiment) {
                Ok(plan) => {
                    view.approval = Some((experiment.clone(), plan));
                    view.message = None;
                }
                Err(error) => view.message = Some(error.to_string()),
            }
        }
        if let Some((record, plan)) = &view.approval {
            ui.label("This runs the listed program on this computer.");
            ui.monospace(format!("{}", serde_json::json!(plan.recipe.argv)));
            ui.label(plan.directory.display().to_string());
            let run = ui.button("Run this command").clicked();
            let cancel = ui.button("Cancel replay").clicked();
            if run {
                let execution = (project.clone(), record.clone(), plan.clone());
                let context = ui.ctx().clone();
                let cancel = Arc::new(AtomicBool::new(false));
                let worker_cancel = cancel.clone();
                let (send, receive) = mpsc::channel();
                view.active = Some(Active { cancel, receive });
                view.approval = None;
                std::thread::spawn(move || {
                    let (project, record, plan) = execution;
                    let _ = send.send(replay::execute(&project, &record, &plan, &worker_cancel));
                    context.request_repaint();
                });
            } else if cancel {
                view.approval = None;
            }
        }
        if let Some(error) = &view.message {
            ui.colored_label(crate::theme::color(mathres_core::Tone::Red), error);
        }
        if view.history.is_empty() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (label, selected) in [("Replay", &mut view.selected), ("Compare with", &mut view.compared)] {
                ComboBox::from_label(label).selected_text(replay_label(&view.history[*selected])).show_ui(ui, |ui| {
                    for (index, replay) in view.history.iter().enumerate() {
                        ui.selectable_value(selected, index, replay_label(replay));
                    }
                });
            }
        });
        let new = &view.history[view.selected];
        let old = &view.history[view.compared];
        let same = view.selected == view.compared;
        if !same
            && (old.inputs != new.inputs
                || old.seeds != new.seeds
                || old.parameters != new.parameters
                || old.recipe != new.recipe)
        {
            ui.weak("The recorded inputs, parameters, seeds, or recipe differ between these replays.");
        }
        if !new.recipe.expected.is_empty() {
            ui.label(format!("Expected: {}", new.recipe.expected));
        }
        let outputs: BTreeSet<_> = old.outputs.keys().chain(new.outputs.keys()).collect();
        for path in outputs {
            ui.collapsing(path, |ui| {
                let a = if same { new.before.get(path) } else { old.outputs.get(path) }.and_then(Option::as_ref);
                let b = new.outputs.get(path).and_then(Option::as_ref);
                let digest = |preview: Option<&replay::Preview>| preview.map(|item| item.hash.clone());
                ui.small(if digest(a) == digest(b) { "Unchanged" } else { "Changed" });
                ui.columns(2, |columns| {
                    for (ui, (name, preview)) in columns
                        .iter_mut()
                        .zip([(if same { "Before replay" } else { "Comparison replay" }, a), ("After replay", b)])
                    {
                        ui.strong(name);
                        match preview {
                            Some(preview) => {
                                ui.small(format!(
                                    "{} bytes · {}",
                                    preview.size,
                                    &preview.hash[..preview.hash.len().min(12)]
                                ));
                                if let Some(text) = &preview.text {
                                    preview_text(ui, name, text);
                                }
                            }
                            None => {
                                ui.weak("No file");
                            }
                        }
                    }
                });
            });
        }
        for (label, a, b) in
            [("Standard output", &old.stdout, &new.stdout), ("Standard error", &old.stderr, &new.stderr)]
        {
            ui.collapsing(label, |ui| {
                if same {
                    preview_text(ui, label, b);
                } else {
                    ui.columns(2, |columns| {
                        preview_text(&mut columns[0], "older", a);
                        preview_text(&mut columns[1], "selected", b);
                    });
                }
            });
        }
    });
}

fn reload(view: &mut ReplayView, project: &Project) {
    match replay::history(project, &view.experiment) {
        Ok(history) => {
            view.selected = 0;
            view.compared = usize::from(history.len() > 1);
            view.history = history;
            view.message = None;
        }
        Err(error) => {
            view.history.clear();
            view.message = Some(error.to_string());
        }
    }
}

fn replay_label(row: &replay::Replay) -> String {
    let status = if row.cancelled {
        "Stopped".into()
    } else {
        row.exit_code.map_or_else(|| "Terminated".into(), |code| format!("Exit {code}"))
    };
    format!("{} · {status}", row.finished)
}

fn preview_text(ui: &mut Ui, key: &str, text: &str) {
    ScrollArea::vertical().id_salt(key).max_height(240.0).show(ui, |ui| {
        ui.monospace(text);
    });
}
