//! The main tabs other than the graph and the editors.

use crate::app::{Act, Cx, Res, Tab};
use crate::editor::{self, citation, enum_combo};
use crate::graph_view::{support_badge, GraphState};
use crate::theme;
use eframe::egui::{self, pos2, vec2, Align2, Button, Color32, ComboBox, FontId, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui};
use egui_extras::{Column, TableBuilder};
use mathres_core::context::{Detail, Handoff, Options};
use mathres_core::validate::Severity;
use mathres_core::*;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

pub const DASH: &[(&str, &str)] = &[
    ("objective", "Objectives"),
    ("stats", "Counts"),
    ("tasks", "Active tasks"),
    ("recent", "Recent results"),
    ("obligations", "Open obligations"),
    ("dependencies", "Important dependencies"),
    ("conditional", "Conditional results"),
    ("failed", "Failed approaches"),
    ("stale", "Stale proofs"),
    ("verification", "Verification"),
    ("activity", "Activity"),
    ("files", "Recently modified files"),
];

#[derive(Default)]
pub struct Views {
    pub manuscript: crate::manuscript_view::ManuscriptView,
    pub replay: crate::replay_view::ReplayView,
    pub agent_queue: crate::agent_queue::Queue,
    pub literature_target: Option<(String, String)>,
    pub share: crate::share_view::ShareView,
    pub unlocks: crate::unlock_view::UnlockView,
    pub checkpoints: crate::checkpoint_view::CheckpointView,
    pub runs: crate::run_view::RunView,
    pub graph: GraphState,
    pub target: Option<String>,
    pub goto_line: Option<(String, usize)>,
    pub lean_line: Option<(String, usize)>,
    pub url: Option<String>,
    pub url_error: Option<(String, String)>,
    pub handoff: HandoffView,
    library: Library,
    tasks: TaskView,
    obligation_filter: String,
    diag: DiagFilter,
    pub experiment: Option<String>,
    outputs: HashMap<String, (String, Output)>,
    plot: HashMap<String, (usize, usize)>,
    history: Option<Res<Vec<git::Commit>>>,
    history_diff: Option<Res<String>>,
    journal_events: bool,
    console_verify: bool,
    /// Sorted dashboard lists, valid for one state of the index.
    dash: HashMap<String, Vec<String>>,
    dash_key: (u64, u64),
}

fn heading(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).size(20.0).color(Color32::WHITE));
    ui.add_space(4.0);
}

/// Title with status icon; click selects, double click opens.
fn record_row(cx: &mut Cx, ui: &mut Ui, id: &str) {
    let ix = cx.s.ix.clone();
    ui.horizontal(|ui| {
        let (icon, c, title, tip) = match ix.get(id).map(|r| &**r) {
            Some(Record::Node(n)) => {
                let unconditional = cx.s.an().unconditional(id);
                let (t, i, _) = theme::node_label(n, unconditional);
                (i, theme::color(t), n.title.clone(), format!("{}\n{id}", theme::node_status_help(n, unconditional)))
            }
            Some(r) => ("·", theme::DIM, r.title(), id.into()),
            None => ("✖", theme::color(Tone::Red), format!("{id} (missing)"), id.into()),
        };
        let on = cx.s.focus.as_deref() == Some(id);
        let r = ui.add(Button::selectable(on, theme::icon_text(icon, c, &title)).truncate()).on_hover_text(tip);
        if r.clicked() {
            cx.acts.push(Act::Select(id.into()));
        }
        if r.double_clicked() {
            cx.acts.push(Act::Open(Tab::Record(id.into())));
        }
    });
}

// --- Dashboard -------------------------------------------------------------------------------------

pub fn dashboard(cx: &mut Cx, ui: &mut Ui) {
    let m = cx.s.p.manifest.clone();
    let hidden = m.preferences.dashboard_hidden.clone();
    let (d, ix) = (cx.s.d.clone(), cx.s.ix.clone());
    let show = |k: &str| !hidden.iter().any(|h| h == k);
    ui.label(RichText::new(&m.title).family(theme::serif()).size(27.0).color(Color32::WHITE));
    if !m.description.is_empty() {
        cx.math(ui, &m.description, 15.0);
    }
    if show("objective") {
        for (i, o) in m.objectives.iter().enumerate() {
            egui::Frame::new().fill(theme::PANEL).inner_margin(12).corner_radius(4).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if i == 0 { "Primary objective" } else { "Objective" }).color(theme::DIM).size(12.0));
                if !o.title.is_empty() {
                    ui.label(RichText::new(&o.title).size(16.0).strong());
                }
                if let Some(n) = ix.node(&o.record) {
                    cx.math(ui, &n.statement, 17.0);
                    ui.horizontal_wrapped(|ui| {
                        let (t, i, l) = theme::node_label(n, d.an.unconditional(&n.id));
                        theme::badge(ui, t, i, &l);
                        support_badge(ui, d.an.support_of(&n.id));
                        cx.link(ui, &n.id);
                        if ui.small_button("Open obligations").clicked() {
                            cx.acts.push(Act::Frontier(n.id.clone()));
                        }
                    });
                }
                if !o.note.is_empty() {
                    cx.math(ui, &o.note, 14.0);
                }
            });
            ui.add_space(6.0);
        }
        if m.objectives.is_empty() {
            ui.weak("No objective is set. Add one in Project settings.");
        }
    }
    if show("stats") {
        let s = &d.stats;
        theme::section(ui, "Counts");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(26.0, 8.0);
            for (n, l, tip) in [
                (s.records, "records", "Mathematical records"),
                (s.formally_verified_declarations, "Lean declarations verified", "Distinct linked declarations with current evidence made on this machine"),
                (s.paper_proved, "proved on paper", "Marked proved by a researcher, whatever the formal status"),
                (s.proved_with_open_dependencies, "proved, open dependencies", "Their recorded prerequisites are not all established"),
                (s.conditional, "conditional", ""),
                (s.open_conjectures, "open conjectures", ""),
                (s.unresolved_dependencies, "unresolved dependencies", "Open claims that something else depends on"),
                (s.failed_approaches, "failed approaches", ""),
                (s.stale, "stale proofs", "Verified sources changed after verification"),
            ] {
                let font = FontId::proportional(12.0);
                let small = ui.painter().layout_no_wrap(l.into(), font, theme::DIM);
                let big = ui.painter().layout_no_wrap(n.to_string(), FontId::proportional(21.0), Color32::WHITE);
                let (r, resp) = ui.allocate_exact_size(vec2(small.size().x.max(big.size().x), 44.0), Sense::hover());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{n} {l}")));
                ui.painter().galley(r.min, big, Color32::WHITE);
                ui.painter().galley(r.min + vec2(0.0, 27.0), small, theme::DIM);
                resp.on_hover_text(if tip.is_empty() { l } else { tip });
            }
        });
        ui.weak("Counts of records, not a measure of how close the problem is to being solved.");
    }
    ui.add_space(6.0);
    let sections: Vec<&str> = ["tasks", "recent", "obligations", "dependencies", "conditional", "failed", "stale", "verification", "activity", "files"].into_iter().filter(|k| show(k)).collect();
    let cols = if ui.available_width() > 760.0 { 2 } else { 1 };
    ui.columns(cols, |c| {
        for (i, k) in sections.iter().enumerate() {
            let ui = &mut c[i % cols];
            theme::section(ui, DASH.iter().find(|x| x.0 == *k).map_or("", |x| x.1));
            ui.push_id(*k, |ui| dash_section(cx, ui, k, &ix, &d));
        }
    });
}

fn dash_section(cx: &mut Cx, ui: &mut Ui, k: &str, ix: &Index, d: &crate::session::Derived) {
    const N: usize = 7;
    let key = (ix.revision, d.an.revision);
    if cx.v.dash_key != key {
        cx.v.dash.clear();
        cx.v.dash_key = key;
    }
    let cached = cx.v.dash.get(k).cloned();
    let nodes = |f: &dyn Fn(&Node) -> bool| -> Vec<String> {
        if let Some(v) = &cached {
            return v.clone();
        }
        let mut v: Vec<(&str, &str)> = ix.nodes().filter(|n| f(n)).map(|n| (ix.entry(&n.id).map_or("", |e| e.modified_at()), n.id.as_str())).collect();
        v.sort_unstable_by(|a, b| b.cmp(a));
        v.into_iter().map(|x| x.1.to_string()).collect()
    };
    let list = |cx: &mut Cx, ui: &mut Ui, v: Vec<String>, none: &str| {
        cx.v.dash.entry(k.into()).or_insert_with(|| v.clone());
        if v.is_empty() {
            ui.weak(none);
        }
        v.iter().take(N).for_each(|i| record_row(cx, ui, i));
        if v.len() > N {
            ui.weak(format!("and {} more", v.len() - N));
        }
    };
    match k {
        "tasks" => {
            let mut v: Vec<&Task> = ix.tasks().filter(|t| matches!(t.status, TaskStatus::Active | TaskStatus::Blocked)).collect();
            v.sort_by_key(|t| (t.status != TaskStatus::Active, std::cmp::Reverse(t.priority as u8), t.id.clone()));
            if v.is_empty() {
                ui.weak("No active tasks");
            }
            for t in v.iter().take(N) {
                ui.horizontal(|ui| {
                    let (tone, i) = theme::task_tone(t.status);
                    theme::badge(ui, tone, i, t.status.label());
                    if ui.add(Button::selectable(false, &t.title).truncate()).clicked() {
                        cx.acts.push(Act::Select(t.id.clone()));
                    }
                });
            }
        }
        "recent" => list(cx, ui, nodes(&|n| matches!(n.math_status, MathStatus::Proved | MathStatus::Conditional | MathStatus::Disproved) && n.kind.is_claim()), "No results yet"),
        "obligations" => list(cx, ui, d.obligations.iter().map(|o| o.id.clone()).collect(), "No open obligations are recorded"),
        "dependencies" => {
            let b = d.an.bottlenecks(N);
            if b.is_empty() {
                ui.weak("Nothing unresolved has dependents");
            }
            for (i, n) in b {
                record_row(cx, ui, d.an.id(i));
                ui.indent(i, |ui| ui.weak(format!("{n} records depend on this unresolved result")));
            }
        }
        "conditional" => list(cx, ui, nodes(&|n| n.math_status == MathStatus::Conditional || (n.math_status == MathStatus::Proved && !d.an.unconditional(&n.id))), "None"),
        "failed" => list(cx, ui, nodes(&|n| n.math_status == MathStatus::FailedApproach || n.kind == NodeType::Obstruction), "None recorded"),
        "stale" => list(cx, ui, nodes(&|n| ix.formal(n).status == FormalStatus::Stale), "None"),
        "verification" => {
            let mut v: Vec<&Evidence> = ix.records().filter_map(|r| if let Record::Evidence(e) = &**r { Some(e) } else { None }).collect();
            v.sort_by(|a, b| b.finished.cmp(&a.finished));
            if v.is_empty() {
                ui.weak("Nothing has been verified yet. Verification runs only when you start it.");
            }
            for e in v.iter().take(N) {
                let f = ix.decl_status(&e.declaration);
                ui.horizontal(|ui| {
                    theme::badge(ui, f.status.tone(), theme::formal_icon(f.status), f.status.label()).on_hover_text(&f.why);
                    ui.add(egui::Label::new(RichText::new(&e.declaration).monospace()).truncate());
                });
                ui.weak(&e.finished);
            }
        }
        "activity" => {
            let a = cx.s.activity();
            let days: Vec<(&String, &usize)> = a.iter().rev().take(28).collect::<Vec<_>>().into_iter().rev().collect();
            if days.is_empty() {
                ui.weak("No changes observed yet");
                return;
            }
            let max = days.iter().map(|d| *d.1).max().unwrap_or(1) as f32;
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width().min(420.0), 56.0), Sense::hover());
            let w = (r.width() / days.len() as f32).min(22.0);
            for (i, (day, n)) in days.iter().enumerate() {
                let h = (**n as f32 / max * 50.0).max(2.0);
                let b = Rect::from_min_max(pos2(r.left() + i as f32 * w, r.bottom() - h), pos2(r.left() + (i + 1) as f32 * w - 2.0, r.bottom()));
                ui.painter().rect_filled(b, 1.0, theme::ACCENT);
                if resp.hover_pos().is_some_and(|p| p.x >= b.left() && p.x < b.right() + 2.0) {
                    resp.clone().on_hover_text(format!("{day}: {n} changes"));
                }
            }
            for e in d.events.iter().take(5) {
                event_row(cx, ui, e);
            }
        }
        "files" => {
            let v = cached.unwrap_or_else(|| {
                let records = ix.entries().map(|e| (e.modified.as_str(), e.rel.as_str()));
                let docs = ix.docs.iter().map(|(r, d)| (d.modified.as_str(), r.as_str()));
                let sources = ix.sources.iter().map(|(r, s)| (s.modified.as_str(), r.as_str()));
                let mut v: Vec<_> = records.chain(docs).chain(sources).collect();
                v.sort_unstable_by(|a, b| b.cmp(a));
                v.into_iter().take(N).map(|x| x.1.to_string()).collect()
            });
            cx.v.dash.entry(k.into()).or_insert_with(|| v.clone());
            for f in v.iter().take(N) {
                let f = f.as_str();
                if ui.add(Button::selectable(false, RichText::new(f).size(12.5)).truncate()).clicked() {
                    cx.acts.push(match ix.file(f).and_then(|e| e.record.as_ref()) {
                        Some(r) => Act::Select(r.id().into()),
                        None if f.ends_with(".md") => Act::Open(Tab::Doc(f.to_string())),
                        None => Act::Source(f.to_string(), None),
                    });
                }
            }
        }
        _ => {}
    }
}

fn event_row(cx: &mut Cx, ui: &mut Ui, e: &snapshot::Event) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(e.at.get(..16).unwrap_or(&e.at).replace('T', " ")).color(theme::DIM).size(12.0));
        ui.label(e.change.replace('_', " "));
        cx.link(ui, &e.id);
        if !e.from.is_empty() || !e.to.is_empty() {
            ui.weak(format!("{} → {}", if e.from.is_empty() { "none" } else { &e.from }, if e.to.is_empty() { "none" } else { &e.to }));
        }
    });
}

// --- Library ------------------------------------------------------------------------------------------

#[derive(Default)]
struct Library {
    filter: String,
    kind: Option<NodeType>,
    status: Option<MathStatus>,
    sort: usize,
    desc: bool,
    rows: Vec<String>,
    key: String,
}

pub fn library(cx: &mut Cx, ui: &mut Ui) {
    let (ix, d) = (cx.s.ix.clone(), cx.s.d.clone());
    let l = &mut cx.v.library;
    ui.horizontal_wrapped(|ui| {
        ui.add(TextEdit::singleline(&mut l.filter).hint_text("Filter: text, area:…, tag:…, formal:…").desired_width(270.0));
        ComboBox::from_id_salt("lk").selected_text(l.kind.map_or("All types", NodeType::label)).show_ui(ui, |ui| {
            ui.selectable_value(&mut l.kind, None, "All types");
            NodeType::ALL.iter().for_each(|&k| {
                ui.selectable_value(&mut l.kind, Some(k), k.label());
            });
        });
        ComboBox::from_id_salt("ls").selected_text(l.status.map_or("Any status", MathStatus::label)).show_ui(ui, |ui| {
            ui.selectable_value(&mut l.status, None, "Any status");
            MathStatus::ALL.iter().for_each(|&k| {
                ui.selectable_value(&mut l.status, Some(k), k.label());
            });
        });
        if ui.button("+ New record").clicked() {
            cx.acts.push(Act::NewNode(l.kind, None));
        }
    });
    let key = format!("{}|{:?}|{:?}|{}|{}|{}|{}", l.filter, l.kind, l.status, l.sort, l.desc, ix.revision, d.an.revision);
    if key != l.key {
        let q = search::Query::parse(&l.filter);
        let keep = |n: &Node| l.kind.is_none_or(|k| k == n.kind) && l.status.is_none_or(|s| s == n.math_status);
        let mut v: Vec<&Node> = if q.is_empty() {
            ix.nodes().filter(|n| keep(n)).collect()
        } else {
            search::search(&ix, &d.an, &q, usize::MAX).iter().filter_map(|h| ix.node(&h.id)).filter(|n| keep(n)).collect()
        };
        match l.sort {
            0 => v.sort_by_cached_key(|n| n.title.to_lowercase()),
            1 => v.sort_by_key(|n| n.kind.label()),
            2 => v.sort_by_key(|n| n.math_status.label()),
            3 => v.sort_by_cached_key(|n| ix.formal(n).status.label()),
            4 => v.sort_by(|a, b| a.area.cmp(&b.area)),
            5 => v.sort_by_key(|n| d.an.idx(&n.id).map_or(0, |i| d.an.downstream[i])),
            _ => v.sort_by_cached_key(|n| ix.entry(&n.id).map_or(String::new(), |e| e.modified_at().into())),
        }
        if l.desc {
            v.reverse();
        }
        l.rows = v.into_iter().map(|n| n.id.clone()).collect();
        l.key = key;
    }
    let rows = l.rows.clone();
    ui.weak(format!("{} records", rows.len()));
    let mut sort = None;
    let (cs, cd) = (l.sort, l.desc);
    TableBuilder::new(ui)
        .striped(true)
        .resizable(true)
        .sense(Sense::click())
        .column(Column::initial(330.0).at_least(140.0).clip(true))
        .column(Column::initial(120.0).clip(true))
        .column(Column::initial(150.0).clip(true))
        .column(Column::initial(130.0).clip(true))
        .column(Column::initial(130.0).clip(true))
        .column(Column::initial(70.0).clip(true))
        .column(Column::remainder().clip(true))
        .header(24.0, |mut h| {
            for (i, n) in ["Title", "Type", "Mathematical", "Formal", "Area", "Used by", "Modified"].iter().enumerate() {
                h.col(|ui| {
                    let t = if cs == i { format!("{n} {}", if cd { "▾" } else { "▴" }) } else { n.to_string() };
                    if ui.add(Button::new(RichText::new(t).strong()).frame(false)).clicked() {
                        sort = Some(i);
                    }
                });
            }
        })
        .body(|b| {
            b.rows(24.0, rows.len(), |mut row| {
                let Some(n) = ix.node(&rows[row.index()]) else { return };
                row.set_selected(cx.s.selected.contains(&n.id));
                let (t, i, label) = theme::node_label(n, d.an.unconditional(&n.id));
                let f = ix.formal(n);
                let lab = |ui: &mut Ui, s: RichText| {
                    ui.add(egui::Label::new(s).selectable(false).truncate());
                };
                row.col(|ui| lab(ui, RichText::new(&n.title)));
                row.col(|ui| lab(ui, RichText::new(n.kind.label())));
                row.col(|ui| {
                    ui.add(egui::Label::new(RichText::new(format!("{i} {label}")).color(theme::color(t))).selectable(false).truncate())
                        .on_hover_text(theme::node_status_help(n, d.an.unconditional(&n.id)));
                });
                row.col(|ui| {
                    ui.add(egui::Label::new(RichText::new(format!("{} {}", theme::formal_icon(f.status), f.status.label())).color(theme::color(f.status.tone()))).selectable(false).truncate())
                        .on_hover_text(f.why);
                });
                row.col(|ui| lab(ui, RichText::new(&n.area)));
                row.col(|ui| lab(ui, RichText::new(d.an.idx(&n.id).map_or(0, |i| d.an.downstream[i]).to_string())));
                row.col(|ui| lab(ui, RichText::new(ix.entry(&n.id).map_or("", |e| e.modified_at()).get(..10).unwrap_or("")).color(theme::DIM)));
                let r = row.response();
                if r.clicked() {
                    cx.acts.push(Act::Select(n.id.clone()));
                }
                if r.double_clicked() {
                    cx.acts.push(Act::Open(Tab::Record(n.id.clone())));
                }
            });
        });
    if let Some(i) = sort {
        let l = &mut cx.v.library;
        (l.desc, l.sort) = (l.sort == i && !l.desc, i);
    }
}

// --- Proof documents ----------------------------------------------------------------------------------

pub fn proofs(cx: &mut Cx, ui: &mut Ui) {
    heading(ui, "Proof documents");
    ui.weak("Open a document to edit its source next to the typeset result.");
    let ix = cx.s.ix.clone();
    theme::section(ui, "Written proofs");
    let mut any = false;
    for n in ix.nodes() {
        let Some(p) = ix.proof_path(n) else { continue };
        any = true;
        ui.horizontal(|ui| {
            let (t, i, l) = theme::node_label(n, cx.s.an().unconditional(&n.id));
            ui.label(RichText::new(i).color(theme::color(t))).on_hover_text(l);
            if ui.link(&n.title).on_hover_text(&p).clicked() {
                cx.acts.push(Act::Open(Tab::Doc(p.clone())));
            }
            if let Some(b) = ix.docs.get(&p).map(|d| editor_problems(ui, &p, &d.hash, &d.text)).filter(|b| *b > 0) {
                ui.colored_label(theme::color(Tone::Yellow), format!("⚠ {b} formulas cannot be typeset"));
            }
        });
    }
    if !any {
        ui.weak("None yet");
    }
    let missing: Vec<&Node> = ix.nodes().filter(|n| n.math_status == MathStatus::Proved && n.kind.is_claim() && n.kind != NodeType::Axiom && n.proof.is_empty() && n.lean.is_empty() && ix.proof_path(n).is_none()).collect();
    if !missing.is_empty() {
        theme::section(ui, "Marked proved without a recorded proof");
        for n in missing.iter().take(100) {
            ui.horizontal(|ui| {
                cx.link(ui, &n.id);
                if ui.small_button("Write proof").clicked() {
                    cx.acts.push(Act::Open(Tab::Doc(Project::proof_rel(&n.id))));
                }
            });
        }
    }
    let other: Vec<&String> = ix.docs.keys().filter(|d| !d.starts_with(".mathres/proofs/")).collect();
    if !other.is_empty() {
        theme::section(ui, "Other Markdown documents");
        for d in other {
            if ui.link(d).clicked() {
                cx.acts.push(Act::Open(Tab::Doc(d.clone())));
            }
        }
    }
}

/// Number of formulas that cannot be typeset, computed once per document version.
fn editor_problems(ui: &Ui, rel: &str, hash: &str, text: &str) -> usize {
    let key = egui::Id::unique(("bad", rel, hash));
    if let Some(n) = ui.data(|d| d.get_temp(key)) {
        return n;
    }
    let n = editor::broken_formulas(text).len();
    ui.data_mut(|d| d.insert_temp(key, n));
    n
}

// --- Tasks ------------------------------------------------------------------------------------------------

#[derive(Default, Clone, Copy, PartialEq)]
enum Group {
    #[default]
    None,
    Area,
    Milestone,
    Packet,
    Strategy,
}
#[derive(Default)]
struct TaskView {
    list: bool,
    group: Group,
    filter: String,
    closed: bool,
}

pub fn tasks(cx: &mut Cx, ui: &mut Ui) {
    let ix = cx.s.ix.clone();
    ui.horizontal_wrapped(|ui| {
        let t = &mut cx.v.tasks;
        ui.selectable_value(&mut t.list, false, "Board");
        ui.selectable_value(&mut t.list, true, "List");
        ui.separator();
        ui.label("Group by");
        for (g, n) in [(Group::None, "nothing"), (Group::Area, "area"), (Group::Milestone, "milestone"), (Group::Packet, "packet"), (Group::Strategy, "strategy")] {
            ui.selectable_value(&mut t.group, g, n);
        }
        ui.separator();
        ui.add(TextEdit::singleline(&mut t.filter).hint_text("filter").desired_width(150.0));
        ui.checkbox(&mut t.closed, "Show abandoned");
        if ui.button("+ New task").clicked() {
            cx.acts.push(Act::New(RecordKind::Task));
        }
    });
    ui.separator();
    let (list, group, filter, closed) = (cx.v.tasks.list, cx.v.tasks.group, cx.v.tasks.filter.to_lowercase(), cx.v.tasks.closed);
    let mut groups: BTreeMap<String, Vec<&Task>> = BTreeMap::new();
    for t in ix.tasks() {
        let hay = format!("{} {} {} {}", t.title, t.id, t.assignee, t.tags.join(" ")).to_lowercase();
        if (t.status == TaskStatus::Abandoned && !closed) || !filter.split_whitespace().all(|w| hay.contains(w)) {
            continue;
        }
        let g = match group {
            Group::None => "",
            Group::Area => &t.area,
            Group::Milestone => &t.milestone,
            Group::Packet => &t.packet,
            Group::Strategy => &t.strategy,
        };
        groups.entry(g.to_string()).or_default().push(t);
    }
    groups.values_mut().for_each(|v| v.sort_by_key(|t| (std::cmp::Reverse(t.priority as u8), t.title.clone())));
    if groups.is_empty() {
        ui.weak("No tasks match.");
    }
    let mut moved: Option<(String, TaskStatus)> = None;
    ScrollArea::both().auto_shrink(false).show(ui, |ui| {
        for (g, ts) in &groups {
            if group != Group::None {
                theme::section(ui, if g.is_empty() { "Not grouped" } else { g });
            }
            if list {
                for &s in TaskStatus::ALL {
                    for t in ts.iter().filter(|t| t.status == s) {
                        ui.horizontal(|ui| {
                            let mut st = t.status;
                            ui.push_id(&t.id, |ui| enum_combo(ui, "st", &mut st, TaskStatus::ALL, TaskStatus::label));
                            if st != t.status {
                                moved = Some((t.id.clone(), st));
                            }
                            task_line(cx, ui, t);
                        });
                    }
                }
                continue;
            }
            ui.horizontal_top(|ui| {
                for &s in TaskStatus::ALL.iter().filter(|s| **s != TaskStatus::Abandoned || closed) {
                    let (tone, icon) = theme::task_tone(s);
                    let f = egui::Frame::new().fill(theme::PANEL).inner_margin(7).corner_radius(4);
                    let (_, drop) = ui
                        .push_id((g, s.key()), |ui| {
                            ui.dnd_drop_zone::<String, ()>(f, |ui| {
                                ui.set_width(206.0);
                                ui.set_min_height(if group == Group::None { 320.0 } else { 90.0 });
                                ui.vertical(|ui| {
                                    let n = ts.iter().filter(|t| t.status == s).count();
                                    ui.label(RichText::new(format!("{icon} {}  {n}", s.label())).color(theme::color(tone)).strong());
                                    for t in ts.iter().filter(|t| t.status == s) {
                                        let id = egui::Id::unique(("card", g, &t.id));
                                        let r = ui.dnd_drag_source(id, t.id.clone(), |ui| card(ui, t, &ix));
                                        // The drag source only senses drags, so clicks are sensed on top of it.
                                        let r = ui.interact(r.response.rect, id.with("click"), Sense::click());
                                        if r.clicked() {
                                            cx.acts.push(Act::Select(t.id.clone()));
                                        }
                                        if r.double_clicked() {
                                            cx.acts.push(Act::Open(Tab::Record(t.id.clone())));
                                        }
                                        r.context_menu(|ui| {
                                            for &to in TaskStatus::ALL.iter().filter(|x| **x != s) {
                                                if ui.button(format!("Move to {}", to.label())).clicked() {
                                                    moved = Some((t.id.clone(), to));
                                                    ui.close();
                                                }
                                            }
                                        });
                                    }
                                });
                            })
                        })
                        .inner;
                    if let Some(id) = drop {
                        moved = Some(((*id).clone(), s));
                    }
                }
            });
        }
    });
    if let Some((id, s)) = moved {
        if ix.task(&id).is_some_and(|t| t.status != s) {
            cx.s.modify(&id, |r| {
                if let Record::Task(t) = r {
                    t.status = s;
                }
            });
        }
    }
}

fn blockers(t: &Task, ix: &Index) -> Vec<String> {
    t.depends_on.iter().filter(|d| ix.task(d).is_none_or(|t| t.status != TaskStatus::Completed)).cloned().collect()
}
fn task_line(cx: &mut Cx, ui: &mut Ui, t: &Task) {
    theme::badge(ui, theme::priority_tone(t.priority), "⚑", t.priority.label());
    let r = ui.add(Button::selectable(cx.s.focus.as_deref() == Some(&t.id), &t.title));
    if r.clicked() {
        cx.acts.push(Act::Select(t.id.clone()));
    }
    if r.double_clicked() {
        cx.acts.push(Act::Open(Tab::Record(t.id.clone())));
    }
    ui.weak(&t.assignee);
    let b = blockers(t, &cx.s.ix);
    if !b.is_empty() && t.status != TaskStatus::Completed {
        ui.weak(format!("waits for {}", b.join(", ")));
    }
}
fn card(ui: &mut Ui, t: &Task, ix: &Index) {
    egui::Frame::new().fill(theme::RAISED).inner_margin(7).corner_radius(3).show(ui, |ui| {
        ui.set_width(190.0);
        ui.vertical(|ui| {
            ui.add(egui::Label::new(&t.title).selectable(false).wrap());
            ui.label(RichText::new(format!("{} priority", t.priority.label())).color(theme::color(theme::priority_tone(t.priority))).size(12.0));
            if !t.assignee.is_empty() {
                ui.label(RichText::new(&t.assignee).color(theme::DIM).size(12.0));
            }
            if !t.acceptance.is_empty() {
                let d = t.acceptance.iter().filter(|c| c.done()).count();
                ui.label(RichText::new(format!("☑ {d} of {} criteria", t.acceptance.len())).color(theme::DIM).size(12.0));
            }
            if t.status != TaskStatus::Completed && !blockers(t, ix).is_empty() {
                ui.label(RichText::new("Waits for other tasks").color(theme::color(Tone::Yellow)).size(12.0));
            }
        });
    });
}

// --- Obligations ----------------------------------------------------------------------------------------

pub fn obligations(cx: &mut Cx, ui: &mut Ui) {
    let (ix, d) = (cx.s.ix.clone(), cx.s.d.clone());
    heading(ui, "Open obligations");
    let objectives: Vec<String> = cx.s.p.manifest.objectives.iter().map(|o| o.record.clone()).filter(|r| ix.node(r).is_some()).collect();
    ui.horizontal_wrapped(|ui| {
        ui.label("Show");
        if ui.selectable_label(cx.v.target.is_none(), "everything unresolved").clicked() {
            cx.v.target = None;
        }
        for o in &objectives {
            if ui.selectable_label(cx.v.target.as_ref() == Some(o), format!("needed for {o}")).clicked() {
                cx.v.target = Some(o.clone());
            }
        }
        if let Some(t) = cx.v.target.clone().filter(|t| !objectives.contains(t)) {
            let _ = ui.selectable_label(true, format!("needed for {t}"));
        }
        if let Some(f) = cx.s.focus.clone().filter(|f| ix.node(f).is_some() && cx.v.target.as_ref() != Some(f)) {
            if ui.button("Use selected record").on_hover_text(&f).clicked() {
                cx.v.target = Some(f);
            }
        }
    });
    if let Some(t) = cx.v.target.clone() {
        frontier(cx, ui, &t);
        return;
    }
    ui.add(TextEdit::singleline(&mut cx.v.obligation_filter).hint_text("filter").desired_width(240.0));
    let f = cx.v.obligation_filter.to_lowercase();
    let v: Vec<&insight::Obligation> = d.obligations.iter().filter(|o| f.is_empty() || o.id.contains(&f) || o.title.to_lowercase().contains(&f)).collect();
    if v.is_empty() {
        ui.weak("No unresolved claims are recorded.");
    }
    ui.weak("Most depended-upon first. The list covers what is recorded here; unrecorded gaps cannot appear.");
    for o in v.iter().take(150) {
        obligation(cx, ui, o);
    }
    if v.len() > 150 {
        ui.weak(format!("and {} more; narrow the filter", v.len() - 150));
    }
}

fn obligation(cx: &mut Cx, ui: &mut Ui, o: &insight::Obligation) {
    let closed = ui.make_persistent_id(("ob", &o.id));
    egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), closed, false)
        .show_header(ui, |ui| {
            record_row(cx, ui, &o.id);
            if o.ready {
                theme::badge(ui, Tone::Blue, "▶", "ready").on_hover_text("All of its own recorded prerequisites are resolved");
            }
            ui.weak(format!("{} downstream", o.downstream));
            for (_, s) in &o.tasks {
                let (t, i) = theme::task_tone(*s);
                theme::badge(ui, t, i, s.label());
            }
        })
        .body(|ui| {
            cx.math(ui, &o.statement, 15.0);
            for h in &o.hypotheses {
                cx.math(ui, &format!("- {h}"), 14.0);
            }
            for (l, v) in [("Needed for objectives", &o.objectives), ("Directly needed by", &o.needed_by), ("Earlier attempts", &o.attempts), ("Obstructions", &o.obstructions), ("Counterexamples", &o.counterexamples)] {
                if !v.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(l);
                        v.iter().take(30).for_each(|i| cx.link(ui, i));
                    });
                }
            }
            if !o.tasks.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.weak("Tasks");
                    o.tasks.iter().for_each(|t| cx.link(ui, &t.0));
                });
            }
            ui.horizontal(|ui| {
                if ui.small_button("What does it need?").clicked() {
                    cx.acts.push(Act::Frontier(o.id.clone()));
                }
                if ui.small_button("Prepare handoff").clicked() {
                    cx.acts.push(Act::Handoff(vec![o.id.clone()]));
                }
            });
        });
}

fn frontier(cx: &mut Cx, ui: &mut Ui, t: &str) {
    let d = cx.s.d.clone();
    let Some(f) = d.an.frontier(t) else {
        ui.weak(format!("{t} is not a mathematical record."));
        return;
    };
    record_row(cx, ui, t);
    ui.horizontal(|ui| {
        ui.label("Current standing:");
        support_badge(ui, f.target_support);
    });
    ui.add_space(4.0);
    egui::Frame::new().fill(theme::PANEL).inner_margin(8).show(ui, |ui| ui.label(RichText::new(f.caveat).color(theme::DIM)));
    if f.truncated {
        ui.colored_label(theme::color(Tone::Yellow), "⚠ The graph is too large or nested to expand completely. This list is partial.");
    }
    route_comparison(cx, ui, t);
    theme::section(ui, &format!("Required on every route ({})", f.mandatory.len()));
    if f.mandatory.is_empty() {
        ui.weak("No unresolved mandatory prerequisites are recorded");
    }
    f.mandatory.iter().for_each(|i| item(cx, ui, i));
    if !f.groups.is_empty() {
        theme::section(ui, "Choices: one complete route in each group is enough");
        f.groups.iter().for_each(|g| group(cx, ui, g, 0));
    }
}

#[derive(Clone)]
struct ComparedRoutes {
    revision: u64,
    pair: [usize; 2],
    routes: [graph::RouteComparison; 2],
}

fn route_comparison(cx: &mut Cx, ui: &mut Ui, target: &str) {
    let derived = cx.s.d.clone();
    let analysis = &derived.an;
    let Some(index) = analysis.idx(target) else { return };
    let choices: Vec<_> = analysis.info[index].alternatives.iter().enumerate().filter(|(_, route)| route.live).collect();
    if choices.len() < 2 {
        return;
    }
    ui.push_id(("route-comparison", target), |ui| {
        ui.collapsing("Compare proof routes", |ui| {
            let id = ui.make_persistent_id("pair");
            let mut pair = ui.data(|data| data.get_temp::<[usize; 2]>(id)).unwrap_or([choices[0].0, choices[1].0]);
            for (side, value) in pair.iter_mut().enumerate() {
                if !choices.iter().any(|(index, _)| index == value) {
                    *value = choices[side].0;
                }
            }
            ui.horizontal_wrapped(|ui| {
                for (side, value) in pair.iter_mut().enumerate() {
                    let name = &analysis.info[index].alternatives[*value].label;
                    ComboBox::from_id_salt(side).selected_text(name).show_ui(ui, |ui| {
                        for (index, route) in &choices {
                            ui.selectable_value(value, *index, &route.label);
                        }
                    });
                }
            });
            ui.data_mut(|data| data.insert_temp(id, pair));
            if pair[0] == pair[1] {
                ui.weak("Choose two different proof routes.");
                return;
            }
            let key = id.with("result");
            let cached = ui.data(|data| data.get_temp::<std::sync::Arc<ComparedRoutes>>(key));
            let cached = cached.filter(|entry| entry.revision == analysis.revision && entry.pair == pair).or_else(|| {
                let routes = analysis.compare_routes(target, pair[0], pair[1])?;
                let entry = std::sync::Arc::new(ComparedRoutes { revision: analysis.revision, pair, routes });
                ui.data_mut(|data| data.insert_temp(key, entry.clone()));
                Some(entry)
            });
            let Some(cached) = cached else {
                ui.weak("Unable to compare these routes.");
                return;
            };
            let [left, right] = &cached.routes;
            let shared_item = |id: &str| left.items.iter().any(|item| item.id == id) && right.items.iter().any(|item| item.id == id);
            ui.strong("Shared assumptions and obligations");
            let mut shared = left.items.iter().filter(|item| shared_item(&item.id)).peekable();
            if shared.peek().is_none() {
                ui.weak("No shared assumptions or unresolved obligations are recorded.");
            }
            for entry in shared {
                comparison_item(cx, ui, entry);
            }
            if left.truncated || right.truncated {
                ui.weak("The prerequisite expansion reached its limit. The comparison is partial.");
            }
            ui.columns(2, |columns| {
                for (ui, route) in columns.iter_mut().zip([left, right]) {
                    ui.strong(&route.label);
                    support_badge(ui, route.support);
                    let mut unique = route.items.iter().filter(|item| !shared_item(&item.id)).peekable();
                    if unique.peek().is_none() && route.groups.is_empty() {
                        ui.weak("No additional assumptions or unresolved obligations.");
                    }
                    for entry in unique {
                        comparison_item(cx, ui, entry);
                    }
                    route.groups.iter().for_each(|choice| group(cx, ui, choice, 0));
                    let ix = cx.s.ix.clone();
                    let linked: Vec<_> = route.required.iter().filter_map(|id| ix.node(id)).filter(|node| !node.lean.is_empty()).collect();
                    if !linked.is_empty() {
                        ui.strong("Required Lean-linked results");
                        for node in linked {
                            ui.horizontal_wrapped(|ui| {
                                cx.link(ui, &node.id);
                                ui.small(ix.formal(node).status.label());
                            });
                        }
                    }
                }
            });
        });
    });
}

fn comparison_item(cx: &mut Cx, ui: &mut Ui, entry: &graph::Item) {
    if entry.standing == graph::Standing::Assumed {
        ui.horizontal_wrapped(|ui| {
            ui.weak("Assumption");
            cx.link(ui, &entry.id);
        });
    } else {
        item(cx, ui, entry);
    }
}
fn item(cx: &mut Cx, ui: &mut Ui, i: &graph::Item) {
    ui.horizontal(|ui| {
        record_row(cx, ui, &i.id);
        if i.ready {
            theme::badge(ui, Tone::Blue, "▶", "ready");
        }
        if i.missing {
            theme::badge(ui, Tone::Red, "✖", "missing record");
        }
    });
}
fn group(cx: &mut Cx, ui: &mut Ui, g: &graph::Group, depth: usize) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Any one route for");
        cx.link(ui, &g.owner);
    });
    ui.indent((&g.owner, depth), |ui| {
        for r in &g.routes {
            ui.label(RichText::new(if r.live { r.label.clone() } else { format!("{} (failed or abandoned)", r.label) }).strong().color(if r.live { theme::TEXT } else { theme::DIM }));
            ui.indent(&r.label, |ui| {
                if r.items.is_empty() && r.nested.is_empty() && r.live {
                    ui.weak("nothing unresolved is recorded");
                }
                r.items.iter().for_each(|i| item(cx, ui, i));
                r.nested.iter().for_each(|n| group(cx, ui, n, depth + 1));
            });
        }
    });
}

// --- Failures -------------------------------------------------------------------------------------------------

pub fn obstructions(cx: &mut Cx, ui: &mut Ui) {
    let d = cx.s.d.clone();
    heading(ui, "Failed approaches and obstructions");
    ui.weak("A failed attempt is about the method. It does not make its target false; only a disproof or counterexample does.");
    if ui.button("+ Record a failed approach").clicked() {
        cx.acts.push(Act::NewNode(Some(NodeType::ProofStrategy), None));
    }
    if ui.button("+ Record a counterexample candidate").clicked() {
        cx.acts.push(Act::NewNode(Some(NodeType::Counterexample), None));
    }
    if d.obstructions.is_empty() {
        ui.weak("Nothing recorded yet.");
    }
    let mut by: BTreeMap<&str, Vec<&insight::ObstructionRow>> = BTreeMap::new();
    d.obstructions.iter().for_each(|o| by.entry(&o.target).or_default().push(o));
    for (t, v) in by {
        ui.add_space(6.0);
        if t.is_empty() {
            theme::section(ui, "Counterexamples and obstructions without a separate target");
        } else {
            theme::section(ui, "Target");
            record_row(cx, ui, t);
        }
        ui.indent(t, |ui| {
            for o in v {
                ui.horizontal(|ui| {
                    record_row(cx, ui, &o.id);
                    // Only documented failures have a failure kind; a counterexample is not a failed attempt.
                    ui.weak(match cx.s.ix.node(&o.id) {
                        Some(n) if n.failure.is_none() => n.kind.label(),
                        _ => o.kind.label(),
                    });
                });
                if let Some(f) = cx.s.ix.clone().node(&o.id).and_then(|n| n.failure.as_ref()) {
                    if !f.point_of_failure.is_empty() {
                        ui.indent(&o.id, |ui| cx.math(ui, &f.point_of_failure, 14.0));
                    }
                }
                ui.indent((&o.id, 1), |ui| {
                    for (k, x) in &o.affects {
                        ui.horizontal_wrapped(|ui| {
                            ui.weak(if *k == EdgeKind::RelatedTo { "Candidate target" } else { k.label() });
                            cx.link(ui, x);
                        });
                    }
                    if !o.counterexample.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            ui.weak("Counterexample");
                            cx.link(ui, &o.counterexample);
                        });
                    }
                    if !o.alternatives.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            ui.weak("Alternatives");
                            o.alternatives.iter().for_each(|a| cx.link(ui, a));
                        });
                    }
                });
            }
        });
    }
}

// --- Experiments ------------------------------------------------------------------------------------------------

enum Output {
    Table { head: Vec<String>, rows: Vec<Vec<String>>, total: usize },
    Json(Value),
    Image(egui::TextureHandle),
    Text(String),
    Error(String),
}

/// Minimal RFC 4180 reader; keeps at most `cap` rows but counts all of them.
pub fn csv(text: &str, sep: char, cap: usize) -> (Vec<Vec<String>>, usize) {
    let (mut rows, mut row, mut cell, mut total) = (vec![], vec![], String::new(), 0);
    let (mut quoted, mut it) = (false, text.trim_start_matches('\u{feff}').chars().peekable());
    let mut end = |row: &mut Vec<String>, cell: &mut String| {
        if !(row.is_empty() && cell.is_empty()) {
            row.push(std::mem::take(cell));
            total += 1;
            let r = std::mem::take(row);
            if rows.len() < cap {
                rows.push(r);
            }
        }
    };
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => {
                cell.push('"');
                it.next();
            }
            '"' => quoted = !quoted,
            '\n' if !quoted => end(&mut row, &mut cell),
            '\r' if !quoted => {}
            c if c == sep && !quoted => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    end(&mut row, &mut cell);
    (rows, total)
}

fn load_output(cx: &Cx, ui: &Ui, rel: &str) -> Output {
    let ext = rel.rsplit('.').next().unwrap_or("").to_lowercase();
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg") {
        let go = || -> Res<egui::TextureHandle> {
            let path = fsx::resolve(&cx.s.p.root, rel).map_err(|e| e.to_string())?;
            if std::fs::metadata(&path).map_err(|e| e.to_string())?.len() > fsx::MAX_TEXT_BYTES {
                return Err("image is larger than 32 MB".into());
            }
            let mut r = image::ImageReader::open(&path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
            let mut lim = image::Limits::default();
            (lim.max_image_width, lim.max_image_height, lim.max_alloc) = (Some(16384), Some(16384), Some(512 << 20));
            r.limits(lim);
            let i = r.decode().map_err(|e| e.to_string())?.thumbnail(2048, 2048).to_rgba8();
            let c = egui::ColorImage::from_rgba_unmultiplied([i.width() as _, i.height() as _], &i);
            Ok(ui.ctx().load_texture(rel, c, Default::default()))
        };
        return go().map_or_else(Output::Error, Output::Image);
    }
    let text = match cx.s.read(rel) {
        Ok(t) => t,
        Err(e) => return Output::Error(e),
    };
    match ext.as_str() {
        "csv" | "tsv" => {
            let (mut rows, total) = csv(&text, if ext == "csv" { ',' } else { '\t' }, 100_000);
            if rows.is_empty() {
                return Output::Text(String::new());
            }
            let head = rows.remove(0);
            Output::Table { head, rows, total: total - 1 }
        }
        "json" => serde_json::from_str(&text).map_or_else(|e| Output::Error(format!("not valid JSON: {e}")), Output::Json),
        _ => Output::Text(text),
    }
}

pub fn experiments(cx: &mut Cx, ui: &mut Ui) {
    let ix = cx.s.ix.clone();
    ui.horizontal(|ui| {
        heading(ui, "Experiments");
        if ui.button("+ New experiment").clicked() {
            cx.acts.push(Act::New(RecordKind::Experiment));
        }
    });
    ui.weak("Inspect recorded outputs or explicitly replay a saved command.");
    let all: Vec<&Experiment> = ix.records().filter_map(|r| if let Record::Experiment(e) = &**r { Some(e) } else { None }).collect();
    let nodes: Vec<&Node> = ix.nodes().filter(|n| n.kind.computational()).collect();
    if cx.v.experiment.as_ref().is_none_or(|e| !all.iter().any(|x| x.id == *e)) {
        cx.v.experiment = all.first().map(|e| e.id.clone());
    }
    ui.horizontal_wrapped(|ui| {
        for e in &all {
            let on = cx.v.experiment.as_ref() == Some(&e.id);
            if ui.selectable_label(on, &e.title).clicked() {
                cx.v.experiment = Some(e.id.clone());
                cx.acts.push(Act::Select(e.id.clone()));
            }
        }
    });
    ui.separator();
    if let Some(e) = all.iter().find(|e| cx.v.experiment.as_ref() == Some(&e.id)) {
        crate::replay_view::ui(&mut cx.v.replay, &cx.s.p, e, ui);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&e.title).strong().size(16.0));
            theme::badge(ui, if e.rigor == Rigor::Heuristic { Tone::Purple } else { Tone::Blue }, "∿", e.rigor.label());
            if ui.small_button("Edit").clicked() {
                cx.acts.push(Act::Open(Tab::Record(e.id.clone())));
            }
        });
        for (k, v) in [("Objective", &e.objective), ("Results", &e.results), ("Limitations", &e.limitations)] {
            if !v.is_empty() {
                cx.math(ui, &format!("**{k}.** {v}"), 15.0);
            }
        }
        egui::Grid::new("meta").num_columns(2).spacing([14.0, 3.0]).show(ui, |ui| {
            let map = |m: &serde_json::Map<String, Value>| m.iter().map(|(k, v)| format!("{k} = {}", v.as_str().map(String::from).unwrap_or_else(|| v.to_string()))).collect::<Vec<_>>().join(", ");
            for (k, v) in [
                ("Language", e.language.clone()),
                ("Parameters", map(&e.parameters)),
                ("Precision", e.precision.clone()),
                ("Seeds", e.seeds.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(", ")),
                ("Environment", map(&e.environment)),
                ("Reproduce", e.reproduce.clone()),
            ] {
                if !v.is_empty() {
                    ui.weak(k);
                    ui.add(egui::Label::new(RichText::new(v).monospace().size(12.5)).wrap());
                    ui.end_row();
                }
            }
        });
        if !e.records.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Supports or informs");
                e.records.iter().for_each(|i| cx.link(ui, i));
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.weak("Sources");
            for s in &e.sources {
                if ui.link(s).clicked() {
                    cx.acts.push(Act::Source(s.clone(), None));
                }
            }
        });
        for o in &e.outputs {
            theme::section(ui, o);
            ui.push_id(o, |ui| output(cx, ui, o));
        }
    } else {
        ui.weak("No experiments are recorded.");
    }
    if !nodes.is_empty() {
        theme::section(ui, "Computational evidence among the records");
        for n in nodes.iter().take(200) {
            ui.horizontal(|ui| {
                record_row(cx, ui, &n.id);
                ui.weak(n.rigor.unwrap_or_default().label());
            });
        }
    }
}

fn output(cx: &mut Cx, ui: &mut Ui, rel: &str) {
    let stamp = fsx::resolve(&cx.s.p.root, rel).ok().and_then(|p| p.metadata().ok()).map(|m| format!("{:?}{}", m.modified().ok(), m.len())).unwrap_or_default();
    if cx.v.outputs.get(rel).is_none_or(|o| o.0 != stamp) {
        let o = load_output(cx, ui, rel);
        cx.v.outputs.insert(rel.into(), (stamp, o));
    }
    let v = &mut *cx.v;
    let Some((_, o)) = v.outputs.get(rel) else { return };
    match o {
        Output::Error(e) => {
            ui.colored_label(theme::color(Tone::Red), e);
        }
        Output::Text(t) => {
            ScrollArea::both().max_height(320.0).show(ui, |ui| {
                let cut: String = t.chars().take(200_000).collect();
                ui.add(egui::Label::new(RichText::new(cut).monospace().size(12.0)).extend());
            });
        }
        Output::Image(t) => {
            ui.add(egui::Image::new(t).max_width(ui.available_width()).max_height(600.0));
        }
        Output::Json(j) => json(ui, "root", j, 0),
        Output::Table { head, rows, total } => {
            let n = head.len();
            let numeric: Vec<usize> = (0..n).filter(|&i| rows.iter().take(200).filter(|r| r.get(i).is_some_and(|c| c.parse::<f64>().is_ok())).count() * 2 > rows.len().min(200)).collect();
            if numeric.len() >= 2 {
                let sel = v.plot.entry(rel.into()).or_insert((numeric[0], numeric[1]));
                ui.horizontal(|ui| {
                    ui.weak("Plot");
                    for (l, s) in [("x", &mut sel.0), ("y", &mut sel.1)] {
                        ComboBox::from_id_salt(l).selected_text(format!("{l}: {}", head.get(*s).map_or("", |h| h))).show_ui(ui, |ui| {
                            for &i in &numeric {
                                ui.selectable_value(s, i, &head[i]);
                            }
                        });
                    }
                });
                let pts: Vec<[f64; 2]> = rows.iter().filter_map(|r| Some([r.get(sel.0)?.parse().ok()?, r.get(sel.1)?.parse().ok()?])).filter(|p: &[f64; 2]| p[0].is_finite() && p[1].is_finite()).collect();
                plot(ui, &pts, head.get(sel.0).map_or("", |s| s), head.get(sel.1).map_or("", |s| s));
            }
            ui.weak(if *total > rows.len() { format!("First {} of {total} rows", rows.len()) } else { format!("{total} rows") });
            ScrollArea::horizontal().show(ui, |ui| {
                TableBuilder::new(ui).striped(true).max_scroll_height(260.0).columns(Column::auto().at_least(70.0).resizable(true), n).header(20.0, |mut h| {
                    head.iter().for_each(|c| {
                        h.col(|ui| {
                            ui.strong(c);
                        });
                    });
                })
                .body(|b| {
                    b.rows(19.0, rows.len(), |mut r| {
                        let i = r.index();
                        for c in 0..n {
                            r.col(|ui| {
                                ui.label(rows[i].get(c).map_or("", |s| s));
                            });
                        }
                    })
                });
            });
        }
    }
}

fn json(ui: &mut Ui, name: &str, v: &Value, depth: usize) {
    const CAP: usize = 300;
    let node = |ui: &mut Ui, label: String, len: usize, f: &mut dyn FnMut(&mut Ui)| {
        egui::CollapsingHeader::new(RichText::new(label).monospace()).id_salt((name, depth)).default_open(depth < 2 && len < 30).show(ui, |ui| {
            f(ui);
            if len > CAP {
                ui.weak(format!("and {} more", len - CAP));
            }
        });
    };
    match v {
        Value::Object(m) => node(ui, format!("{name} {{{}}}", m.len()), m.len(), &mut |ui| m.iter().take(CAP).for_each(|(k, v)| json(ui, k, v, depth + 1))),
        Value::Array(a) if a.iter().any(|x| x.is_object() || x.is_array()) => node(ui, format!("{name} [{}]", a.len()), a.len(), &mut |ui| a.iter().take(CAP).enumerate().for_each(|(i, v)| json(ui, &i.to_string(), v, depth + 1))),
        v => {
            let mut s = v.to_string();
            if s.chars().count() > 2000 {
                s = s.chars().take(2000).collect::<String>() + "…";
            }
            ui.add(egui::Label::new(RichText::new(format!("{name}: {s}")).monospace().size(12.5)).wrap());
        }
    }
}

fn ticks(lo: f64, hi: f64) -> Vec<f64> {
    let raw = (hi - lo) / 5.0;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].iter().map(|m| m * mag).find(|s| *s >= raw).unwrap_or(raw);
    let first = (lo / step).ceil() as i64;
    (first..first + 12).map(|i| i as f64 * step).take_while(|t| *t <= hi + step * 1e-9).collect()
}
fn num(x: f64) -> String {
    if x != 0.0 && !(1e-3..1e6).contains(&x.abs()) { format!("{x:.1e}") } else { format!("{}", (x * 1e6).round() / 1e6) }
}

/// Scatter plot of recorded values; no interpolation or fitting.
fn plot(ui: &mut Ui, pts: &[[f64; 2]], xl: &str, yl: &str) {
    if pts.is_empty() {
        return;
    }
    let range = |k: usize| {
        let (a, b) = pts.iter().fold((f64::MAX, f64::MIN), |m, p| (m.0.min(p[k]), m.1.max(p[k])));
        if a == b { (a - 0.5 - a.abs() * 1e-6, b + 0.5 + b.abs() * 1e-6) } else { (a - (b - a) * 0.03, b + (b - a) * 0.05) }
    };
    let ((x0, x1), (y0, y1)) = (range(0), range(1));
    let (all, resp) = ui.allocate_exact_size(vec2(ui.available_width().min(760.0), 250.0), Sense::hover());
    let r = Rect::from_min_max(all.min + vec2(64.0, 20.0), all.max - vec2(10.0, 36.0));
    let p = ui.painter_at(all);
    p.rect_filled(r, 0.0, theme::PANEL);
    let at = |x: f64, y: f64| pos2(r.left() + ((x - x0) / (x1 - x0)) as f32 * r.width(), r.bottom() - ((y - y0) / (y1 - y0)) as f32 * r.height());
    let f = FontId::proportional(11.0);
    for t in ticks(x0, x1) {
        let a = at(t, y0);
        p.vline(a.x, r.y_range(), Stroke::new(1.0, theme::RAISED));
        p.text(a + vec2(0.0, 4.0), Align2::CENTER_TOP, num(t), f.clone(), theme::DIM);
    }
    for t in ticks(y0, y1) {
        let a = at(x0, t);
        p.hline(r.x_range(), a.y, Stroke::new(1.0, theme::RAISED));
        p.text(a - vec2(6.0, 0.0), Align2::RIGHT_CENTER, num(t), f.clone(), theme::DIM);
    }
    p.text(pos2(r.center().x, all.bottom()), Align2::CENTER_BOTTOM, xl, f.clone(), theme::TEXT);
    p.text(all.left_top(), Align2::LEFT_TOP, yl, f.clone(), theme::TEXT);
    // Skip points that would land on an already painted pixel.
    let mut seen = std::collections::HashSet::new();
    let mut near: Option<(f32, [f64; 2], Pos2)> = None;
    for q in pts {
        let a = at(q[0], q[1]);
        if let Some(h) = resp.hover_pos() {
            let d = h.distance_sq(a);
            if d < 200.0 && near.is_none_or(|n| d < n.0) {
                near = Some((d, *q, a));
            }
        }
        if seen.insert((a.x as i32, a.y as i32)) {
            p.circle_filled(a, 2.2, theme::ACCENT);
        }
    }
    if let Some((_, q, a)) = near {
        p.circle_stroke(a, 5.0, Stroke::new(1.5, Color32::WHITE));
        resp.on_hover_text(format!("{xl} = {}\n{yl} = {}", q[0], q[1]));
    }
}

// --- References, journal, history -----------------------------------------------------------------------------

pub fn references(cx: &mut Cx, ui: &mut Ui) {
    let ix = cx.s.ix.clone();
    ui.horizontal(|ui| {
        heading(ui, "References");
        if ui.button("+ New reference").clicked() {
            cx.acts.push(Act::New(RecordKind::Reference));
        }
    });
    let mut v: Vec<&Reference> = ix.records().filter_map(|r| if let Record::Reference(x) = &**r { Some(x) } else { None }).collect();
    v.sort_by_key(|r| (r.authors.first().cloned().unwrap_or_default(), r.year));
    if !v.is_empty() && ui.button("Export bibliography…").clicked() {
        if let Some(file) = rfd::FileDialog::new().set_file_name("references.bib").add_filter("BibTeX", &["bib"]).save_file() {
            match std::fs::write(&file, literature::bibliography(v.iter().copied())) {
                Ok(()) => cx.s.toast(format!("Exported {}", file.display()), false),
                Err(error) => cx.s.toast(format!("{}: {error}", file.display()), true),
            }
        }
    }
    if v.is_empty() {
        ui.weak("No references are recorded.");
    }
    for r in v {
        ui.add_space(6.0);
        record_row(cx, ui, &r.id);
        ui.indent(&r.id, |ui| {
            ui.label(citation(r));
            ui.horizontal_wrapped(|ui| {
                for (l, u) in [("DOI", &r.doi), ("arXiv", &r.arxiv), ("URL", &r.url)] {
                    if !u.is_empty() {
                        let full = match l {
                            "DOI" if !u.starts_with("http") => format!("https://doi.org/{u}"),
                            "arXiv" if !u.starts_with("http") => format!("https://arxiv.org/abs/{u}"),
                            _ => u.clone(),
                        };
                        if ui.link(format!("{l}: {u}")).clicked() {
                            cx.v.url = Some(full);
                        }
                    }
                }
                if ui.small_button("Copy BibTeX").clicked() {
                    ui.ctx().copy_text(literature::bibtex(r));
                }
            });
            if !r.notes.is_empty() {
                cx.math(ui, &r.notes, 14.0);
            }
            let used: Vec<String> = ix.backlinks(&r.id).map(|x| x.0.clone()).filter(|x| ix.exists(x)).collect();
            if !used.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.weak("Cited by");
                    used.iter().for_each(|i| cx.link(ui, i));
                });
            }
        });
    }
}

pub const MILESTONE_TAG: &str = "milestone";

pub fn milestones(cx: &mut Cx, ui: &mut Ui) {
    ui.horizontal(|ui| {
        heading(ui, "Project milestones");
        if ui.button("+ New milestone").clicked() {
            cx.acts.push(Act::NewMilestone);
        }
    });
    journal_entries(cx, ui, true);
}

pub fn journal(cx: &mut Cx, ui: &mut Ui) {
    let d = cx.s.d.clone();
    ui.horizontal(|ui| {
        heading(ui, "Research journal");
        ui.selectable_value(&mut cx.v.journal_events, false, "Entries");
        ui.selectable_value(&mut cx.v.journal_events, true, "Change log");
        if ui.button("+ New entry").clicked() {
            cx.acts.push(Act::New(RecordKind::Journal));
        }
        if ui.button("Git history").clicked() {
            cx.acts.push(Act::Open(Tab::History));
        }
    });
    if cx.v.journal_events {
        ui.weak("Changes to project files observed while this application or `mathres sync` was running.");
        for e in d.events.iter().take(400) {
            event_row(cx, ui, e);
        }
        if d.events.is_empty() {
            ui.weak("No changes observed yet.");
        }
        return;
    }
    journal_entries(cx, ui, false);
}

fn journal_entries(cx: &mut Cx, ui: &mut Ui, milestones_only: bool) {
    let ix = cx.s.ix.clone();
    let mut v: Vec<&JournalEntry> = ix
        .records()
        .filter_map(|r| match &**r {
            Record::Journal(entry) if !milestones_only || entry.tags.iter().any(|tag| tag == MILESTONE_TAG) => Some(entry),
            _ => None,
        })
        .collect();
    v.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
    if v.is_empty() {
        ui.weak(if milestones_only { "No milestones yet." } else { "No entries yet." });
    }
    for j in v.iter().take(200) {
        theme::section(ui, &format!("{}  {}", j.at.get(..10).unwrap_or(&j.at), j.title));
        ui.horizontal_wrapped(|ui| {
            ui.weak(format!("{} {}", j.kind.label(), j.author));
            if ui.small_button("Edit").clicked() {
                cx.acts.push(Act::Open(Tab::Record(j.id.clone())));
            }
        });
        cx.math(ui, &j.body, 15.0);
        cx.links(ui, &j.records);
    }
}

pub fn history(cx: &mut Cx, ui: &mut Ui) {
    let root = cx.s.p.root.clone();
    ui.horizontal(|ui| {
        heading(ui, "Git history");
        if ui.button("Reload").clicked() {
            cx.v.history = None;
        }
        if ui.button("Uncommitted changes").clicked() {
            cx.v.history_diff = Some(git::diff(&root, None, None).map_err(|e| e.to_string()));
        }
    });
    ui.weak("Read only. This application never commits, pushes or rewrites history.");
    let h = cx.v.history.get_or_insert_with(|| git::log(&root, None, 100).map_err(|e| e.to_string())).clone();
    match h {
        Err(e) => {
            ui.weak(format!("No history available: {e}"));
        }
        Ok(v) => {
            for c in v {
                let t = format!("{}  {}  {}  ({})", c.hash.get(..8).unwrap_or(&c.hash), c.date.get(..10).unwrap_or(&c.date), c.subject, c.author);
                if ui.add(Button::selectable(false, RichText::new(t).size(13.0)).truncate()).clicked() {
                    cx.v.history_diff = Some(git::diff(&root, None, Some(&c.hash)).map_err(|e| e.to_string()));
                }
            }
        }
    }
    let Some(d) = cx.v.history_diff.clone() else { return };
    ui.separator();
    match d {
        Err(e) => {
            ui.colored_label(theme::color(Tone::Red), e);
        }
        Ok(t) if t.trim().is_empty() => {
            ui.weak("No differences");
        }
        Ok(t) => {
            for l in t.lines().take(3000) {
                let c = if l.starts_with("@@") {
                    theme::ACCENT
                } else if l.starts_with('+') {
                    theme::color(Tone::Green)
                } else if l.starts_with('-') {
                    theme::color(Tone::Red)
                } else {
                    theme::TEXT
                };
                ui.label(RichText::new(l).monospace().size(12.0).color(c));
            }
        }
    }
}

// --- Verification -----------------------------------------------------------------------------------------------

pub fn verification(cx: &mut Cx, ui: &mut Ui) {
    let ix = cx.s.ix.clone();
    heading(ui, "Lean verification");
    ui.label("Runs the local Lean toolchain when you ask for it. Results are tied to file fingerprints and become stale when a source changes.");
    let mut decls: BTreeMap<String, Vec<(String, LeanDecl)>> = BTreeMap::new();
    for n in ix.nodes() {
        for l in &n.lean {
            decls.entry(l.decl().into()).or_default().push((n.id.clone(), l.to_full()));
        }
    }
    ui.horizontal(|ui| {
        if ui.add_enabled(!decls.is_empty(), Button::new("Verify all…")).clicked() {
            cx.acts.push(Act::Verify(vec![]));
        }
        let due: Vec<String> = decls.iter().filter(|(d, _)| !matches!(ix.decl_status(d).status, FormalStatus::Verified | FormalStatus::VerifiedWithAssumptions)).flat_map(|(_, v)| v.iter().map(|x| x.0.clone())).collect();
        if ui.add_enabled(!due.is_empty(), Button::new("Verify those not up to date…")).clicked() {
            cx.acts.push(Act::Verify(due));
        }
        if cx.s.verify.running.is_some() && ui.button("Stop").clicked() {
            cx.s.cancel_verification();
        }
    });
    if let Some(r) = cx.s.verify.running.clone() {
        theme::section(ui, "Queue");
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("{}: {}", r.source_file, r.decls.join(", ")));
        });
        for p in &cx.s.verify.queue {
            ui.weak(format!("waiting: {}", p.source_file));
        }
    }
    if !cx.s.verify.log.is_empty() {
        egui::CollapsingHeader::new("Output").default_open(true).show(ui, |ui| log(ui, &cx.s.verify.log, 220.0));
    }
    theme::section(ui, &format!("Linked declarations ({})", decls.len()));
    if decls.is_empty() {
        ui.weak("No record links a Lean declaration. Add one in a record's Lean section.");
    }
    for (d, users) in decls.iter().take(500) {
        let f = ix.decl_status(d);
        let id = ui.make_persistent_id(("decl", d));
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
            .show_header(ui, |ui| {
                theme::badge(ui, f.status.tone(), theme::formal_icon(f.status), f.status.label()).on_hover_text(&f.why);
                ui.monospace(d);
                users.iter().for_each(|u| cx.link(ui, &u.0));
            })
            .body(|ui| {
                ui.label(&f.why);
                let ev = ix.evidence(d);
                for (u, l) in users {
                    let Some(node) = ix.node(u) else { continue };
                    let current = lean_review::current_evidence(&ix, l);
                    let previous = lean_review::get(node, l);
                    theme::section(ui, "Informal and formal statements");
                    ui.columns(2, |c| {
                        c[0].strong("Informal statement");
                        cx.math(&mut c[0], &node.statement, 14.0);
                        for (label, items) in [("Hypotheses", &node.hypotheses), ("Conclusions", &node.conclusions)] {
                            if !items.is_empty() {
                                c[0].strong(label);
                                for item in items { cx.math(&mut c[0], item, 14.0); }
                            }
                        }
                        c[1].strong("Lean declaration type");
                        let t = current.map(|e| e.formal_statement.as_str()).unwrap_or("Available after a current local Lean check.");
                        c[1].add(egui::Label::new(RichText::new(t).monospace().size(12.5)).wrap());
                    });
                    if let Some(review) = &previous {
                        let label = format!("{} · {}", review.decision.label(), review.at);
                        if review.matches(node, current) {
                            ui.label(label);
                        } else {
                            ui.colored_label(theme::color(Tone::Yellow), format!("{label} · Review needs rechecking"));
                        }
                        if !review.note.is_empty() { ui.label(&review.note); }
                    } else if l.correspondence != Correspondence::Unreviewed {
                        ui.weak(format!("Earlier review has no version information · {}", l.correspondence.label()));
                    }
                    if let Some(evidence) = current {
                        ui.push_id((u, d, &l.file), |ui| {
                            let key = ui.make_persistent_id("correspondence-review");
                            let (mut decision, mut note) = ui.data(|data| data.get_temp::<(Correspondence, String)>(key))
                                .unwrap_or_else(|| previous.as_ref().map_or((l.correspondence, String::new()), |review| (review.decision, review.note.clone())));
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Human review");
                                enum_combo(ui, "corr", &mut decision, &[Correspondence::Faithful, Correspondence::Disputed], Correspondence::label);
                            });
                            let label = ui.label("Review notes");
                            ui.add(TextEdit::multiline(&mut note).desired_rows(2).hint_text("For example, a missing hypothesis or a stronger quantifier")).labelled_by(label.id);
                            let can_save = decision != Correspondence::Unreviewed;
                            if ui.add_enabled(can_save, Button::new("Save correspondence review")).clicked() {
                                let review = lean_review::Review::capture(node, evidence, decision, note.clone());
                                let current_draft = cx.s.records.get(u).and_then(|edit| edit.draft.as_node()).unwrap_or(node);
                                if !review.matches(current_draft, Some(evidence)) {
                                    cx.s.toast("Save or discard edits to the informal statement before reviewing it.", true);
                                } else {
                                    cx.s.modify(u, |r| {
                                        if let Record::Node(n) = r {
                                            review.save(n, l);
                                            for x in n.lean.iter_mut().filter(|x| x.decl() == l.decl && x.file().unwrap_or_default() == l.file) {
                                                *x = LeanLink::Full(LeanDecl { correspondence: decision, ..x.to_full() });
                                            }
                                        }
                                    });
                                }
                            }
                            ui.data_mut(|data| data.insert_temp(key, (decision, note)));
                        });
                    }
                }
                if let Some((fl, line)) = ix.locate(d) {
                    if ui.link(format!("{fl}:{line}")).clicked() {
                        cx.acts.push(Act::Source(fl, Some(line)));
                    }
                }
                for (i, (e, _)) in ev.iter().take(5).enumerate() {
                    theme::section(ui, if i == 0 { "Latest evidence" } else { "Earlier evidence" });
                    editor::evidence(cx, ui, e);
                }
            });
    }
}

fn log(ui: &mut Ui, v: &[String], h: f32) {
    ScrollArea::vertical().id_salt("log").max_height(h).stick_to_bottom(true).auto_shrink([false, true]).show_rows(ui, 16.0, v.len(), |ui, r| {
        for l in &v[r] {
            ui.add(egui::Label::new(RichText::new(l).monospace().size(12.0)).truncate());
        }
    });
}

pub fn console(cx: &mut Cx, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.selectable_value(&mut cx.v.console_verify, false, "Application");
        ui.selectable_value(&mut cx.v.console_verify, true, "Lean output");
    });
    if cx.v.console_verify {
        log(ui, &cx.s.verify.log, f32::INFINITY);
        return;
    }
    let entries = &cx.s.log;
    ScrollArea::vertical().id_salt("application_log").stick_to_bottom(true).auto_shrink([false, true]).show_rows(ui, 16.0, entries.len(), |ui, rows| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        for entry in &entries[rows] {
            let text = RichText::new(&entry.text).monospace().size(12.0);
            if let Some((id, rel)) = &entry.record {
                let available = cx.s.ix.entry(id).is_some_and(|current| &current.rel == rel);
                let link = egui::Link::new(text);
                if ui.add_enabled(available, link).on_hover_text(rel).clicked() {
                    cx.acts.push(Act::Open(Tab::Record(id.clone())));
                }
            } else {
                ui.add(egui::Label::new(text).truncate());
            }
        }
    });
}

// --- Diagnostics -------------------------------------------------------------------------------------------------

#[derive(Default, PartialEq, Clone, Copy)]
enum DiagFilter {
    #[default]
    All,
    Only(Severity),
}

pub fn diagnostics(cx: &mut Cx, ui: &mut Ui) {
    let (d, ix) = (cx.s.d.clone(), cx.s.ix.clone());
    ui.horizontal(|ui| {
        let n = |s| d.diagnostics.iter().filter(|d| d.severity == s).count();
        ui.selectable_value(&mut cx.v.diag, DiagFilter::All, format!("All {}", d.diagnostics.len()));
        for (s, l) in [(Severity::Error, "errors"), (Severity::Warning, "warnings"), (Severity::Info, "notes")] {
            ui.selectable_value(&mut cx.v.diag, DiagFilter::Only(s), format!("{} {l}", n(s)));
        }
    });
    let v: Vec<_> = d.diagnostics.iter().filter(|x| cx.v.diag == DiagFilter::All || cx.v.diag == DiagFilter::Only(x.severity)).collect();
    if v.is_empty() {
        ui.weak("No problems found.");
    }
    ScrollArea::vertical().auto_shrink(false).show_rows(ui, 20.0, v.len(), |ui, r| {
        for x in &v[r] {
            ui.horizontal(|ui| {
                let (c, i) = theme::severity(x.severity);
                ui.colored_label(c, i).on_hover_text(x.code);
                if ix.exists(&x.record) {
                    cx.link(ui, &x.record);
                } else if !x.file.is_empty() && ui.link(&x.file).clicked() {
                    cx.acts.push(Act::Source(x.file.clone(), None));
                }
                ui.add(egui::Label::new(&x.message).truncate()).on_hover_text(format!("{}\n{}", x.message, x.file));
            });
        }
    });
}

// --- Handoff ---------------------------------------------------------------------------------------------------------

#[derive(Default)]
pub struct HandoffView {
    queue: bool,
    pub opts: Options,
    pub result: Option<Res<Handoff>>,
    json: bool,
    shown: String,
    check: String,
}

pub fn handoff(cx: &mut Cx, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.selectable_value(&mut cx.v.handoff.queue, false, "Context handoff");
        ui.selectable_value(&mut cx.v.handoff.queue, true, "Task queue");
    });
    if cx.v.handoff.queue {
        crate::agent_queue::ui(cx, ui);
        return;
    }
    let (ix, d, p) = (cx.s.ix.clone(), cx.s.d.clone(), cx.s.p.clone());
    let mut h = std::mem::take(&mut cx.v.handoff);
    let side = egui::Frame::new().inner_margin(egui::Margin { right: 12, ..Default::default() });
    egui::Panel::left("handoff-options").default_size(300.0).frame(side).show(ui, |ui| {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            heading(ui, "AI handoff");
            ui.weak("Builds a text package from the project files. Nothing is sent: you copy or export it yourself.");
            theme::section(ui, "Focus records");
            let mut del = None;
            for (i, id) in h.opts.focus.iter().enumerate() {
                ui.horizontal(|ui| {
                    cx.link(ui, id);
                    if ui.small_button("✖").clicked() {
                        del = Some(i);
                    }
                });
            }
            if let Some(i) = del {
                h.opts.focus.remove(i);
            }
            let sel: Vec<String> = cx.s.selected.iter().filter(|s| ix.exists(s) && !h.opts.focus.contains(s)).cloned().collect();
            if ui.add_enabled(!sel.is_empty(), Button::new("+ Add selected records")).clicked() {
                h.opts.focus.extend(sel);
            }
            if h.opts.focus.is_empty() {
                ui.weak("Without a focus, the objectives are used.");
            }
            ui.horizontal(|ui| {
                ui.label("Area");
                ComboBox::from_id_salt("ha").selected_text(if h.opts.area.is_empty() { "any" } else { &h.opts.area }).show_ui(ui, |ui| {
                    ui.selectable_value(&mut h.opts.area, String::new(), "any");
                    for a in ix.areas() {
                        ui.selectable_value(&mut h.opts.area, a.clone(), a);
                    }
                });
            });
            theme::section(ui, "Contents");
            ui.add(egui::Slider::new(&mut h.opts.depth, 0..=8).text("dependency depth"));
            ui.horizontal(|ui| {
                for (x, n) in [(Detail::Metadata, "Titles"), (Detail::Statements, "Statements"), (Detail::Proofs, "Proofs")] {
                    ui.selectable_value(&mut h.opts.detail, x, n);
                }
            });
            ui.checkbox(&mut h.opts.dependency_proofs, "Proofs of dependencies too");
            ui.checkbox(&mut h.opts.obligations, "Unresolved obligations");
            ui.checkbox(&mut h.opts.failed_approaches, "Failed approaches and obstructions");
            ui.checkbox(&mut h.opts.evidence, "Lean status and evidence");
            ui.checkbox(&mut h.opts.paths_only, "File paths instead of contents");
            let mut limit = h.opts.max_chars;
            if ui.add(egui::DragValue::new(&mut limit).speed(500).prefix("limit ").suffix(" characters")).on_hover_text("0 means no limit").changed() {
                h.opts.max_chars = limit;
            }
            theme::section(ui, "Only changes since a checkpoint");
            let checks = snapshot::checkpoints(&p);
            ComboBox::from_id_salt("hc").selected_text(h.opts.since.as_deref().unwrap_or("everything")).show_ui(ui, |ui| {
                ui.selectable_value(&mut h.opts.since, None, "everything");
                for c in checks {
                    ui.selectable_value(&mut h.opts.since, Some(c.clone()), c);
                }
            });
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut h.check).hint_text("checkpoint name").desired_width(150.0));
                if ui.add_enabled(ids::check(&h.check).is_ok(), Button::new("Save checkpoint")).clicked() {
                    match snapshot::save_checkpoint(&p, &h.check, &ix) {
                        Ok(()) => cx.s.toast(format!("Checkpoint {} saved", h.check), false),
                        Err(e) => cx.s.toast(e.to_string(), true),
                    }
                }
            });
            theme::section(ui, "Format");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut h.json, false, "Markdown");
                ui.selectable_value(&mut h.json, true, "JSON");
            });
        });
    });
    let key = format!("{:?}{}{}", h.opts, h.json, ix.revision);
    if h.result.is_none() || key != h.shown {
        h.result = Some(context::generate(&p, &ix, &d.an, &h.opts, h.json).map_err(|e| e.to_string()));
        h.shown = key;
    }
    egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| match &h.result {
        Some(Ok(r)) => {
            ui.horizontal_wrapped(|ui| {
                let has_draft = cx.v.agent_queue.has_draft();
                let draft = ui.add_enabled(!has_draft, Button::new("Create task from handoff"))
                    .on_disabled_hover_text("Finish or cancel the current task draft first.");
                if draft.clicked() {
                    let subject = match h.opts.focus.as_slice() {
                        [id] => ix.get(id).map(|record| record.title()),
                        _ if !h.opts.area.is_empty() => Some(h.opts.area.clone()),
                        _ => None,
                    };
                    cx.v.agent_queue.draft_task(agent_tasks::Brief {
                        title: subject.map_or_else(|| format!("{} handoff", p.manifest.title), |subject| format!("Handoff for {subject}")),
                        context: r.text.clone(),
                        ..Default::default()
                    });
                    h.queue = true;
                }
                if ui.button("Copy").clicked() {
                    ui.ctx().copy_text(r.text.clone());
                    cx.s.toast("Copied to the clipboard", false);
                }
                if ui.button("Export…").clicked() {
                    let name = if h.json { "handoff.json" } else { "handoff.md" };
                    if let Some(f) = rfd::FileDialog::new().set_file_name(name).save_file() {
                        match fsx::atomic_write(&f, r.text.as_bytes(), &Expect::Any, None) {
                            Ok(_) => cx.s.toast(format!("Exported {}", f.display()), false),
                            Err(e) => cx.s.toast(e.to_string(), true),
                        }
                    }
                }
                ui.label(format!("{} records · {} characters · roughly {} tokens", r.included.len(), r.chars, r.approx_tokens)).on_hover_text("Estimated as characters divided by four; real tokenizers differ");
                if !r.omitted.is_empty() {
                    ui.colored_label(theme::color(Tone::Yellow), format!("⚠ {} omitted for size", r.omitted.len())).on_hover_text(r.omitted.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
                }
            });
            ui.separator();
            let lines: Vec<&str> = r.text.lines().collect();
            ScrollArea::both().auto_shrink(false).show_rows(ui, 16.0, lines.len(), |ui, g| {
                for l in &lines[g] {
                    ui.add(egui::Label::new(RichText::new(*l).monospace().size(12.5)).extend());
                }
            });
        }
        Some(Err(e)) => {
            ui.colored_label(theme::color(Tone::Red), e);
        }
        None => {}
    });
    cx.v.handoff = h;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn csv_handles_quotes_and_limits() {
        let (r, n) = csv("a,b\r\n\"x, \"\"y\"\"\",2\n3,\"l1\nl2\"", ',', 10);
        assert_eq!((r.len(), n), (3, 3));
        assert_eq!(r[1], ["x, \"y\"", "2"]);
        assert_eq!(r[2][1], "l1\nl2");
        assert_eq!(csv("a\nb\nc\n", ',', 2), (vec![vec!["a".into()], vec!["b".into()]], 3));
    }
    #[test]
    fn ticks_cover_the_range() {
        let t = ticks(0.0, 103.0);
        assert!(t.len() >= 3 && t[0] == 0.0 && *t.last().unwrap() <= 103.0);
        assert!(!ticks(-1e-9, 1e-9).is_empty() && ticks(1e15, 1e15 + 4.0).len() < 13);
    }
}
