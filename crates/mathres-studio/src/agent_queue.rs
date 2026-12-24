use crate::{app::Cx, theme};
use eframe::egui::{self, ComboBox, ScrollArea, TextEdit, Ui};
use mathres_core::{
    agent_tasks::{self, Brief, Status, Task, Update},
    Project, Tone,
};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Queue {
    tasks: Vec<Task>,
    errors: Vec<String>,
    refreshed: Option<Instant>,
    filter: Option<Status>,
    selected: Option<String>,
    draft: Option<Brief>,
    paths: String,
    update: Option<(usize, Update)>,
    confirmed: bool,
    feedback: Option<(String, bool)>,
}

impl Queue {
    pub fn has_draft(&self) -> bool {
        self.draft.is_some()
    }

    pub fn draft_task(&mut self, brief: Brief) {
        self.paths = brief.paths.join("\n");
        self.draft = Some(brief);
        self.feedback = None;
    }

    fn refresh(&mut self, project: &Project, ui: &Ui) {
        let interval = Duration::from_millis(650);
        if self.refreshed.is_none_or(|last| last.elapsed() >= interval) {
            self.refreshed = Some(Instant::now());
            match agent_tasks::list(project) {
                Ok((tasks, errors)) => {
                    self.tasks = tasks;
                    self.errors = errors;
                }
                Err(error) => self.errors = vec![error.to_string()],
            }
        }
        ui.ctx().request_repaint_after(interval);
    }
}

pub fn ui(cx: &mut Cx, ui: &mut Ui) {
    let view = &mut cx.v.agent_queue;
    let project = &cx.s.p;
    view.refresh(project, ui);
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.heading("Agent task queue");
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!view.has_draft(), egui::Button::new("New agent task")).clicked() {
                view.draft_task(Brief::default());
            }
            if ui.button("Update project AGENTS.md").clicked() {
                view.feedback = Some(match project.install_agents_section() {
                    Ok(r) => (format!("Updated the MathLedger instructions in AGENTS.md.{}", if r == mathres_core::project::ProtocolRefresh::KeptEdited { " .mathres/AGENT_PROTOCOL.md was edited by someone, so it was left as it is." } else { "" }), false),
                    Err(error) => (error.to_string(), true),
                });
            }
            ComboBox::from_label("Queue status")
                .selected_text(view.filter.map_or("All statuses", Status::label))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut view.filter, None, "All statuses");
                    for status in Status::ALL {
                        ui.selectable_value(&mut view.filter, Some(status), status.label());
                    }
                });
        });
        for error in &view.errors {
            ui.colored_label(theme::color(Tone::Red), error);
        }
        if let Some((message, error)) = &view.feedback {
            if *error {
                ui.colored_label(theme::color(Tone::Red), message);
            } else {
                ui.label(message);
            }
        }
        if let Some(brief) = &mut view.draft {
            ui.separator();
            ui.strong("Publish a task");
            field(ui, "Task title", &mut brief.title, 1);
            field(ui, "Objective", &mut brief.objective, 3);
            field(ui, "Relevant paths (one per line)", &mut view.paths, 2);
            field(ui, "Constraints", &mut brief.constraints, 2);
            field(ui, "Acceptance criteria", &mut brief.acceptance, 3);
            if !brief.context.is_empty() {
                ui.collapsing("Attached context handoff", |ui| {
                    field(ui, "Context handoff text", &mut brief.context, 8);
                });
            }
            let (publish, cancel) = ui
                .horizontal_wrapped(|ui| {
                    (ui.button("Publish task").clicked(), ui.button("Cancel publication").clicked())
                })
                .inner;
            if cancel {
                view.draft = None;
            } else if publish {
                brief.paths = view.paths.lines().map(str::to_owned).collect();
                match agent_tasks::publish(project, brief.clone()) {
                    Ok(task) => {
                        view.selected = Some(task.id);
                        view.draft = None;
                        view.filter = None;
                        view.update = None;
                        view.refreshed = None;
                        view.feedback = Some(("Task published and ready for pickup.".into(), false));
                        ui.ctx().request_repaint();
                    }
                    Err(error) => view.feedback = Some((error.to_string(), true)),
                }
            }
        }
        ui.separator();
        let mut has_tasks = false;
        for task in view.tasks.iter().filter(|task| view.filter.is_none_or(|filter| task.status == filter)) {
            has_tasks = true;
            ui.push_id(&task.id, |ui| {
                if ui
                    .selectable_label(
                        view.selected.as_ref() == Some(&task.id),
                        format!("{} · {}", task.status.label(), task.brief.title),
                    )
                    .clicked()
                {
                    view.selected = Some(task.id.clone());
                    view.update = None;
                    view.confirmed = false;
                }
            });
        }
        if !has_tasks {
            ui.weak("No tasks match this status.");
        }
        if view.draft.is_none() {
            if let Some(task) = view.tasks.iter().find(|task| view.selected.as_ref() == Some(&task.id)).cloned() {
                task_detail(view, project, ui, &task);
            }
        }
    });
}

fn task_detail(view: &mut Queue, project: &Project, ui: &mut Ui, task: &Task) {
    ui.separator();
    ui.heading(&task.brief.title);
    ui.label(format!("{} · {}", task.status.label(), task.id));
    ui.horizontal_wrapped(|ui| {
        if ui.button("Copy agent prompt").clicked() {
            ui.ctx().copy_text(task.prompt());
            view.feedback = Some(("Agent prompt copied.".into(), false));
        }
        for (status, label) in [
            (Status::InProgress, "Mark in progress"),
            (Status::Blocked, "Mark blocked"),
            (Status::Complete, if task.status == Status::Complete { "Add follow-up" } else { "Mark complete" }),
        ] {
            if (task.status != Status::Complete || status == Status::Complete)
                && ui.add_enabled(view.update.is_none(), egui::Button::new(label)).clicked()
            {
                view.update = Some((task.revision(), Update { status, ..Default::default() }));
                view.confirmed = false;
                view.feedback = None;
            }
        }
    });
    ui.label(&task.brief.objective);
    if !task.brief.paths.is_empty() {
        ui.strong("Relevant paths");
        for path in &task.brief.paths {
            ui.monospace(path);
        }
    }
    if !task.brief.constraints.is_empty() {
        ui.strong("Constraints");
        ui.label(&task.brief.constraints);
    }
    ui.strong("Acceptance criteria");
    ui.label(&task.brief.acceptance);
    if !task.brief.context.is_empty() {
        ui.collapsing("Attached context handoff", |ui| {
            ui.add(egui::Label::new(&task.brief.context).selectable(true));
        });
    }
    if let Some((revision, update)) = &mut view.update {
        ui.separator();
        ui.strong(update.status.label());
        let stale = *revision != task.revision();
        if stale {
            ui.colored_label(
                theme::color(Tone::Yellow),
                "This task changed while you were writing. Review the updates below.",
            );
            if ui.button("Use latest revision").clicked() {
                *revision = task.revision();
                view.confirmed = false;
            }
        }
        field(ui, "Where the work landed", &mut update.work, 2);
        field(ui, "What you verified", &mut update.verified, 2);
        if update.status != Status::Complete {
            field(ui, "Required work remaining or blockers", &mut update.remaining, 2);
        }
        field(ui, "Optional follow-up", &mut update.follow_up, 2);
        field(ui, "Notes", &mut update.notes, 2);
        let completion = update.status == Status::Complete && task.status != Status::Complete;
        if completion {
            ui.checkbox(&mut view.confirmed, "Acceptance criteria are met");
        }
        let (save, cancel) = ui
            .horizontal_wrapped(|ui| {
                (
                    ui.add_enabled(!stale && (!completion || view.confirmed), egui::Button::new("Save queue update"))
                        .clicked(),
                    ui.button("Cancel update").clicked(),
                )
            })
            .inner;
        if cancel {
            view.update = None;
        } else if save {
            match agent_tasks::update(project, &task.id, update.clone(), Some(*revision)) {
                Ok(_) => {
                    view.update = None;
                    view.refreshed = None;
                    ui.ctx().request_repaint();
                }
                Err(error) => view.feedback = Some((error.to_string(), true)),
            }
        }
    }
    for update in task.updates.iter().rev() {
        ui.separator();
        ui.strong(format!("{} · {}", update.status.label(), update.at));
        for (label, text) in [
            ("Work landed", &update.work),
            ("Verified", &update.verified),
            ("Required work remaining", &update.remaining),
            ("Optional follow-up", &update.follow_up),
            ("Notes", &update.notes),
        ] {
            if !text.trim().is_empty() {
                ui.small(label);
                ui.label(text);
            }
        }
    }
}

fn field(ui: &mut Ui, name: &str, value: &mut String, rows: usize) {
    let label = ui.label(name);
    let field = if rows == 1 { TextEdit::singleline(value) } else { TextEdit::multiline(value).desired_rows(rows) };
    ui.add(field.desired_width(f32::INFINITY)).labelled_by(label.id);
}
