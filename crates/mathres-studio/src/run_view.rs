use crate::app::{Act, Cx, Tab};
use crate::theme;
use eframe::egui::{self, ComboBox, RichText, TextEdit, Ui};
use mathres_core::runs::{self, Event, Run};
use mathres_core::{run_promotion, Project, Tone};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct RunView {
    runs: Arc<Vec<Run>>,
    selected: Option<String>,
    refreshed: Option<Instant>,
    read_errors: Vec<String>,
    error: Option<String>,
    form: Option<RunForm>,
    update: Option<Update>,
    focus_update: bool,
    wrap_up: runs::WrapUp,
    date: Option<String>,
    focus_event: Option<String>,
}

#[derive(Default)]
struct RunForm {
    original: Option<(String, String)>,
    title: String,
    description: String,
}

#[derive(Default)]
struct Update {
    title: String,
    detail: String,
    record: String,
    blocker: String,
    changed_records: String,
    parent: Option<(String, String)>,
}

impl RunView {
    pub fn open_run(&mut self, id: String) {
        self.select(id);
        self.refreshed = None;
    }

    pub fn open_event(&mut self, run: String, event: String) {
        self.open_run(run);
        self.focus_event = Some(event);
    }

    pub fn follow_up(&mut self, run: &Run, event: &Event) {
        self.open_run(run.id.clone());
        self.form = Some(RunForm {
            title: format!("Follow up: {}", event.title),
            description: format!("From {} · {}\n\n{}", run.title, event.id, event.detail),
            original: None,
        });
    }

    fn refresh(&mut self, p: &Project, ui: &Ui) {
        let interval = Duration::from_secs(1);
        if self.refreshed.is_none_or(|last| last.elapsed() >= interval) {
            self.refreshed = Some(Instant::now());
            match runs::list(p) {
                Ok((runs, errors)) => {
                    self.runs = Arc::new(runs);
                    self.read_errors = errors;
                }
                Err(error) => self.read_errors = vec![error.to_string()],
            }
        }
        ui.ctx().request_repaint_after(interval);
    }

    fn result<T>(&mut self, result: mathres_core::Result<T>) -> Option<T> {
        match result {
            Ok(value) => {
                self.error = None;
                self.refreshed = None;
                Some(value)
            }
            Err(error) => {
                self.error = Some(error.to_string());
                None
            }
        }
    }

    fn select(&mut self, id: String) {
        if self.selected.as_ref() != Some(&id) {
            self.selected = Some(id);
            self.form = None;
            self.update = None;
            self.wrap_up = runs::WrapUp::default();
            self.error = None;
        }
    }

    fn errors(&self, ui: &mut Ui) {
        for error in self.error.iter().chain(&self.read_errors) {
            ui.colored_label(theme::color(Tone::Red), error);
        }
    }
}

pub fn run_tab(cx: &mut Cx, ui: &mut Ui) {
    let view = &mut cx.v.runs;
    let p = &cx.s.p;
    let mut promoted = None;
    view.refresh(p, ui);
    let runs = Arc::clone(&view.runs);
    let selected = runs.iter().find(|run| Some(&run.id) == view.selected.as_ref()).or_else(|| runs.first());
    let mut pick = None;
    ui.horizontal_wrapped(|ui| {
        ui.heading("Runs");
        ComboBox::from_id_salt("run-history")
            .selected_text(selected.map_or("Run history", |run| run.title.as_str()))
            .width(ui.available_width().min(245.0))
            .truncate()
            .show_ui(ui, |ui| {
                for run in runs.iter() {
                    let status = if run.stopped_at.is_some() { "Stopped" } else { "Running" };
                    if ui
                        .selectable_label(
                            selected.is_some_and(|current| current.id == run.id),
                            format!("{status} · {}", run.title),
                        )
                        .clicked()
                    {
                        pick = Some(run.id.clone());
                    }
                }
            });
        if ui.button("New run").clicked() {
            view.form = Some(RunForm::default());
            view.update = None;
            view.error = None;
        }
        if ui.button("Daily activity").clicked() {
            cx.acts.push(Act::Open(Tab::DailyActivity));
        }
    });
    let id = pick.or_else(|| selected.map(|r| r.id.clone()));
    if let Some(id) = id {
        // Defaulting to the newest run must not dismiss a form open during an external start.
        if view.selected.is_none() {
            view.selected = Some(id);
        } else {
            view.select(id);
        }
    }
    view.errors(ui);
    let run = runs.iter().find(|r| Some(&r.id) == view.selected.as_ref());
    let mut stop = false;
    if let Some(run) = &run {
        let running = run.stopped_at.is_none();
        ui.separator();
        ui.heading(&run.title);
        if !run.description.is_empty() {
            ui.label(&run.description);
        }
        ui.horizontal_wrapped(|ui| {
            let state = if running { "● Running" } else { "■ Stopped" };
            ui.colored_label(if running { theme::color(Tone::Green) } else { theme::DIM }, state);
            ui.label(format!("Started {} {}", runs::local_date(&run.started_at), runs::local_time(&run.started_at)));
            if let Some(at) = &run.stopped_at {
                ui.label(format!("Stopped {} {}", runs::local_date(at), runs::local_time(at)));
            }
            ui.small(&run.id);
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Edit details").clicked() {
                view.form = Some(RunForm {
                    original: Some((run.title.clone(), run.description.clone())),
                    title: run.title.clone(),
                    description: run.description.clone(),
                });
                view.error = None;
            }
            if running && ui.button("Stop run").on_hover_text("Close the run's log").clicked() {
                stop = true;
            }
            if !running && ui.button("Start follow-up").clicked() {
                let description = run
                    .wrap_up
                    .as_ref()
                    .map(|notes| notes.next.clone())
                    .filter(|text| !text.is_empty())
                    .unwrap_or_else(|| format!("Continue {}", run.title));
                view.form = Some(RunForm { title: format!("Follow up: {}", run.title), description, original: None });
            }
        });
        if running {
            ui.collapsing("Wrap-up (optional)", |ui| {
                for (label, field) in [
                    ("What changed?", &mut view.wrap_up.outcome),
                    ("What is still open?", &mut view.wrap_up.open),
                    ("Where should we pick up?", &mut view.wrap_up.next),
                ] {
                    let label = ui.label(label);
                    ui.add(TextEdit::multiline(field).desired_rows(2)).labelled_by(label.id);
                }
            });
        } else if let Some(notes) = &run.wrap_up {
            for (label, text) in [("Outcome", &notes.outcome), ("Still open", &notes.open), ("Next", &notes.next)] {
                if !text.is_empty() {
                    ui.strong(label);
                    ui.label(text);
                }
            }
        }
    } else if view.form.is_none() {
        ui.label("Start a run to track a research session.");
    }
    if let Some(run) = &run {
        if stop
            && view
                .result(runs::finish(p, &run.id, Some(view.wrap_up.clone()).filter(|notes| !notes.is_empty())))
                .is_some()
        {
            // Keep an unfinished update visible so the user can copy it.
            view.refresh(p, ui);
            return;
        }
    }
    if let Some(form) = &mut view.form {
        ui.separator();
        ui.strong(if form.original.is_some() { "Edit run details" } else { "New run" });
        let title = ui.label("Title");
        ui.add(TextEdit::singleline(&mut form.title)).labelled_by(title.id);
        let description = ui.label("Description (optional)");
        ui.add(TextEdit::multiline(&mut form.description).desired_rows(2)).labelled_by(description.id);
        let (submit, cancel) = ui
            .horizontal(|ui| {
                (
                    ui.button(if form.original.is_some() { "Save details" } else { "Start run" }).clicked(),
                    ui.button("Cancel").clicked(),
                )
            })
            .inner;
        if cancel {
            view.form = None;
            view.error = None;
        } else if submit {
            let result = match (&form.original, &run) {
                (Some((old_title, old_description)), Some(run)) => runs::edit(
                    p,
                    &run.id,
                    (form.title != *old_title).then_some(form.title.as_str()),
                    (form.description != *old_description).then_some(form.description.as_str()),
                ),
                (Some(_), None) => return,
                (None, _) => runs::start(p, &form.title, &form.description),
            };
            if let Some(saved) = view.result(result) {
                view.select(saved.id);
                view.form = None;
                view.refresh(p, ui);
                return;
            }
        }
    }
    let Some(run) = &run else { return };
    let running = run.stopped_at.is_none();
    ui.collapsing("Changes attributed to this run", |ui| {
        let mut any = false;
        for event in run.events.iter().filter(|event| !event.changed_records.is_empty()) {
            any = true;
            ui.horizontal_wrapped(|ui| {
                if ui.link(&event.title).clicked() {
                    view.focus_event = Some(event.id.clone());
                }
                for id in &event.changed_records {
                    if ui.link(id).clicked() {
                        cx.acts.push(Act::Select(id.clone()));
                    }
                }
            });
        }
        for record in cx.s.ix.records() {
            if run_promotion::origin(record).is_some_and(|(id, _)| id == run.id) {
                any = true;
                ui.horizontal_wrapped(|ui| {
                    ui.small("Created from update");
                    if ui.link(record.title()).clicked() {
                        cx.acts.push(Act::Open(Tab::Record(record.id().into())));
                    }
                });
            }
        }
        if !any {
            ui.weak("No edits have been attributed to this run.");
        }
    });
    ui.collapsing("Ledger changes during this run", |ui| {
        ui.weak("Journal observations in this time window.");
        let events = cx.s.d.events.iter().filter(|event| runs::contains_observation(run, &event.at));
        let mut any = false;
        for event in events {
            any = true;
            ui.horizontal_wrapped(|ui| {
                ui.small(runs::local_time(&event.at));
                if ui.link(&event.title).clicked() {
                    cx.acts.push(Act::Select(event.id.clone()));
                }
                ui.small(&event.change);
                if !event.from.is_empty() || !event.to.is_empty() {
                    ui.label(format!("{} → {}", event.from, event.to));
                }
            });
        }
        if !any {
            ui.weak("No recent journal observations in this time range.");
        }
    });
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.heading("Timeline");
        if ui.add_enabled(running && view.update.is_none(), egui::Button::new("Log update")).clicked() {
            view.update = Some(Update::default());
            view.focus_update = true;
            view.error = None;
        }
    });
    if let Some(event) = run.events.last() {
        let who = event.actor.as_ref().map(|actor| format!(" · {actor}")).unwrap_or_default();
        ui.label(format!(
            "Last update · {} {}{who} · {}",
            runs::local_date(&event.at),
            runs::local_time(&event.at),
            event.title
        ));
    } else {
        ui.label("No updates logged yet.");
    }
    if let Some(update) = &mut view.update {
        let heading = update
            .parent
            .as_ref()
            .map(|(_, title)| format!("Branch from {title}"))
            .unwrap_or_else(|| "Log update".into());
        ui.strong(heading);
        let title = ui.label("Update title");
        let field = ui.add(TextEdit::singleline(&mut update.title)).labelled_by(title.id);
        if std::mem::take(&mut view.focus_update) {
            field.request_focus();
            field.scroll_to_me(Some(egui::Align::Center));
        }
        let detail = ui.label("Details (optional)");
        ui.add(TextEdit::multiline(&mut update.detail).desired_rows(2)).labelled_by(detail.id);
        let record = ui.label("Record ID (optional)");
        ui.add(TextEdit::singleline(&mut update.record)).labelled_by(record.id);
        let blocker = ui.label("Parked until record is established (optional ID)");
        ui.add(TextEdit::singleline(&mut update.blocker)).labelled_by(blocker.id);
        let changed = ui.label("Changed record IDs (optional, comma separated)");
        ui.add(TextEdit::singleline(&mut update.changed_records)).labelled_by(changed.id);
        if !running {
            ui.label("This run has stopped. You can copy your draft update.");
        }
        let (save, cancel) = ui
            .horizontal(|ui| {
                (
                    ui.add_enabled(running, egui::Button::new("Save update")).clicked(),
                    ui.button("Cancel update").clicked(),
                )
            })
            .inner;
        if cancel {
            view.update = None;
            view.error = None;
        } else if save {
            let record = update.record.trim();
            let blocker = update.blocker.trim();
            let changed_records = update
                .changed_records
                .split(',')
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let result = runs::log_update(
                p,
                &run.id,
                &update.title,
                runs::LogDetails {
                    detail: &update.detail,
                    parent: update.parent.as_ref().map(|(id, _)| id.as_str()),
                    record: (!record.is_empty()).then_some(record),
                    blocked_by: (!blocker.is_empty()).then_some(blocker),
                    changed_records: &changed_records,
                    ..Default::default()
                },
            );
            if view.result(result).is_some() {
                view.update = None;
                view.refresh(p, ui);
                return;
            }
        }
    }
    ui.horizontal_wrapped(|ui| {
        ui.small(runs::local_time(&run.started_at));
        ui.strong("Run started");
    });
    ui.separator();
    let mut day = runs::local_date(&run.started_at);
    let mut seen: HashMap<&str, (&str, usize)> = HashMap::new();
    for event in &run.events {
        let event_day = runs::local_date(&event.at);
        if event_day != day {
            ui.strong(&event_day);
            day = event_day;
        }
        let parent = event.parent.as_deref().and_then(|id| seen.get(id).copied());
        let depth = parent.map_or(0, |(_, depth)| depth + 1);
        ui.push_id(&event.id, |ui| {
            if view.focus_event.as_deref() == Some(&event.id) {
                ui.scroll_to_cursor(Some(egui::Align::Center));
                view.focus_event = None;
            }
            ui.horizontal_top(|ui| {
                ui.add_space(14.0 * depth.min(5) as f32);
                ui.label(RichText::new(if depth > 0 { "↳" } else { "●" }).color(theme::ACCENT));
                ui.vertical(|ui| {
                    event_content(ui, event, cx.acts);
                    if let Some((title, _)) = parent {
                        ui.small(format!("From {title}"));
                    } else if let Some(id) = &event.parent {
                        ui.small(format!("From {id}"));
                    }
                    if running
                        && ui
                            .add_enabled(view.update.is_none(), egui::Button::new("Branch from here").small())
                            .clicked()
                    {
                        view.update =
                            Some(Update { parent: Some((event.id.clone(), event.title.clone())), ..Update::default() });
                        view.focus_update = true;
                        view.error = None;
                    }
                    ui.menu_button("Create from update", |ui| {
                        for destination in run_promotion::Destination::ALL {
                            if ui.button(destination.label()).clicked() {
                                let node = event.record.as_deref().filter(|id| cx.s.ix.node(id).is_some());
                                promoted = Some(run_promotion::record(run, event, destination, node));
                                ui.close();
                            }
                        }
                    });
                });
            });
        });
        ui.add(egui::Separator::default().spacing(8.0));
        seen.insert(&event.id, (&event.title, depth));
    }
    if let Some(at) = &run.stopped_at {
        let stop_day = runs::local_date(at);
        if stop_day != day {
            ui.strong(stop_day);
        }
        ui.horizontal_wrapped(|ui| {
            ui.small(runs::local_time(at));
            ui.strong("Run stopped");
        });
    }
    if let Some(record) = promoted {
        let id = record.id().to_owned();
        if cx.s.ix.exists(&id) || cx.s.create(record) {
            cx.acts.push(Act::Open(Tab::Record(id)));
        }
    }
}

fn event_content(ui: &mut Ui, event: &Event, acts: &mut Vec<Act>) {
    ui.horizontal_wrapped(|ui| {
        ui.small(runs::local_time(&event.at));
        ui.strong(&event.title);
        if let Some(actor) = &event.actor {
            ui.small(actor);
        }
    });
    if !event.detail.is_empty() {
        ui.label(&event.detail);
    }
    if let Some(record) = &event.record {
        if ui.link(record).clicked() {
            acts.push(Act::Open(Tab::Record(record.clone())));
        }
    }
    if let Some(blocker) = &event.blocked_by {
        ui.horizontal_wrapped(|ui| {
            ui.label("Parked until");
            if ui.link(blocker).clicked() {
                acts.push(Act::Open(Tab::Record(blocker.clone())));
            }
        });
    }
    if !event.changed_records.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label("Changed");
            for id in &event.changed_records {
                if ui.link(id).clicked() {
                    acts.push(Act::Select(id.clone()));
                }
            }
        });
    }
}

pub fn daily_tab(cx: &mut Cx, ui: &mut Ui) {
    let view = &mut cx.v.runs;
    view.refresh(&cx.s.p, ui);
    let today = runs::today();
    let activity = runs::activity(&view.runs);
    let dates: BTreeSet<_> = activity.iter().map(|row| runs::local_date(row.at)).chain([today.clone()]).collect();
    let mut date = view.date.as_deref().unwrap_or(&today).to_owned();
    ui.horizontal_wrapped(|ui| {
        ui.heading("Daily Activity");
        ComboBox::from_id_salt("activity-date").selected_text(&date).show_ui(ui, |ui| {
            for day in dates.iter().rev() {
                ui.selectable_value(&mut date, day.clone(), day);
            }
        });
        if ui.button("Today").clicked() {
            date.clone_from(&today);
        }
    });
    view.date = (date != today).then(|| date.clone());
    for error in &view.read_errors {
        ui.colored_label(theme::color(Tone::Red), error);
    }
    let mut any = false;
    let mut pick = None;
    for row in activity.iter().filter(|row| runs::local_date(row.at) == date) {
        any = true;
        ui.separator();
        if let Some(event) = row.event {
            event_content(ui, event, cx.acts);
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.small(runs::local_time(row.at));
                ui.strong(row.title);
            });
        }
        if ui.link(row.run_title).clicked() {
            pick = Some(row.run_id.to_owned());
        }
    }
    if !any {
        ui.label("No run activity on this date.");
    }
    if let Some(id) = pick {
        view.select(id);
        cx.acts.push(Act::Open(Tab::Runs));
    }
}
