use crate::app::{Act, Cx, Tab};
use crate::theme;
use eframe::egui::{ComboBox, Ui};
use mathres_core::graph::Support;
use mathres_core::{application, fsx, ids, runs, unlocks, Expect, Record, Tone};

#[derive(Default)]
pub struct UnlockView {
    pub subject: Option<String>,
    baseline: Option<unlocks::Baseline>,
    run_baseline: Option<(String, Option<unlocks::Baseline>)>,
    current: Option<(u64, unlocks::Baseline)>,
    runs: Vec<runs::Run>,
    load: bool,
    scenario: Option<(String, u64, unlocks::Baseline)>,
    error: Option<String>,
}

pub fn ui(cx: &mut Cx, ui: &mut Ui) {
    let view = &mut cx.v.unlocks;
    let analysis = &cx.s.d.an;
    if !view.load {
        view.load = true;
        match unlocks::Baseline::load(&cx.s.p) {
            Ok(baseline) => view.baseline = baseline,
            Err(error) => view.error = Some(error.to_string()),
        }
        if let Ok((runs, _)) = runs::list(&cx.s.p) {
            view.runs = runs;
        }
    }
    if view.current.as_ref().is_none_or(|(revision, _)| *revision != analysis.revision) {
        view.current = Some((analysis.revision, unlocks::Baseline::capture(analysis)));
    }
    let Some((_, current)) = &view.current else { return };
    ui.heading("What This Unlocks");
    ui.horizontal_wrapped(|ui| {
        if ui.button("Set checkpoint to current state").clicked() {
            match current.save(&cx.s.p) {
                Ok(()) => {
                    view.baseline = Some(unlocks::Baseline::capture(analysis));
                    view.error = None;
                }
                Err(error) => view.error = Some(error.to_string()),
            }
        }
        if ui.button("Refresh runs and parked work").clicked() {
            match runs::list(&cx.s.p) {
                Ok((runs, _)) => view.runs = runs,
                Err(error) => view.error = Some(error.to_string()),
            }
        }
    });
    let mut compare_run = view.run_baseline.as_ref().map(|(id, _)| id.clone()).unwrap_or_default();
    let selected = view.runs.iter().find(|run| run.id == compare_run).map_or("Saved checkpoint", |run| &run.title);
    ComboBox::from_label("Compare against").selected_text(selected).show_ui(ui, |ui| {
        ui.selectable_value(&mut compare_run, String::new(), "Saved checkpoint");
        for run in &view.runs {
            ui.selectable_value(&mut compare_run, run.id.clone(), format!("Start of {}", run.title));
        }
    });
    if compare_run.is_empty() {
        view.run_baseline = None;
    } else if view.run_baseline.as_ref().is_none_or(|(id, _)| id != &compare_run) {
        match unlocks::Baseline::for_run(&cx.s.p, &compare_run) {
            Ok(baseline) => {
                view.error = None;
                view.run_baseline = Some((compare_run, baseline));
            }
            Err(error) => {
                view.error = Some(error.to_string());
                view.run_baseline = Some((compare_run, None));
            }
        }
    }
    let baseline = match &view.run_baseline {
        Some((_, baseline)) => baseline.as_ref(),
        None => view.baseline.as_ref(),
    };
    if let Some(error) = &view.error {
        ui.colored_label(theme::color(Tone::Red), error);
    }
    if let Some(base) = baseline {
        ui.weak(format!("Comparing with state captured at {}", base.at));
    } else if view.run_baseline.is_some() {
        ui.weak("This run has no saved readiness checkpoint.");
    }
    if let Some(subject) = view.subject.clone() {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Downstream of {subject}"));
            if ui.button("Show all").clicked() {
                view.subject = None;
                view.scenario = None;
            }
            if ui.button("If this were established").clicked() {
                if let Some(scenario) = analysis.assuming_established(&subject) {
                    view.scenario = Some((subject, analysis.revision, unlocks::Baseline::capture(&scenario)));
                }
            }
        });
    }
    if let Some((id, revision, scenario)) = &view.scenario {
        if *revision == analysis.revision && view.subject.as_ref() == Some(id) {
            ui.separator();
            ui.heading("If this result were established");
            let mut any = false;
            for (key, route) in &scenario.routes {
                let previous = current.routes.get(key).map_or(Support::Unresolved, |route| route.support);
                if route.support > previous && route.target != *id {
                    any = true;
                    route_row(ui, &cx.s.ix, cx.acts, route);
                }
            }
            if !any {
                ui.weak("No additional route gains support in this scenario.");
            }
        }
    }
    let scope = view.subject.as_ref().map(|id| analysis.reach(id, false, usize::MAX));
    let relevant = |id: &str| {
        scope
            .as_ref()
            .is_none_or(|downstream| analysis.idx(id).is_some_and(|idx| downstream.contains_key(&(idx as u32))))
    };
    let old_support = |id: &str| baseline.and_then(|base| base.support.get(id)).copied().unwrap_or(Support::Unresolved);
    ui.separator();
    ui.heading(if baseline.is_some() { "Newly ready" } else { "Ready now" });
    let mut ready = 0;
    for (key, route) in &current.routes {
        if route.support == Support::Unresolved
            || !relevant(&route.target)
            || current.support[&route.target] == Support::Unconditional
        {
            continue;
        }
        let old = baseline.and_then(|base| base.routes.get(key)).map(|route| route.support);
        if old.is_some_and(|old| old >= route.support) {
            continue;
        }
        ready += 1;
        route_row(ui, &cx.s.ix, cx.acts, route);
        let why: Vec<_> = route
            .dependencies
            .iter()
            .filter(|id| {
                let now = current.support.get(*id).copied().unwrap_or(Support::Unresolved);
                now > old_support(id)
            })
            .map(String::as_str)
            .collect();
        if !why.is_empty() && baseline.is_some() {
            ui.small(format!("Support improved for {}", why.join(", ")));
        }
    }
    if ready == 0 {
        ui.weak("No matching routes are ready.");
    }
    if let Some(base) = baseline {
        let lost = base
            .routes
            .iter()
            .filter_map(|(key, previous)| {
                let route = current.routes.get(key);
                (relevant(&previous.target) && previous.support > route.map_or(Support::Unresolved, |row| row.support))
                    .then_some((previous, route))
            })
            .collect::<Vec<_>>();
        if !lost.is_empty() {
            ui.separator();
            ui.heading("Support weakened");
            for (previous, route) in lost {
                if let Some(route) = route {
                    route_row(ui, &cx.s.ix, cx.acts, route);
                } else {
                    ui.label(format!("{} · {} no longer available", previous.target, previous.name));
                }
                ui.push_id((&previous.target, &previous.name), |ui| {
                    ui.collapsing("Earlier dependency path", |ui| {
                        let path = base.impact_path(previous, current);
                        if path.is_empty() {
                            ui.weak("No weakened prerequisite explains this change in the recorded path.");
                            return;
                        }
                        ui.horizontal_wrapped(|ui| {
                            for (index, id) in path.iter().enumerate() {
                                if index > 0 {
                                    ui.small("→");
                                }
                                if cx.s.ix.exists(id) {
                                    if ui.link(id).clicked() {
                                        cx.acts.push(Act::Select(id.clone()));
                                    }
                                } else {
                                    ui.small(format!("{id} (removed)"));
                                }
                            }
                        });
                    })
                });
            }
        }
    }
    ui.separator();
    ui.heading("Worth revisiting");
    let mut any = false;
    for run in &view.runs {
        for event in &run.events {
            let Some(id) = &event.blocked_by else { continue };
            if view.subject.as_ref().is_some_and(|subject| id != subject)
                || current.support.get(id) != Some(&Support::Unconditional)
                || baseline.is_some() && old_support(id) == Support::Unconditional
            {
                continue;
            }
            any = true;
            ui.horizontal_wrapped(|ui| {
                if ui.link(&event.title).clicked() {
                    cx.v.runs.open_run(run.id.clone());
                    cx.acts.push(Act::Open(Tab::Runs));
                }
                ui.small(format!("{} · {id} established", run.title));
                if ui.small_button("Start follow-up").clicked() {
                    cx.v.runs.follow_up(run, event);
                    cx.acts.push(Act::Open(Tab::Runs));
                }
            });
        }
    }
    if !any {
        ui.weak("No parked events have a matching established blocker.");
    }
    let subject = view.subject.clone();
    applications(cx, ui, subject.as_deref());
}

#[derive(Clone, Default)]
struct Proposal {
    result: String,
    target: String,
    rationale: String,
    error: Option<String>,
}

fn applications(cx: &mut Cx, ui: &mut Ui, subject: Option<&str>) {
    let key = ui.make_persistent_id(("application-proposal", subject));
    let mut draft = ui
        .data(|data| data.get_temp::<Proposal>(key))
        .unwrap_or_else(|| Proposal { result: subject.unwrap_or_default().into(), ..Default::default() });
    ui.separator();
    ui.heading("Possible applications");
    ui.collapsing("Propose a connection", |ui| {
        for (label, value) in [("Result ID", &mut draft.result), ("Potential target ID", &mut draft.target)] {
            let label = ui.label(label);
            ui.text_edit_singleline(value).labelled_by(label.id);
        }
        let label = ui.label("Why might this result apply?");
        ui.text_edit_multiline(&mut draft.rationale).labelled_by(label.id);
        if ui.button("Save proposal").clicked() {
            let result = draft.result.trim();
            let target = draft.target.trim();
            if cx.s.ix.node(result).is_none() || cx.s.ix.node(target).is_none() {
                draft.error = Some("Choose two existing mathematical record IDs.".into());
            } else {
                let id = ids::generate("edge-application", &format!("{target}-{result}"), |id| cx.s.ix.exists(id));
                match application::propose(id, result, target, &draft.rationale) {
                    Ok(edge) => {
                        if cx.s.create(Record::Edge(edge)) {
                            draft.target.clear();
                            draft.rationale.clear();
                            draft.error = None;
                        }
                    }
                    Err(error) => draft.error = Some(error.to_string()),
                }
            }
        }
        if let Some(error) = &draft.error {
            ui.colored_label(theme::color(Tone::Red), error);
        }
    });
    ui.data_mut(|data| data.insert_temp(key, draft));
    let ix = cx.s.ix.clone();
    for edge in ix.edges().filter(|edge| subject.is_none_or(|id| edge.to == id)) {
        let Some(status) = application::status(edge) else { continue };
        ui.push_id(&edge.id, |ui| {
            ui.horizontal_wrapped(|ui| {
                cx.link(ui, &edge.to);
                ui.label("→");
                cx.link(ui, &edge.from);
                ui.small(status);
            });
            cx.math(ui, &edge.note, 14.0);
            if status == "adopted" {
                return;
            }
            let action = ui
                .horizontal_wrapped(|ui| {
                    if status == "proposed" && ui.small_button("Mark explored").clicked() {
                        return Some(false);
                    }
                    if ui.small_button("Adopt as proof dependency").clicked() {
                        return Some(true);
                    }
                    None
                })
                .inner;
            if let Some(adopt) = action {
                let Some(entry) = ix.entry(&edge.id) else { return };
                let result = (|| {
                    if adopt {
                        // Use the current public records even if the watcher's analysis is still pending.
                        let current = mathres_core::Index::load(&cx.s.p);
                        let graph = mathres_core::Analysis::build(&current);
                        let Some(target) = graph.idx(&edge.from) else {
                            return Err(mathres_core::Error::Invalid("The target record is missing.".into()));
                        };
                        if graph.idx(&edge.to).is_none()
                            || edge.from == edge.to
                            || graph.reach(&edge.to, true, usize::MAX).contains_key(&(target as u32))
                        {
                            return Err(mathres_core::Error::Invalid(
                                "The result is missing or adopting this edge would form a cycle.".into(),
                            ));
                        }
                    }
                    let record = Record::Edge(application::review(edge, adopt)?);
                    cx.s.p.save_record(&record, Some(&entry.rel), &Expect::Hash(entry.hash.clone()))?;
                    Ok::<_, fsx::Error>(())
                })();
                match result {
                    Ok(()) => cx.s.refresh(&[entry.rel.clone()]),
                    Err(error) => cx.s.toast(error.to_string(), true),
                }
            }
            ui.separator();
        });
    }
}

fn route_row(ui: &mut Ui, ix: &mathres_core::Index, acts: &mut Vec<Act>, route: &unlocks::Route) {
    ui.horizontal_wrapped(|ui| {
        let title = ix.get(&route.target).map_or_else(|| route.target.clone(), |record| record.title());
        if ui.link(title).clicked() {
            acts.push(Act::Open(Tab::Record(route.target.clone())));
        }
        ui.label(format!("{} · {}", route.name, route.support.label()));
        if ui.small_button("Frontier").clicked() {
            acts.push(Act::Frontier(route.target.clone()));
        }
    });
}
