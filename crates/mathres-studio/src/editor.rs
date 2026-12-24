//! Record forms, the split-pane document editor, the source viewer and the inspector.

use crate::app::{Act, Cx, Res, Tab};
use crate::graph_view::support_badge;
use crate::mathview::check_tex;
use crate::session::Edit;
use crate::theme;
use eframe::egui::{self, text::LayoutJob, vec2, Align, Button, Color32, ComboBox, FontId, Key, Layout, Modifiers, RichText, ScrollArea, TextEdit, TextFormat, Ui};
use mathres_core::validate::split_source;
use mathres_core::*;
use serde_json::Value;
use std::collections::BTreeMap;

// --- Small form widgets ---------------------------------------------------------------------------

pub fn enum_combo<T: Copy + PartialEq>(ui: &mut Ui, id: &str, v: &mut T, all: &[T], label: fn(T) -> &'static str) {
    ComboBox::from_id_salt(id).selected_text(label(*v)).width(170.0).show_ui(ui, |ui| {
        for &x in all {
            ui.selectable_value(v, x, label(x));
        }
    });
}

pub fn string_list(ui: &mut Ui, id: &str, v: &mut Vec<String>, hint: &str) {
    let mut del = None;
    for (i, s) in v.iter_mut().enumerate() {
        ui.push_id((id, i), |ui| {
            ui.horizontal(|ui| {
                ui.add(TextEdit::multiline(s).desired_rows(1).hint_text(hint).desired_width(ui.available_width() - 34.0));
                if ui.small_button("✖").clicked() {
                    del = Some(i);
                }
            });
        });
    }
    if let Some(i) = del {
        v.remove(i);
    }
    if ui.small_button("+ Add").clicked() {
        v.push(String::new());
    }
}

fn line(ui: &mut Ui, label: &str, v: &mut String) {
    ui.label(RichText::new(label).color(theme::DIM).size(12.0));
    ui.add(TextEdit::singleline(v).desired_width(f32::INFINITY));
}
fn area(cx: &Cx, ui: &mut Ui, label: &str, v: &mut String, rows: usize) {
    ui.label(RichText::new(label).color(theme::DIM).size(12.0));
    code_edit(cx.s, ui, v, rows, ui.available_width());
}

/// Record references: chips with a picker that searches existing ids.
fn id_list(cx: &mut Cx, ui: &mut Ui, label: &str, v: &mut Vec<String>) {
    ui.label(RichText::new(label).color(theme::DIM).size(12.0));
    let key = ui.make_persistent_id(("idlist", label));
    let mut del = None;
    ui.horizontal_wrapped(|ui| {
        for (i, id) in v.iter().enumerate() {
            cx.link(ui, id);
            if ui.push_id((label, i), |ui| ui.small_button("✖")).inner.clicked() {
                del = Some(i);
            }
        }
    });
    if let Some(i) = del {
        v.remove(i);
    }
    let mut text: String = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let r = ui.add(TextEdit::singleline(&mut text).id(key.with("edit")).hint_text("add by id or title…").desired_width(230.0));
    let mut pick = None;
    if !text.trim().is_empty() {
        let hits = search::search(&cx.s.ix, cx.s.an(), &search::Query::parse(&text), 6);
        ui.horizontal_wrapped(|ui| {
            for h in hits.iter().filter(|h| !v.contains(&h.id)) {
                if ui.small_button(format!("+ {}", h.id)).on_hover_text(&h.title).clicked() {
                    pick = Some(h.id.clone());
                }
            }
        });
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && ids::check(text.trim()).is_ok() {
            pick = Some(text.trim().to_string());
        }
    }
    if let Some(p) = pick {
        if !v.contains(&p) {
            v.push(p);
        }
        text.clear();
    }
    ui.data_mut(|d| d.insert_temp(key, text));
}

fn comma(ui: &mut Ui, label: &str, v: &mut Vec<String>) {
    let mut s = v.join(", ");
    ui.label(RichText::new(label).color(theme::DIM).size(12.0));
    if ui.add(TextEdit::singleline(&mut s).hint_text("comma separated").desired_width(f32::INFINITY)).changed() {
        // Keep a trailing separator while typing.
        *v = s.split(',').map(|t| t.trim_start().to_string()).collect();
        if v.iter().all(|t| t.is_empty()) {
            v.clear();
        }
    }
}

// --- Syntax highlighting ----------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub enum Lang {
    Markdown,
    Lean,
    Other,
}

const LEAN_KW: &[&str] = &[
    "theorem", "lemma", "def", "abbrev", "axiom", "structure", "inductive", "class", "instance", "namespace", "end", "section", "import", "open",
    "variable", "example", "by", "where", "fun", "let", "have", "show", "from", "match", "with", "if", "then", "else", "do", "return", "noncomputable",
    "private", "protected", "unfold", "simp", "exact", "intro", "apply", "rw", "induction", "cases", "omega", "decide", "rfl",
];
const CODE_KW: &[&str] = &[
    "def", "return", "import", "from", "for", "in", "if", "else", "elif", "while", "class", "with", "as", "assert", "fn", "let", "mut", "pub", "use", "struct",
    "enum", "impl", "match", "const", "int", "double", "void", "include", "None", "True", "False", "true", "false", "null",
];

pub fn highlight(text: &str, lang: Lang, size: f32) -> LayoutJob {
    let mono = FontId::monospace(size);
    let mut job = LayoutJob::default();
    let (kw, com, strc, math) = (Color32::from_rgb(0xc5, 0x8a, 0xd8), Color32::from_rgb(0x75, 0x86, 0x74), Color32::from_rgb(0xc9, 0x9d, 0x78), Color32::from_rgb(0x86, 0xc5, 0xd8));
    let mut put = |s: &str, c: Color32| job.append(s, 0.0, TextFormat::simple(mono.clone(), c));
    if lang == Lang::Markdown {
        let (mut fence, mut display) = (false, false);
        for l in text.split_inclusive('\n') {
            let t = l.trim_start();
            if t.starts_with("```") {
                fence = !fence;
                put(l, com);
            } else if fence {
                put(l, strc);
            } else if t.starts_with('#') && !display {
                put(l, theme::ACCENT);
            } else if t.starts_with("\\begin{") || t.starts_with("\\end{") {
                put(l, kw);
            } else {
                let mut inline = false;
                let mut rest = l;
                while let Some(i) = rest.find(['$', '[']) {
                    let on = inline || display;
                    if let Some(r) = rest[i..].strip_prefix("$$") {
                        put(&rest[..i], if on { math } else { theme::TEXT });
                        put("$$", math);
                        display = !display;
                        rest = r;
                    } else if rest[i..].starts_with('$') {
                        put(&rest[..i], if on { math } else { theme::TEXT });
                        put("$", math);
                        inline = !inline;
                        rest = &rest[i + 1..];
                    } else if let Some(j) = rest[i..].find("]]").filter(|_| rest[i..].starts_with("[[") && !on) {
                        put(&rest[..i], theme::TEXT);
                        put(&rest[i..i + j + 2], theme::ACCENT);
                        rest = &rest[i + j + 2..];
                    } else {
                        put(&rest[..i + 1], if on { math } else { theme::TEXT });
                        rest = &rest[i + 1..];
                    }
                }
                put(rest, if inline || display { math } else { theme::TEXT });
            }
        }
        return job;
    }
    let words = if lang == Lang::Lean { LEAN_KW } else { CODE_KW };
    let mut block = false;
    for l in text.split_inclusive('\n') {
        if lang == Lang::Lean && (block || l.trim_start().starts_with("/-")) {
            block = !l.contains("-/");
            put(l, com);
            continue;
        }
        let cut = match lang {
            Lang::Lean => l.find("--"),
            _ => [l.find('#').filter(|_| !l.trim_start().starts_with("#include")), l.find("//").filter(|_| !l.contains("://"))].into_iter().flatten().min(),
        };
        let (code, comment) = l.split_at(cut.unwrap_or(l.len()));
        let mut word = String::new();
        let mut quoted = false;
        let flush = |w: &mut String, q: bool, put: &mut dyn FnMut(&str, Color32)| {
            if !w.is_empty() {
                let c = if q { strc } else if words.contains(&w.as_str()) { kw } else { theme::TEXT };
                put(w, c);
                w.clear();
            }
        };
        for ch in code.chars() {
            if ch == '"' {
                if !quoted {
                    flush(&mut word, false, &mut put);
                }
                word.push(ch);
                if quoted {
                    flush(&mut word, true, &mut put);
                }
                quoted = !quoted;
            } else if quoted || ch.is_alphanumeric() || ch == '_' {
                word.push(ch);
            } else {
                flush(&mut word, false, &mut put);
                put(ch.encode_utf8(&mut [0; 4]), theme::TEXT);
            }
        }
        flush(&mut word, quoted, &mut put);
        put(comment, com);
    }
    job
}

/// Multiline editor with Markdown/LaTeX highlighting.
fn code_edit(session: &crate::session::Session, ui: &mut Ui, v: &mut String, rows: usize, width: f32) -> egui::text_edit::TextEditOutput {
    let mut lay = |ui: &Ui, b: &dyn egui::TextBuffer, w: f32| {
        // Highlighting a long proof on every frame would be wasteful, so cache by content.
        type Cache = egui::cache::FrameCache<LayoutJob, Hl>;
        let mut j = ui.memory_mut(|m| m.caches.cache::<Cache>().get(b.as_str()).clone());
        j.wrap.max_width = w;
        ui.fonts_mut(|f| f.layout_job(j))
    };
    crate::math_input::edit(ui, session, v, |ui, v| {
        TextEdit::multiline(v).desired_rows(rows).desired_width(width).layouter(&mut lay).lock_focus(false).show(ui)
    })
}
#[derive(Default)]
struct Hl;
impl egui::cache::ComputerMut<&str, LayoutJob> for Hl {
    fn compute(&mut self, s: &str) -> LayoutJob {
        highlight(s, Lang::Markdown, 13.0)
    }
}

// --- Edit buffer chrome -------------------------------------------------------------------------------

enum Cmd {
    Save,
    Mine,
    Theirs,
    Merge,
}

fn chrome<T: Clone + PartialEq>(ui: &mut Ui, e: &mut Edit<T>) -> Option<Cmd> {
    let mut cmd = None;
    if ui.add_enabled(e.dirty() && e.conflict.is_none(), Button::new("Save")).clicked() {
        cmd = Some(Cmd::Save);
    }
    if ui.add_enabled(e.can_undo(), Button::new("↶")).on_hover_text("Undo").clicked() {
        e.undo();
    }
    if ui.add_enabled(e.can_redo(), Button::new("↷")).on_hover_text("Redo").clicked() {
        e.redo();
    }
    let state = if e.rel.is_none() { "not saved yet" } else if e.dirty() { "modified" } else { "saved" };
    ui.weak(state);
    cmd
}

/// Conflict and error banner below the toolbar.
fn banner<T: Clone + PartialEq>(ui: &mut Ui, e: &Edit<T>, mergeable: bool) -> Option<Cmd> {
    let mut cmd = None;
    if e.conflict.is_some() {
        let c = theme::color(Tone::Red);
        egui::Frame::new().stroke(egui::Stroke::new(1.0, c)).inner_margin(6).corner_radius(3).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(c, "⚠ This file was changed by another program while you were editing. Nothing has been overwritten.");
                if mergeable && ui.button("Merge both").clicked() {
                    cmd = Some(Cmd::Merge);
                }
                if ui.button("Use the version on disk").clicked() {
                    cmd = Some(Cmd::Theirs);
                }
                if ui.button("Keep my version").on_hover_text("Your next save replaces the version on disk (a backup is kept)").clicked() {
                    cmd = Some(Cmd::Mine);
                }
            });
        });
    }
    if let Some(x) = &e.error {
        ui.colored_label(theme::color(Tone::Red), x);
    }
    cmd
}

fn split(ui: &mut Ui, id: &str, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    let w = ui.available_width();
    if w < 620.0 {
        // Too narrow for two panes.
        let key = ui.make_persistent_id((id, "preview"));
        let mut prev: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut prev, false, "Edit");
            ui.selectable_value(&mut prev, true, "Preview");
        });
        ui.data_mut(|d| d.insert_temp(key, prev));
        ScrollArea::vertical().id_salt((id, prev)).auto_shrink(false).show(ui, |ui| if prev { right(ui) } else { left(ui) });
        return;
    }
    egui::Panel::right(egui::Id::unique((id, "split"))).default_size(w * 0.5).size_range(220.0..=w - 260.0).frame(egui::Frame::new().inner_margin(egui::Margin { left: 12, ..Default::default() })).show(ui, |ui| {
        ScrollArea::vertical().id_salt((id, "r")).auto_shrink(false).show(ui, right);
    });
    egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(egui::Margin { right: 10, ..Default::default() })).show(ui, |ui| {
        ScrollArea::vertical().id_salt((id, "l")).auto_shrink(false).show(ui, left);
    });
}

// --- Record editor ----------------------------------------------------------------------------------

pub fn record(cx: &mut Cx, ui: &mut Ui, id: &str) {
    if !cx.s.records.contains_key(id) && !cx.s.edit_record(id) {
        ui.weak(if cx.s.loading { "Loading…" } else { "This record does not exist or has no valid version. Its file may have been removed." });
        return;
    }
    // Taken out so the form can borrow the session for lookups.
    let Some(mut e) = cx.s.records.remove(id) else { return };
    let mut cmd = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(id).monospace().strong());
        if matches!(e.draft, Record::Evidence(_)) {
            ui.weak("Verification evidence cannot be edited.");
        } else {
            cmd = chrome(ui, &mut e);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Delete…").clicked() {
                cx.acts.push(Act::AskDelete(vec![id.into()]));
            }
            if let Record::Node(n) = &e.draft {
                if ui.button("Graph").clicked() {
                    cx.acts.push(Act::ShowInGraph(id.into()));
                }
                let rel = cx.s.ix.proof_path(n).unwrap_or_else(|| Project::proof_rel(id));
                let has = cx.s.ix.docs.contains_key(&rel);
                if ui.button(if has { "Open proof" } else { "Write proof" }).clicked() {
                    cx.acts.push(Act::Open(Tab::Doc(rel)));
                }
            }
        });
    });
    cmd = banner(ui, &e, true).or(cmd);
    ui.separator();
    let mut draft = e.draft.clone();
    let shown = e.draft.clone();
    let cell = std::cell::RefCell::new(&mut *cx);
    split(
        ui,
        id,
        |ui| {
            let cx = &mut **cell.borrow_mut();
            match &mut draft {
                Record::Node(n) => node_form(cx, ui, n),
                Record::Edge(x) => edge_form(cx, ui, x),
                Record::Task(t) => task_form(cx, ui, t),
                Record::Experiment(x) => experiment_form(cx, ui, x),
                Record::Reference(r) => reference_form(cx, ui, r),
                Record::Journal(j) => journal_form(cx, ui, j),
                Record::Evidence(_) => {}
            }
            extra_fields(ui, &shown);
        },
        |ui| preview(&mut cell.borrow_mut(), ui, &shown),
    );
    e.draft = draft;
    e.track();
    cx.s.records.insert(id.into(), e);
    match cmd {
        Some(Cmd::Save) => {
            cx.s.save_record(id);
        }
        Some(Cmd::Merge) => cx.s.merge(id),
        Some(c) => {
            if let Some(e) = cx.s.records.get_mut(id) {
                if matches!(c, Cmd::Mine) { e.keep_mine() } else { e.take_theirs() }
            }
        }
        None => {}
    }
}

fn extra_fields(ui: &mut Ui, r: &Record) {
    if !r.extra().is_empty() {
        theme::section(ui, "Other fields in the file (kept unchanged)");
        for (k, v) in r.extra() {
            ui.monospace(format!("{k}: {v}"));
        }
    }
}

fn node_form(cx: &mut Cx, ui: &mut Ui, n: &mut Node) {
    reproduction_form(cx, ui, &mut n.extra);
    line(ui, "Title", &mut n.title);
    egui::Grid::new("st").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        ui.label("Type");
        enum_combo(ui, "ty", &mut n.kind, NodeType::ALL, NodeType::label);
        ui.end_row();
        ui.label("Mathematical status");
        enum_combo(ui, "ms", &mut n.math_status, MathStatus::ALL, MathStatus::label);
        ui.end_row();
        ui.label("Review");
        enum_combo(ui, "rs", &mut n.review_status, ReviewStatus::ALL, ReviewStatus::label);
        ui.end_row();
        ui.label("Workflow");
        enum_combo(ui, "ws", &mut n.workflow_status, WorkflowStatus::ALL, WorkflowStatus::label);
        ui.end_row();
    });
    ui.horizontal(|ui| {
        ui.label("Formal status:");
        let f = cx.s.ix.formal(n);
        theme::badge(ui, f.status.tone(), theme::formal_icon(f.status), f.status.label()).on_hover_text(f.why);
        ui.weak("derived from evidence, not editable");
    });
    if n.kind.computational() {
        ui.horizontal(|ui| {
            ui.label("Rigor");
            let mut r = n.rigor.unwrap_or_default();
            enum_combo(ui, "rigor", &mut r, Rigor::ALL, Rigor::label);
            if r != n.rigor.unwrap_or_default() {
                n.rigor = Some(r);
            }
        });
    }
    area(cx, ui, "Statement (Markdown with LaTeX)", &mut n.statement, 5);
    if n.kind == NodeType::Counterexample {
        let original = counterexample::get(n);
        let mut candidate = original.clone();
        egui::CollapsingHeader::new("Counterexample workbench").default_open(true).show(ui, |ui| {
            id_list(cx, ui, "Target claims", &mut candidate.targets);
            let ix = cx.s.ix.clone();
            for target in &candidate.targets {
                if let Some(claim) = ix.node(target) {
                    ui.push_id(target, |ui| {
                        ui.collapsing(&claim.title, |ui| {
                            cx.math(ui, &claim.statement, 14.0);
                            for hypothesis in &claim.hypotheses {
                                ui.weak("Hypothesis");
                                cx.math(ui, hypothesis, 14.0);
                            }
                            for conclusion in &claim.conclusions {
                                ui.weak("Conclusion");
                                cx.math(ui, conclusion, 14.0);
                            }
                        });
                    });
                }
            }
            area(cx, ui, "Candidate object or parameters", &mut candidate.specimen, 3);
            area(cx, ui, "Why the target hypotheses hold", &mut candidate.hypotheses_satisfied, 3);
            area(cx, ui, "Calculation that breaks the conclusion", &mut candidate.calculation, 4);
        });
        if candidate != original {
            counterexample::set(n, &candidate);
        }
    }
    ui.label(RichText::new("Hypotheses").color(theme::DIM).size(12.0));
    string_list(ui, "hyp", &mut n.hypotheses, "hypothesis");
    ui.label(RichText::new("Conclusions").color(theme::DIM).size(12.0));
    string_list(ui, "con", &mut n.conclusions, "conclusion");
    id_list(cx, ui, "Depends on (all are required)", &mut n.depends_on);

    egui::CollapsingHeader::new(format!("Alternative proof strategies ({})", n.strategies.len())).default_open(!n.strategies.is_empty()).show(ui, |ui| {
        ui.weak("One complete strategy is enough. Entries inside a strategy are all required.");
        let mut del = None;
        for (i, s) in n.strategies.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(TextEdit::singleline(&mut s.title).hint_text("strategy title").desired_width(130.0));
                        enum_combo(ui, "ss", &mut s.status, StrategyStatus::ALL, StrategyStatus::label);
                        if ui.small_button("✖").clicked() {
                            del = Some(i);
                        }
                    });
                    requirements(cx, ui, &mut s.requires);
                    ui.add(TextEdit::singleline(&mut s.note).hint_text("note").desired_width(f32::INFINITY));
                });
            });
        }
        if let Some(i) = del {
            n.strategies.remove(i);
        }
        if ui.button("+ Strategy").clicked() {
            n.strategies.push(Strategy { id: format!("s{}", n.strategies.len() + 1), ..Default::default() });
        }
    });

    let failed = n.math_status == MathStatus::FailedApproach || n.failure.is_some() || n.kind == NodeType::Obstruction;
    egui::CollapsingHeader::new("Failure analysis").default_open(failed).show(ui, |ui| {
        let Some(f) = &mut n.failure else {
            if ui.button("Document a failure or obstruction").clicked() {
                n.failure = Some(Failure::default());
            }
            return;
        };
        line(ui, "Target (record id); its status is not affected", &mut f.target);
        ui.horizontal(|ui| {
            ui.label("This is an");
            enum_combo(ui, "fk", &mut f.kind, FailureKind::ALL, FailureKind::label);
        });
        ui.label("Assumptions used");
        string_list(ui, "fa", &mut f.assumptions, "assumption");
        area(cx, ui, "Point of failure", &mut f.point_of_failure, 2);
        area(cx, ui, "Invalid inference or obstruction", &mut f.invalid_inference, 2);
        line(ui, "Counterexample (record id)", &mut f.counterexample);
        area(cx, ui, "Might still work if", &mut f.might_work_if, 2);
        id_list(cx, ui, "Alternative approaches", &mut f.alternatives);
    });

    egui::CollapsingHeader::new(format!("Lean declarations ({})", n.lean.len())).default_open(!n.lean.is_empty()).show(ui, |ui| {
        let mut del = None;
        for (i, l) in n.lean.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                let mut d = l.to_full();
                let before = d.clone();
                ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut d.decl).hint_text("Full.declaration.name").desired_width(170.0));
                    ui.add(TextEdit::singleline(&mut d.file).hint_text("file (optional)").desired_width(110.0));
                    if ui.small_button("✖").clicked() {
                        del = Some(i);
                    }
                });
                ui.weak("Review correspondence in Verification after checking the declaration.");
                if d != before {
                    *l = LeanLink::Full(d);
                }
            });
        }
        if let Some(i) = del {
            n.lean.remove(i);
        }
        if ui.button("+ Declaration").clicked() {
            n.lean.push(LeanLink::Full(LeanDecl::default()));
        }
    });

    egui::CollapsingHeader::new("Organisation and provenance").show(ui, |ui| {
        line(ui, "Research area (use / for sub-areas)", &mut n.area);
        comma(ui, "Tags", &mut n.tags);
        id_list(cx, ui, "References", &mut n.references);
        id_list(cx, ui, "Tasks", &mut n.tasks);
        ui.label("Source files (path or path:line)");
        string_list(ui, "src", &mut n.sources, "path:line");
        line(ui, "Proof file elsewhere in the project", &mut n.proof_file);
        area(cx, ui, "Short inline proof", &mut n.proof, 3);
        line(ui, "Author", &mut n.author);
        line(ui, "Provenance", &mut n.provenance);
        line(ui, "Confidence", &mut n.confidence);
        area(cx, ui, "Review notes", &mut n.review_notes, 2);
    });
}

/// Flat requirements plus nested any/all groups, edited as JSON when nested.
fn requirements(cx: &mut Cx, ui: &mut Ui, v: &mut Vec<Requirement>) {
    let nested = v.iter().any(|r| !matches!(r, Requirement::Id(_)));
    if !nested {
        let mut ids: Vec<String> = v.iter().filter_map(|r| if let Requirement::Id(s) = r { Some(s.clone()) } else { None }).collect();
        let before = ids.clone();
        id_list(cx, ui, "Requires", &mut ids);
        if ids != before {
            *v = ids.into_iter().map(Requirement::Id).collect();
        }
        if ui.small_button("+ Any-of group").on_hover_text("Adds a nested group; nested groups are edited as JSON").clicked() {
            v.push(Requirement::Any { any: vec![] });
        }
        return;
    }
    let key = ui.make_persistent_id("reqjson");
    let current = serde_json::to_string(v).unwrap_or_default();
    let (mut text, base): (String, String) = ui.data(|d| d.get_temp(key)).unwrap_or_else(|| (current.clone(), current.clone()));
    if base != current {
        text = current.clone();
    }
    ui.weak("Nested groups: {\"any\": [...]} or {\"all\": [...]}");
    ui.add(TextEdit::multiline(&mut text).code_editor().desired_rows(2).desired_width(f32::INFINITY));
    let mut base = current;
    match serde_json::from_str::<Vec<Requirement>>(&text) {
        Ok(x) => {
            *v = x;
            base = serde_json::to_string(v).unwrap_or_default();
        }
        Err(e) => {
            ui.colored_label(theme::color(Tone::Red), format!("not applied: {e}"));
        }
    }
    ui.data_mut(|d| d.insert_temp(key, (text, base)));
}

fn edge_form(cx: &mut Cx, ui: &mut Ui, e: &mut Edge) {
    line(ui, "From", &mut e.from);
    enum_combo(ui, "ek", &mut e.kind, EdgeKind::ALL, EdgeKind::label);
    line(ui, "To", &mut e.to);
    for i in [&e.from, &e.to] {
        cx.link(ui, i);
    }
    ui.weak(if e.kind.is_logical() { "Proof dependency: part of cycle and obligation analysis." } else { "Research relationship: no logical consequence." });
    area(cx, ui, "Note", &mut e.note, 3);
    line(ui, "Author", &mut e.author);
}

fn task_form(cx: &mut Cx, ui: &mut Ui, t: &mut Task) {
    if let Some(anchor) = passage::Passage::from_task(t) {
        if ui.link(format!("Proof passage · {}:{}", anchor.path, anchor.line)).clicked() {
            match anchor.locate(&cx.s.p) {
                Ok(line) => cx.acts.push(Act::Source(anchor.path, Some(line))),
                Err(error) => cx.s.toast(error.to_string(), true),
            }
        }
    }
    line(ui, "Title", &mut t.title);
    ui.horizontal(|ui| {
        enum_combo(ui, "ts", &mut t.status, TaskStatus::ALL, TaskStatus::label);
        enum_combo(ui, "tp", &mut t.priority, Priority::ALL, Priority::label);
    });
    line(ui, "Assigned to (person or external agent)", &mut t.assignee);
    area(cx, ui, "Objective", &mut t.objective, 2);
    area(cx, ui, "Description", &mut t.description, 4);
    id_list(cx, ui, "Related records", &mut t.records);
    id_list(cx, ui, "Resulting records", &mut t.results);
    id_list(cx, ui, "Waits for tasks", &mut t.depends_on);
    line(ui, "Parent task", &mut t.parent);
    theme::section(ui, "Acceptance criteria");
    let mut del = None;
    for (i, c) in t.acceptance.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                let (mut text, mut done) = (c.text().to_string(), c.done());
                let a = ui.checkbox(&mut done, "").changed();
                let b = ui.add(TextEdit::singleline(&mut text).desired_width(ui.available_width() - 34.0)).changed();
                if a || b {
                    *c = Criterion::Item { text, done };
                }
                if ui.small_button("✖").clicked() {
                    del = Some(i);
                }
            });
        });
    }
    if let Some(i) = del {
        t.acceptance.remove(i);
    }
    if ui.small_button("+ Criterion").clicked() {
        t.acceptance.push(Criterion::Item { text: String::new(), done: false });
    }
    theme::section(ui, "Progress notes");
    for p in &t.progress {
        ui.horizontal_wrapped(|ui| {
            if let Progress::Entry { at, by, .. } = p {
                ui.weak(format!("{at} {by}"));
            }
            ui.label(p.note());
        });
    }
    let key = ui.make_persistent_id("newnote");
    let mut s: String = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.add(TextEdit::singleline(&mut s).hint_text("add a note").desired_width(ui.available_width() - 60.0));
        if ui.button("Add").clicked() && !s.trim().is_empty() {
            t.progress.push(Progress::Entry { at: fsx::now(), by: String::new(), note: std::mem::take(&mut s) });
        }
    });
    ui.data_mut(|d| d.insert_temp(key, s));
    egui::CollapsingHeader::new("Grouping").show(ui, |ui| {
        line(ui, "Research area", &mut t.area);
        line(ui, "Milestone", &mut t.milestone);
        line(ui, "Packet", &mut t.packet);
        line(ui, "Strategy", &mut t.strategy);
        comma(ui, "Tags", &mut t.tags);
        ui.label("Deliverables");
        string_list(ui, "del", &mut t.deliverables, "deliverable");
    });
}

fn json_map(ui: &mut Ui, label: &str, m: &mut serde_json::Map<String, Value>) {
    ui.label(RichText::new(label).color(theme::DIM).size(12.0));
    let mut del = None;
    for (k, v) in m.iter_mut() {
        ui.horizontal(|ui| {
            ui.add_sized([110.0, 18.0], egui::Label::new(RichText::new(k).monospace()).truncate());
            let mut s = v.as_str().map(String::from).unwrap_or_else(|| v.to_string());
            if ui.add(TextEdit::singleline(&mut s).desired_width(200.0)).changed() {
                *v = match serde_json::from_str::<Value>(&s) {
                    Ok(x) if !v.is_string() || x.is_number() => x,
                    _ => Value::String(s),
                };
            }
            if ui.small_button("✖").clicked() {
                del = Some(k.clone());
            }
        });
    }
    if let Some(k) = del {
        m.shift_remove(&k);
    }
    let key = ui.make_persistent_id(("newkey", label));
    let mut s: String = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.add(TextEdit::singleline(&mut s).hint_text("name").desired_width(110.0));
        if ui.small_button("+ Add").clicked() && !s.trim().is_empty() {
            m.entry(std::mem::take(&mut s)).or_insert(Value::String(String::new()));
        }
    });
    ui.data_mut(|d| d.insert_temp(key, s));
}

fn experiment_form(cx: &mut Cx, ui: &mut Ui, x: &mut Experiment) {
    reproduction_form(cx, ui, &mut x.extra);
    line(ui, "Title", &mut x.title);
    area(cx, ui, "Objective", &mut x.objective, 2);
    ui.horizontal(|ui| {
        ui.label("What it establishes");
        enum_combo(ui, "xr", &mut x.rigor, Rigor::ALL, Rigor::label);
    });
    line(ui, "Language", &mut x.language);
    ui.label("Source files");
    string_list(ui, "xs", &mut x.sources, "path");
    ui.label("Output files");
    string_list(ui, "xo", &mut x.outputs, "path");
    json_map(ui, "Parameters", &mut x.parameters);
    line(ui, "Numerical precision", &mut x.precision);
    let mut seeds: Vec<String> = x.seeds.iter().map(|s| s.as_str().map(String::from).unwrap_or_else(|| s.to_string())).collect();
    let before = seeds.clone();
    comma(ui, "Random seeds", &mut seeds);
    if seeds != before {
        x.seeds = seeds.into_iter().map(|s| serde_json::from_str::<Value>(&s).ok().filter(|v| v.is_number()).unwrap_or(Value::String(s))).collect();
    }
    json_map(ui, "Environment", &mut x.environment);
    area(cx, ui, "Results", &mut x.results, 4);
    area(cx, ui, "Limitations", &mut x.limitations, 2);
    area(cx, ui, "How to reproduce (never run automatically)", &mut x.reproduce, 2);
    id_list(cx, ui, "Related records", &mut x.records);
    line(ui, "Research area", &mut x.area);
    comma(ui, "Tags", &mut x.tags);
    line(ui, "Author", &mut x.author);
}

fn reproduction_form(cx: &Cx, ui: &mut Ui, extra: &mut serde_json::Map<String, Value>) {
    ui.collapsing("Reproduction recipe", |ui| {
        let original = reproduction::recipe(extra);
        let mut recipe = original.clone();
        area(cx, ui, "Command", &mut recipe.command, 2);
        ui.label("Replay executable, then arguments (one per row)");
        string_list(ui, "recipe-argv", &mut recipe.argv, "executable or argument");
        line(ui, "Working directory (project-relative)", &mut recipe.directory);
        area(cx, ui, "Expected output", &mut recipe.expected, 2);
        ui.label("Input files (project-relative)");
        string_list(ui, "recipe-inputs", &mut recipe.inputs, "path/to/input");
        if recipe != original {
            reproduction::set_recipe(extra, &recipe);
        }
    });
}

fn reference_form(cx: &mut Cx, ui: &mut Ui, r: &mut Reference) {
    line(ui, "Title", &mut r.title);
    ui.label("Authors");
    string_list(ui, "au", &mut r.authors, "author");
    let mut y = r.year.map(|y| y.to_string()).unwrap_or_default();
    line(ui, "Year", &mut y);
    if y.trim().is_empty() || y.trim().parse::<i32>().is_ok() {
        r.year = y.trim().parse().ok();
    }
    line(ui, "Venue", &mut r.venue);
    line(ui, "DOI", &mut r.doi);
    line(ui, "arXiv", &mut r.arxiv);
    line(ui, "URL", &mut r.url);
    line(ui, "Local file", &mut r.file);
    area(cx, ui, "Notes", &mut r.notes, 4);
    area(cx, ui, "BibTeX", &mut r.bibtex, 4);
    comma(ui, "Tags", &mut r.tags);
    ui.separator();
    ui.strong("Literature annotations");
    let mut notes = literature::annotations(r);
    let before = notes.clone();
    let mut remove = None;
    for (index, note) in notes.iter_mut().enumerate() {
        ui.push_id(&note.id, |ui| {
            if cx.v.literature_target.as_ref().is_some_and(|(id, target)| id == &r.id && target == &note.id) {
                ui.scroll_to_cursor(Some(Align::Center));
                cx.v.literature_target = None;
            }
            line(ui, "Page, theorem, or equation", &mut note.locator);
            line(ui, "Direct URL (optional)", &mut note.url);
            area(cx, ui, "Annotation", &mut note.note, 3);
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Copy annotation link").clicked() {
                    ui.ctx().copy_text(literature::link(&r.id, &note.id));
                }
                if !note.url.trim().is_empty() && ui.small_button("Open source").clicked() {
                    cx.v.url = Some(note.url.trim().into());
                }
                if ui.small_button("Remove annotation").clicked() {
                    remove = Some(index);
                }
            });
        });
    }
    if let Some(index) = remove {
        notes.remove(index);
    }
    if ui.button("+ Annotation").clicked() {
        notes.push(literature::Annotation {
            id: ids::generate("annotation", "", |id| notes.iter().any(|note| note.id == id)), ..Default::default()
        });
    }
    if notes != before {
        literature::set_annotations(r, &notes);
    }
}

fn journal_form(cx: &mut Cx, ui: &mut Ui, j: &mut JournalEntry) {
    line(ui, "Title", &mut j.title);
    ui.horizontal(|ui| {
        enum_combo(ui, "jk", &mut j.kind, JournalKind::ALL, JournalKind::label);
        ui.weak(&j.at);
    });
    area(cx, ui, "Entry", &mut j.body, 10);
    id_list(cx, ui, "Records", &mut j.records);
    line(ui, "Author", &mut j.author);
    comma(ui, "Tags", &mut j.tags);
}

/// A node's proof text, read once per project change instead of every frame. `None` if missing or over the load limit.
fn proof_cached(cx: &Cx, ui: &Ui, n: &Node) -> Option<std::sync::Arc<str>> {
    let key = egui::Id::unique(("proof-text", n.id.as_str()));
    let stamp = (cx.s.ix.revision, cx.s.ix.proof_path(n));
    if let Some((s, t)) = ui.data(|d| d.get_temp::<((u64, Option<String>), Option<std::sync::Arc<str>>)>(key)) {
        if s == stamp {
            return t;
        }
    }
    let t: Option<std::sync::Arc<str>> = cx.s.ix.proof_text(&cx.s.p, n).map(Into::into);
    ui.data_mut(|d| d.insert_temp(key, (stamp, t.clone())));
    t
}

/// Rendered view of a record, used next to the form and in the inspector.
fn preview(cx: &mut Cx, ui: &mut Ui, r: &Record) {
    let md = |t: &str| t.trim().is_empty();
    match r {
        Record::Node(n) => {
            node_view(cx, ui, n, 16.0);
            let draft = cx.s.ix.proof_path(n).and_then(|p| cx.s.docs.get(&p).map(|d| std::sync::Arc::<str>::from(d.draft.as_str())));
            if let Some(t) = draft.or_else(|| proof_cached(cx, ui, n)) {
                ui.separator();
                cx.math(ui, &t, 15.0);
            } else if !md(&n.proof) {
                ui.separator();
                cx.math(ui, &n.proof.clone(), 15.0);
            }
        }
        Record::Task(t) => {
            cx.math(ui, &format!("# {}\n\n{}\n\n{}", t.title, t.objective, t.description), 15.0);
            cx.links(ui, &t.records);
        }
        Record::Experiment(x) => {
            theme::badge(ui, if x.rigor == Rigor::Heuristic { Tone::Purple } else { Tone::Blue }, "∿", x.rigor.label());
            cx.math(ui, &format!("# {}\n\n{}\n\n**Results.** {}\n\n**Limitations.** {}", x.title, x.objective, x.results, x.limitations), 15.0);
        }
        Record::Reference(r) => cx.math(ui, &format!("# {}\n\n{}\n\n{}", r.title, citation(r), r.notes), 15.0),
        Record::Journal(j) => cx.math(ui, &format!("# {}\n\n{}", j.title, j.body), 15.0),
        Record::Edge(e) => {
            cx.math(ui, &format!("[[{}]] *{}* [[{}]]\n\n{}", e.from, e.kind.label().to_lowercase(), e.to, e.note), 15.0);
        }
        Record::Evidence(e) => evidence(cx, ui, e),
    }
}

pub fn citation(r: &Reference) -> String {
    let mut v = vec![r.authors.join(", ")];
    v.push(r.venue.clone());
    v.extend(r.year.map(|y| y.to_string()));
    v.retain(|s| !s.is_empty());
    v.join(". ")
}

fn node_view(cx: &mut Cx, ui: &mut Ui, n: &Node, size: f32) {
    cx.math(ui, &format!("**{}** ({})", n.kind.label(), n.title), size);
    if n.statement.trim().is_empty() {
        ui.weak("No statement recorded");
    } else {
        cx.math(ui, &n.statement, size);
    }
    for (l, v) in [("Hypotheses", &n.hypotheses), ("Conclusions", &n.conclusions)] {
        if !v.is_empty() {
            let items: String = v.iter().map(|h| format!("- {}\n", h.replace('\n', "\n  "))).collect();
            cx.math(ui, &format!("**{l}.**\n\n{items}"), size - 1.0);
        }
    }
}

// --- Document editor --------------------------------------------------------------------------------

pub fn document(cx: &mut Cx, ui: &mut Ui, rel: &str) {
    if !cx.s.docs.contains_key(rel) && too_large_to_edit(cx.s, rel) {
        ui.label(format!("{rel} is large, so it opens in the streamed view instead of being loaded whole."));
        ui.weak("Select a line there and choose Edit lines. Only the lines you edit are loaded, and saving streams the rest of the file.");
        if ui.button("View streamed").clicked() {
            cx.acts.push(Act::Source(rel.into(), None));
        }
        return;
    }
    if let Err(e) = cx.s.edit_doc(rel) {
        ui.colored_label(theme::color(Tone::Red), e);
        return;
    }
    let Some(mut e) = cx.s.docs.remove(rel) else { return };
    let owner = rel.strip_prefix(".mathres/proofs/").and_then(|r| r.strip_suffix(".md")).map(String::from);
    let mut cmd = None;
    let find_key = ui.make_persistent_id(("find", rel));
    let mut find: Option<String> = ui.data(|d| d.get_temp(find_key)).unwrap_or(None);
    let mut jump = false;
    ui.horizontal_wrapped(|ui| {
        if let Some(o) = owner.as_ref().filter(|o| cx.s.ix.exists(o)) {
            ui.label("Proof of");
            cx.link(ui, o);
        } else {
            ui.monospace(rel);
        }
        if e.rel.is_none() && e.draft.is_empty() {
            ui.weak("new document, created on first save");
        } else {
            cmd = chrome(ui, &mut e);
        }
        if ui.selectable_label(find.is_some(), "Find").on_hover_text("Ctrl+F").clicked() || ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            find = if find.is_some() { None } else { Some(String::new()) };
        }
        if let Some(f) = &mut find {
            let r = ui.add(TextEdit::singleline(f).hint_text("find").desired_width(140.0));
            let n = if f.is_empty() { 0 } else { e.draft.to_lowercase().matches(&f.to_lowercase()).count() };
            ui.weak(format!("{n} matches"));
            jump = ui.small_button("Next").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
        }
        ui.menu_button("Insert", |ui| {
            for (n, t) in [
                ("Theorem", "\n\\begin{theorem}[Title]\n\n\\end{theorem}\n"),
                ("Lemma", "\n\\begin{lemma}\n\n\\end{lemma}\n"),
                ("Proof", "\n\\begin{proof}\n\n\\end{proof}\n"),
                ("Numbered equation", "\n$$\n\n\\label{eq:name}\n$$\n"),
                ("Record link", "[[record-id]]"),
            ] {
                if ui.button(n).clicked() {
                    e.draft.push_str(t);
                    ui.close();
                }
            }
        });
    });
    cmd = banner(ui, &e, false).or(cmd);
    ui.separator();
    let mut text = e.draft.clone();
    let shown = e.draft.clone();
    let f = find.clone().unwrap_or_default();
    let session = &*cx.s;
    split(
        ui,
        rel,
        |ui| {
            let rows = ((ui.available_height() / 17.0) as usize).max(12);
            let mut out = code_edit(session, ui, &mut text, rows, f32::INFINITY);
            if jump && !f.is_empty() {
                let chars: Vec<char> = text.to_lowercase().chars().collect();
                let pat: Vec<char> = f.to_lowercase().chars().collect();
                let from = out.state.cursor.char_range().map_or(0, |r| r.primary.index.0.max(r.secondary.index.0));
                let hit = |s: usize| (s..chars.len().saturating_sub(pat.len() - 1)).find(|&i| chars[i..i + pat.len()] == pat[..]);
                if let Some(i) = hit(from).or_else(|| hit(0)) {
                    let c = |k: usize| egui::text::CCursor::new(k);
                    out.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(c(i), c(i + pat.len()))));
                    out.state.store(ui.ctx(), out.response.id);
                    let at = out.galley.pos_from_cursor(c(i)).translate(out.galley_pos.to_vec2());
                    ui.scroll_to_rect(at, Some(Align::Center));
                    out.response.request_focus();
                }
            }
        },
        |ui| {
            let title = |id: &str| session.ix.get(id).map(|record| record.title());
            let mut renderer = crate::mathview::Renderer { cache: cx.math, size: 16.0, click: None, title: &title, images: None };
            renderer.show(ui, &shown);
            if let Some(click) = renderer.click {
                cx.acts.push(Act::Click(click));
            }
        },
    );
    e.draft = text;
    e.track();
    cx.s.docs.insert(rel.into(), e);
    ui.data_mut(|d| d.insert_temp(find_key, find));
    match cmd {
        Some(Cmd::Save) => {
            cx.s.save_doc(rel);
        }
        Some(c) => {
            if let Some(e) = cx.s.docs.get_mut(rel) {
                if matches!(c, Cmd::Mine) { e.keep_mine() } else { e.take_theirs() }
            }
        }
        None => {}
    }
}

/// Formulas in a document that cannot be typeset.
pub fn broken_formulas(text: &str) -> Vec<(String, String)> {
    use crate::markdown::{parse, Block, Inline};
    fn inl(v: &[Inline], out: &mut Vec<String>) {
        out.extend(v.iter().filter_map(|i| if let Inline::Math(t) = i { Some(t.clone()) } else { None }));
    }
    fn walk(v: &[Block], out: &mut Vec<String>) {
        for b in v {
            match b {
                Block::Para(i) | Block::Heading(_, i) => inl(i, out),
                Block::Math { tex, .. } => out.push(tex.clone()),
                Block::Quote(v) | Block::Env { body: v, .. } => walk(v, out),
                Block::List(_, items) => items.iter().for_each(|v| walk(v, out)),
                Block::Table(r) => r.iter().flatten().for_each(|c| inl(c, out)),
                Block::Code(_) | Block::Rule => {}
            }
        }
    }
    let mut all = vec![];
    walk(&parse(text), &mut all);
    all.into_iter().filter_map(|t| check_tex(&t).err().map(|e| (t, e))).collect()
}

// --- Source viewer ------------------------------------------------------------------------------------

#[derive(Clone)]
struct Loaded {
    stamp: String,
    text: Res<std::sync::Arc<String>>,
}

thread_local! {
    /// Per-file choice made in a tab: true streams, false loads whole. Absent follows the project setting.
    static STREAM_CHOICE: std::cell::RefCell<BTreeMap<String, bool>> = Default::default();
}

fn file_len(cx: &Cx, rel: &str) -> Option<u64> {
    cx.s.ix.sources.get(rel).map(|s| s.len).or_else(|| fsx::resolve(&cx.s.p.root, rel).ok().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len()))
}

/// Whether `rel` is shown by streaming instead of being loaded whole.
pub fn streams(cx: &Cx, rel: &str) -> bool {
    let prefs = &cx.s.p.manifest.preferences;
    let Some(len) = file_len(cx, rel) else { return false };
    if len > fsx::MAX_TEXT_BYTES {
        return true;
    }
    STREAM_CHOICE.with(|c| c.borrow().get(rel).copied()).unwrap_or_else(|| prefs.large_files.streams(len, prefs.large_file_mb))
}

fn set_stream_choice(rel: &str, on: bool) {
    STREAM_CHOICE.with(|c| c.borrow_mut().insert(rel.into(), on));
}

/// Large files open read-only unless streaming is off, or the tab chose "Load whole".
/// Small files stay editable in every mode.
pub fn too_large_to_edit(s: &crate::session::Session, rel: &str) -> bool {
    let prefs = &s.p.manifest.preferences;
    let len = fsx::resolve(&s.p.root, rel).ok().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len());
    let chose_whole = STREAM_CHOICE.with(|c| c.borrow().get(rel) == Some(&false));
    len.is_some_and(|len| {
        len > fsx::MAX_TEXT_BYTES || (!chose_whole && prefs.large_files != big_file::StreamMode::Off && big_file::StreamMode::Auto.streams(len, prefs.large_file_mb))
    })
}

#[derive(Clone)]
struct Streamed {
    stamp: String,
    file: Res<std::sync::Arc<big_file::BigFile>>,
}

#[derive(Clone, Default)]
struct StreamFind {
    query: String,
    goto: String,
    /// Result of the search running in the background: None while it runs.
    result: Option<std::sync::Arc<std::sync::Mutex<Option<Res<Option<usize>>>>>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    message: String,
}

/// Unsaved line edits in a streamed file, kept while the app runs.
#[derive(Clone, Default)]
struct StreamEdit {
    edits: big_file::Edits,
    /// Lines being edited: first line, how many, and the text in the box.
    open: Option<(usize, usize, String)>,
    size: usize,
}

fn streamed_source(cx: &mut Cx, ui: &mut Ui, rel: &str, stamp: String) {
    let key = egui::Id::unique(("stream", rel));
    let cached: Option<Streamed> = ui.data(|d| d.get_temp(key));
    let st = cached.filter(|c| c.stamp == stamp).unwrap_or_else(|| {
        let file = fsx::resolve(&cx.s.p.root, rel).map_err(|e| e.to_string()).and_then(|p| big_file::BigFile::open(&p).map_err(|e| e.to_string()));
        let st = Streamed { stamp: stamp.clone(), file };
        ui.data_mut(|d| d.insert_temp(key, st.clone()));
        st
    });
    let f = match &st.file {
        Ok(f) => f.clone(),
        Err(e) => {
            ui.colored_label(theme::color(Tone::Red), format!("{rel}: {e}"));
            return;
        }
    };
    if let Some(e) = f.error() {
        ui.colored_label(theme::color(Tone::Red), format!("{rel}: {e}"));
        return;
    }
    let lines = f.lines();
    let mark_key = key.with("mark");
    let find_key = key.with("find");
    let mut find: StreamFind = ui.data(|d| d.get_temp(find_key)).unwrap_or_default();
    let mut mark: usize = ui.data(|d| d.get_temp(mark_key)).unwrap_or(0);
    let mut goto = cx.v.goto_line.take_if(|g| g.0 == rel).map(|g| g.1);
    let auto = STREAM_CHOICE.with(|c| !c.borrow().contains_key(rel));
    let edit_key = egui::Id::unique(("stream-edit", rel));
    let mut ed: StreamEdit = ui.data(|d| d.get_temp(edit_key)).unwrap_or_default();
    if ed.size == 0 {
        ed.size = 1;
    }
    let mut reopen = false;
    ui.horizontal_wrapped(|ui| {
        ui.monospace(rel);
        theme::badge(ui, Tone::Gray, "⇣", if auto { "streaming (auto)" } else { "streaming" }).on_hover_text("Read-only. Only the visible lines are read from disk.");
        ui.weak(format!("{:.1} MB, {} lines", f.len as f64 / 1048576.0, lines));
        if f.len <= fsx::MAX_TEXT_BYTES {
            if ui.button("Load whole").on_hover_text("Turn streaming off for this file: load it into memory, so it can be edited. Slow for very large files.").clicked() {
                set_stream_choice(rel, false);
            }
        } else {
            ui.add_enabled(false, Button::new("Load whole")).on_disabled_hover_text("Files over 32 MB are always streamed.");
        }
        if !f.done() {
            ui.add(egui::ProgressBar::new(f.progress()).desired_width(140.0).text("indexing lines"));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
    });
    ui.horizontal_wrapped(|ui| {
        let start = mark.max(1) - 1;
        if ui.add_enabled(mark > 0 && ed.open.is_none() && f.done(), Button::new("Edit lines")).on_hover_text("Edit the selected line and the ones after it. Double-click a line to start. Only these lines are loaded.").clicked() {
            open_block(&f, &mut ed, start, &mut find.message);
        }
        ui.add(egui::DragValue::new(&mut ed.size).range(1..=500).suffix(" lines"));
        if !ed.edits.is_empty() {
            ui.label(RichText::new(format!("● {} line{} changed", ed.edits.len(), if ed.edits.len() == 1 { "" } else { "s" })).color(theme::color(Tone::Yellow)));
            if ui.button("Save").on_hover_text("Writes a new copy of the file with your changes, streaming the rest.").clicked() {
                match f.save(&ed.edits) {
                    Ok(()) => {
                        cx.s.toast(format!("Saved {rel}"), false);
                        ed = StreamEdit { size: ed.size, ..Default::default() };
                        reopen = true;
                    }
                    Err(e) => cx.s.toast(format!("{rel}: {e}"), true),
                }
            }
            if ui.button("Discard").clicked() {
                ed = StreamEdit { size: ed.size, ..Default::default() };
            }
        }
    });
    if let Some((first, count, mut text)) = ed.open.take() {
        let mut keep = true;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(format!("Lines {}–{}. Add lines with Enter; delete all the text to remove them.", first + 1, first + count));
            ui.add(TextEdit::multiline(&mut text).code_editor().desired_width(f32::INFINITY).desired_rows(count.clamp(2, 16)));
            ui.horizontal(|ui| {
                if ui.button("Apply").clicked() {
                    let new: Vec<String> = if text.is_empty() { vec![] } else { text.split('\n').map(|l| l.trim_end_matches('\r').to_string()).collect() };
                    let original: Vec<String> = f.read_lines(first..first + count).map(|v| v.into_iter().map(|x| x.0).collect()).unwrap_or_default();
                    for k in first..first + count {
                        ed.edits.remove(&k);
                    }
                    if new != original {
                        ed.edits.insert(first, new);
                        for k in first + 1..first + count {
                            ed.edits.insert(k, vec![]);
                        }
                    }
                    keep = false;
                } else if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        });
        if keep {
            ed.open = Some((first, count, text));
        }
    }
    ui.horizontal_wrapped(|ui| {
        let g = ui.add(TextEdit::singleline(&mut find.goto).hint_text("line").desired_width(70.0));
        if (ui.button("Go to line").clicked() || (g.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))) && !find.goto.is_empty() {
            match find.goto.trim().parse::<usize>() {
                Ok(n) if n >= 1 && n <= lines => goto = Some(n),
                _ => find.message = format!("Enter a line between 1 and {lines}."),
            }
        }
        ui.separator();
        let find_label = ui.label("Find");
        let q = ui.add(TextEdit::singleline(&mut find.query).hint_text("text in this file").desired_width(180.0)).labelled_by(find_label.id);
        let enter = q.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let running = find.result.as_ref().is_some_and(|r| r.lock().unwrap().is_none());
        let ctx = ui.ctx().clone();
        let start = |back: bool, find: &mut StreamFind| {
            let (file, query, from) = (f.clone(), find.query.clone(), mark.saturating_sub(1));
            let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (out, flag, ctx) = (slot.clone(), stop.clone(), ctx.clone());
            std::thread::spawn(move || {
                let r = file.find(&query, from, back, &flag).map_err(|e| e.to_string());
                *out.lock().unwrap() = Some(r);
                ctx.request_repaint();
            });
            find.result = Some(slot);
            find.stop = stop;
            find.message = "Searching…".into();
        };
        if running {
            ui.spinner();
            if ui.button("Stop").clicked() {
                find.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        } else if !find.query.is_empty() {
            if ui.button("Next").clicked() || enter {
                start(false, &mut find);
            }
            if ui.button("Previous").clicked() {
                start(true, &mut find);
            }
        }
        if let Some(r) = find.result.clone() {
            if let Some(done) = r.lock().unwrap().take() {
                find.result = None;
                find.message = match done {
                    Ok(Some(l)) => {
                        goto = Some(l + 1);
                        String::new()
                    }
                    Ok(None) if find.stop.load(std::sync::atomic::Ordering::Relaxed) => "Stopped.".into(),
                    Ok(None) => "No match.".into(),
                    Err(e) => e,
                };
            }
        }
        if !find.message.is_empty() {
            ui.weak(&find.message);
        }
    });
    ui.separator();
    if let Some(g) = goto {
        mark = g;
    }
    ui.data_mut(|d| {
        d.insert_temp(mark_key, mark);
        d.insert_temp(find_key, find.clone());
    });
    let lang = if rel.ends_with(".lean") { Lang::Lean } else { Lang::Other };
    if let (Some(g), Lang::Lean) = (goto, lang) {
        cx.acts.push(Act::InspectLeanLine(rel.into(), g));
    }
    let h = 17.0;
    let mut sa = ScrollArea::both().auto_shrink(false);
    if let Some(g) = goto {
        sa = sa.vertical_scroll_offset((g.saturating_sub(8)) as f32 * h);
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let gutter = (lines.max(1).ilog10() as f32 + 1.0) * 7.5 + 14.0;
    sa.show_rows(ui, h, lines, |ui, r| {
        let first = r.start;
        let rows = match f.read_lines(r) {
            Ok(rows) => rows,
            Err(e) => {
                ui.colored_label(theme::color(Tone::Red), e.to_string());
                return;
            }
        };
        for (k, (text, cut)) in rows.iter().enumerate() {
            let i = first + k;
            let size = vec2(ui.available_width().max(text.chars().count().min(4000) as f32 * 8.5 + gutter + 120.0), h);
            let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i + 1 == mark, format!("Line {}", i + 1)));
            if response.clicked() {
                ui.data_mut(|d| d.insert_temp(mark_key, i + 1));
                if matches!(lang, Lang::Lean) {
                    cx.acts.push(Act::InspectLeanLine(rel.into(), i + 1));
                }
            }
            if response.double_clicked() && ed.open.is_none() && f.done() {
                open_block(&f, &mut ed, i, &mut find.message);
            }
            if i + 1 == mark {
                ui.painter().rect_filled(rect, 0.0, Color32::from_rgb(0x2c, 0x3a, 0x4f));
            }
            let changed = ed.edits.get(&i);
            let number_color = if changed.is_some() { theme::color(Tone::Yellow) } else { theme::DIM };
            ui.painter().text(rect.left_top() + vec2(gutter - 12.0, 0.0), egui::Align2::RIGHT_TOP, format!("{}", i + 1), FontId::monospace(12.0), number_color);
            let shown: String = match changed {
                Some(v) if v.is_empty() => "(deleted)".into(),
                Some(v) if v.len() > 1 => format!("{}   (+{} lines)", v[0], v.len() - 1),
                Some(v) => v[0].clone(),
                None => text.clone(),
            };
            let text = &shown;
            let g = ui.fonts_mut(|fo| fo.layout_job(highlight(text, lang, 13.0)));
            let end = g.rect.width();
            ui.painter().galley(rect.left_top() + vec2(gutter, 0.0), g, theme::TEXT);
            if *cut {
                ui.painter().text(rect.left_top() + vec2(gutter + end + 8.0, 0.0), egui::Align2::LEFT_TOP, "… line cut", FontId::proportional(12.0), theme::DIM);
            }
        }
    });
    ui.data_mut(|d| {
        d.insert_temp(edit_key, ed);
        d.insert_temp(find_key, find);
        if reopen {
            d.remove::<Streamed>(key);
        }
    });
}

/// Load lines `start..start+size` (or what remains) into the edit box, with earlier edits applied.
fn open_block(f: &big_file::BigFile, ed: &mut StreamEdit, start: usize, message: &mut String) {
    let count = ed.size.min(f.lines().saturating_sub(start)).max(1);
    match f.read_lines(start..start + count) {
        Ok(rows) if rows.iter().any(|r| r.1) => *message = format!("A line here is longer than {} KB, which is too long to edit in the app.", big_file::MAX_LINE_BYTES / 1024),
        Ok(rows) => {
            let lines: Vec<String> = rows.into_iter().enumerate().flat_map(|(k, (t, _))| ed.edits.get(&(start + k)).cloned().unwrap_or_else(|| vec![t])).collect();
            ed.open = Some((start, count, lines.join("\n")));
        }
        Err(e) => *message = e.to_string(),
    }
}

pub fn source(cx: &mut Cx, ui: &mut Ui, rel: &str) {
    let key = egui::Id::unique(("src", rel));
    let stamp = cx.s.ix.sources.get(rel).map(|s| format!("{}{}", s.modified, s.len)).unwrap_or_default();
    if mathres_core::documents::is_image(rel) {
        crate::docs_view::image_tab(cx, ui, rel);
        return;
    }
    if streams(cx, rel) {
        streamed_source(cx, ui, rel, stamp);
        return;
    }
    let cached: Option<Loaded> = ui.data(|d| d.get_temp(key));
    let l = cached.filter(|c| c.stamp == stamp).unwrap_or_else(|| {
        let l = Loaded { stamp, text: cx.s.read(rel).map(std::sync::Arc::new) };
        ui.data_mut(|d| d.insert_temp(key, l.clone()));
        l
    });
    let text = match &l.text {
        Ok(t) => t.clone(),
        Err(e) => {
            ui.colored_label(theme::color(Tone::Red), format!("{rel}: {e}"));
            return;
        }
    };
    ui.horizontal_wrapped(|ui| {
        ui.monospace(rel);
        if ui.button("Edit").on_hover_text("Open in the text editor").clicked() {
            cx.acts.push(Act::Open(Tab::Doc(rel.into())));
        }
        if ui.button("Stream").on_hover_text("Turn streaming on for this file: read only the visible lines, read-only.").clicked() {
            set_stream_choice(rel, true);
        }
        if let Some(sy) = cx.s.ix.sources.get(rel).and_then(|s| s.symbols.clone()).filter(|s| !s.is_empty()) {
            ComboBox::from_id_salt("decl").selected_text(format!("{} declarations", sy.len())).width(260.0).show_ui(ui, |ui| {
                for s in sy {
                    let st = cx.s.ix.decl_status(&s.name).status;
                    if ui.selectable_label(false, format!("{} {} {}", theme::formal_icon(st), s.kind, s.name)).clicked() {
                        cx.v.goto_line = Some((rel.into(), s.line));
                    }
                }
            });
        }
    });
    ui.separator();
    if [".md", ".txt", ".rst", ".tex"].iter().any(|ext| rel.ends_with(ext)) {
        crate::reading::show(cx, ui, rel, l.stamp.clone(), &text);
        return;
    }
    let lang = if rel.ends_with(".lean") { Lang::Lean } else { Lang::Other };
    let starts_key = key.with(("starts", l.stamp.as_str()));
    let starts: std::sync::Arc<Vec<usize>> = ui.data(|d| d.get_temp(starts_key)).unwrap_or_else(|| {
        let mut v = vec![0];
        v.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        if v.last() == Some(&text.len()) && v.len() > 1 {
            v.pop();
        }
        let v = std::sync::Arc::new(v);
        ui.data_mut(|d| d.insert_temp(starts_key, v.clone()));
        v
    });
    let line = |i: usize| -> &str {
        let a = starts[i];
        let b = starts.get(i + 1).copied().unwrap_or(text.len());
        text[a..b].trim_end_matches(['\n', '\r'])
    };
    let count = if text.is_empty() { 0 } else { starts.len() };
    let h = 17.0;
    let goto = cx.v.goto_line.take_if(|g| g.0 == rel).map(|g| g.1);
    let mark_key = key.with("mark");
    if let Some(g) = goto {
        ui.data_mut(|d| d.insert_temp(mark_key, g));
        if matches!(lang, Lang::Lean) {
            cx.acts.push(Act::InspectLeanLine(rel.into(), g));
        }
    }
    let mark: usize = ui.data(|d| d.get_temp(mark_key)).unwrap_or(0);
    let mut sa = ScrollArea::both().auto_shrink(false);
    if let Some(g) = goto {
        sa = sa.vertical_scroll_offset((g.saturating_sub(8)) as f32 * h);
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    sa.show_rows(ui, h, count, |ui, r| {
        for i in r {
            let size = vec2(ui.available_width().max(line(i).chars().count() as f32 * 8.5 + 60.0), h);
            let lean = matches!(lang, Lang::Lean);
            let (rect, response) = ui.allocate_exact_size(size, if lean { egui::Sense::click() } else { egui::Sense::hover() });
            if lean {
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i + 1 == mark, format!("Line {}", i + 1)));
                if response.clicked() {
                    ui.data_mut(|d| d.insert_temp(mark_key, i + 1));
                    cx.acts.push(Act::InspectLeanLine(rel.into(), i + 1));
                }
            }
            if i + 1 == mark {
                ui.painter().rect_filled(rect, 0.0, Color32::from_rgb(0x2c, 0x3a, 0x4f));
            }
            ui.painter().text(rect.left_top() + vec2(38.0, 0.0), egui::Align2::RIGHT_TOP, format!("{}", i + 1), FontId::monospace(12.0), theme::DIM);
            let g = ui.fonts_mut(|f| f.layout_job(highlight(line(i), lang, 13.0)));
            ui.painter().galley(rect.left_top() + vec2(50.0, 0.0), g, theme::TEXT);
        }
    });
}

// --- Inspector ------------------------------------------------------------------------------------------

fn links_theorem(node: &Node, declaration: &str, file: &str) -> bool {
    node.lean.iter().any(|link| link.decl() == declaration && link.file().is_none_or(|f| f == file))
}

fn lean_line_inspector(cx: &mut Cx, ui: &mut Ui, file: &str, line: usize) {
    ui.heading("Lean declaration");
    ui.monospace(format!("{file}:{line}"));
    if ui.small_button("Back to record").clicked() {
        cx.v.lean_line = None;
    }
    let ix = cx.s.ix.clone();
    let symbol = ix.sources.get(file).and_then(|s| s.symbols.as_ref()).and_then(|symbols| symbols.iter().rev().find(|s| s.line <= line));
    let Some(symbol) = symbol else {
        ui.weak("Select a line within a Lean declaration to inspect it.");
        return;
    };
    ui.monospace(format!("{} {}", symbol.kind, symbol.name));
    let formal = ix.decl_status(&symbol.name);
    theme::badge(ui, formal.status.tone(), theme::formal_icon(formal.status), formal.status.label());
    ui.label(&formal.why);

    for node in ix.nodes().filter(|n| links_theorem(n, &symbol.name, file)) {
        if ui.link(&node.title).clicked() {
            cx.acts.push(Act::Select(node.id.clone()));
        }
    }
    if let Some((result, _)) = ix.evidence(&symbol.name).into_iter().find(|(result, signed)| *signed && result.source_file == file) {
        ui.separator();
        evidence(cx, ui, result);
    }
}

pub fn evidence(cx: &mut Cx, ui: &mut Ui, e: &Evidence) {
    let ok = cx.s.ix.entry(&e.id).is_some_and(|x| x.attested);
    let tone = match e.outcome {
        Outcome::Verified => Tone::Green,
        Outcome::VerifiedWithAssumptions => Tone::Yellow,
        Outcome::Failed => Tone::Red,
    };
    ui.horizontal_wrapped(|ui| {
        theme::badge(ui, tone, "Lean", e.outcome.label());
        if !ok {
            theme::badge(ui, Tone::Gray, "?", "not produced on this machine").on_hover_text("This record is missing a valid local signature, so it does not count. Run verification to confirm it here.");
        }
        let stale = cx.s.ix.stale_files(e);
        if !stale.is_empty() {
            theme::badge(ui, Tone::Gray, "⟳", "stale").on_hover_text(format!("Changed since: {}", stale.join(", ")));
        }
    });
    ui.label(&e.detail);
    egui::Grid::new(("ev", &e.id)).num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
        let axioms = if e.axioms.is_empty() { "none".into() } else { e.axioms.join(", ") };
        for (k, v) in [
            ("Declaration", e.declaration.as_str()),
            ("Formal statement", &e.formal_statement),
            ("Axioms", &axioms),
            ("Non-standard axioms", &e.custom_axioms.join(", ")),
            ("Toolchain", &e.toolchain),
            ("Lean", &e.lean_version),
            ("Checked", &e.finished),
            ("Commands", &e.commands.join("\n")),
        ] {
            if !v.is_empty() {
                ui.weak(k);
                ui.add(egui::Label::new(RichText::new(v).monospace().size(12.0)).wrap());
                ui.end_row();
            }
        }
    });
    ui.push_id(&e.id, |ui| {
        let mut records: BTreeMap<_, _> = cx.s.ix.nodes()
            .filter(|node| links_theorem(node, &e.declaration, &e.source_file))
            .map(|node| (node.id.as_str(), (node.title.clone(), false)))
            .collect();
        for id in &e.records {
            if let Some(record) = cx.s.ix.get(id) {
                records.entry(id.as_str()).or_insert((record.title(), true));
            }
        }
        let mut records: Vec<_> = records.into_iter().collect();
        records.sort_by(|(_, (a, _)), (_, (b, _))| a.cmp(b));
        egui::CollapsingHeader::new(format!("Records using this theorem ({})", records.len()))
            .id_salt("theorem_records")
            .default_open(true)
            .show(ui, |ui| {
                if records.is_empty() {
                    ui.weak("No record links to this theorem.");
                }
                for (id, (title, historical)) in records {
                    let label = if historical { format!("{title} (linked when checked)") } else { title };
                    if ui.link(label).on_hover_text(id).clicked() {
                        cx.acts.push(Act::Open(Tab::Record(id.to_owned())));
                    }
                }
            });
        egui::CollapsingHeader::new(format!("Fingerprint ({} files)", e.fingerprint.len())).show(ui, |ui| {
            for (f, h) in &e.fingerprint {
                ui.monospace(if h.is_empty() { format!("(absent)  {f}") } else { format!("{}  {f}", &h[..h.len().min(12)]) });
            }
        });
        egui::CollapsingHeader::new("Compiler output").show(ui, |ui| ui.add(egui::Label::new(RichText::new(&e.output).monospace().size(11.5)).wrap()));
    });
}

pub fn inspector(cx: &mut Cx, ui: &mut Ui) {
    if let Some((file, line)) = cx.v.lean_line.clone() {
        lean_line_inspector(cx, ui, &file, line);
        return;
    }
    let Some(id) = cx.s.focus.clone() else {
        ui.weak("Select a record to see its statement, proof, dependencies and evidence.");
        return;
    };
    let ix = cx.s.ix.clone();
    let d = cx.s.d.clone();
    let Some(entry) = ix.entry(&id) else {
        ui.weak(format!("{id} no longer exists."));
        return;
    };
    if let Some(e) = &entry.error {
        ui.colored_label(theme::color(Tone::Red), format!("⚠ {} is invalid on disk: {e}. Showing the last valid version.", entry.rel));
    }
    let Some(rec) = entry.record.clone() else { return };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(rec.title()).strong().size(15.0).color(Color32::WHITE));
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(&id).monospace().size(12.0).color(theme::DIM));
        if ui.small_button("Edit").clicked() {
            cx.acts.push(Act::Open(Tab::Record(id.clone())));
        }
        if ui.small_button("Copy id").clicked() {
            ui.ctx().copy_text(id.clone());
        }
        if let Some((run, event)) = run_promotion::origin(&rec) {
            if ui.small_button("Open source update").clicked() {
                cx.v.runs.open_event(run.into(), event.into());
                cx.acts.push(Act::Open(Tab::Runs));
            }
        }
        if rec.as_node().is_some() {
            if ui.small_button("Counterexample").on_hover_text("Start a counterexample candidate for this claim").clicked() {
                cx.acts.push(Act::NewCounterexample(id.clone()));
            }
            if ui.small_button("Graph").clicked() {
                cx.acts.push(Act::ShowInGraph(id.clone()));
            }
            if ui.small_button("Frontier").on_hover_text("Open prerequisites of this result").clicked() {
                cx.acts.push(Act::Frontier(id.clone()));
            }
            if ui.small_button("Unlocks").on_hover_text("Show related downstream routes").clicked() {
                cx.acts.push(Act::Unlocks(id.clone()));
            }
            if ui.small_button("Handoff").clicked() {
                cx.acts.push(Act::Handoff(vec![id.clone()]));
            }
        }
    });
    ui.add_space(4.0);
    if let Record::Node(n) = &*rec {
        let candidate = counterexample::get(n);
        if candidate != counterexample::Candidate::default() {
            theme::section(ui, "Counterexample candidate");
            cx.links(ui, &candidate.targets);
            for (label, text) in [("Candidate", &candidate.specimen), ("Why hypotheses hold", &candidate.hypotheses_satisfied),
                                  ("Why the conclusion fails", &candidate.calculation)] {
                if !text.trim().is_empty() {
                    ui.strong(label);
                    cx.math(ui, text, 14.0);
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            let (t, i, l) = theme::node_label(n, d.an.unconditional(&id));
            theme::badge(ui, t, i, &l).on_hover_text(theme::node_status_help(n, d.an.unconditional(&id)));
            let f = ix.formal(n);
            theme::badge(ui, f.status.tone(), theme::formal_icon(f.status), &format!("Formal: {}", f.status.label())).on_hover_text(f.why);
            theme::badge(ui, n.review_status.tone(), "◉", &format!("Review: {}", n.review_status.label()));
            if n.workflow_status != WorkflowStatus::Active {
                theme::badge(ui, Tone::Gray, "⚑", n.workflow_status.label());
            }
            if let Some(r) = n.rigor {
                theme::badge(ui, Tone::Purple, "∿", r.label()).on_hover_text(theme::rigor_help(r));
            }
            if d.an.idx(&id).is_some_and(|i| !d.an.prereqs[i].is_empty()) {
                support_badge(ui, d.an.support_of(&id));
            }
        });
        ui.add_space(4.0);
        node_view(cx, ui, n, 15.0);
        if let Some(f) = &n.failure {
            theme::section(ui, f.kind.label());
            if !f.target.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.weak("Target:");
                    cx.link(ui, &f.target);
                    ui.weak("(its status is not affected)");
                });
            }
            for (k, v) in [("Fails at", &f.point_of_failure), ("Invalid inference", &f.invalid_inference), ("Might work if", &f.might_work_if)] {
                if !v.is_empty() {
                    cx.math(ui, &format!("**{k}.** {v}"), 14.0);
                }
            }
            if !f.counterexample.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.weak("Counterexample:");
                    cx.link(ui, &f.counterexample);
                });
            }
        }
        if let Some(i) = d.an.idx(&id) {
            let inf = &d.an.info[i];
            let names = |v: &[graph::Req]| -> Vec<String> {
                v.iter().map(|r| match r { graph::Req::Node(j) => d.an.id(*j).to_string(), graph::Req::Missing(m) => m.clone(), _ => String::new() }).collect()
            };
            if !inf.mandatory.is_empty() {
                theme::section(ui, "Depends on");
                for x in names(&inf.mandatory) {
                    dep_row(cx, ui, &ix, &d.an, &x);
                }
            }
            if !inf.alternatives.is_empty() {
                theme::section(ui, "Proof routes (one complete route is enough)");
                for a in &inf.alternatives {
                    ui.label(if a.live { a.label.clone() } else { format!("{} (failed or abandoned)", a.label) });
                    ui.indent(&a.label, |ui| req_tree(cx, ui, &ix, &d.an, &a.req));
                }
            }
            if !d.an.dependents[i].is_empty() {
                theme::section(ui, &format!("Needed by {} ({} in total downstream)", d.an.dependents[i].len(), d.an.downstream[i]));
                for &x in d.an.dependents[i].iter().take(40) {
                    dep_row(cx, ui, &ix, &d.an, d.an.id(x));
                }
            }
        }
        if !n.lean.is_empty() {
            theme::section(ui, "Lean");
            for l in &n.lean {
                ui.horizontal_wrapped(|ui| {
                    let f = ix.decl_status(l.decl());
                    theme::badge(ui, f.status.tone(), theme::formal_icon(f.status), f.status.label()).on_hover_text(&f.why);
                    let loc = l.file().map(|f| (f.to_string(), ix.locate(l.decl()).map_or(1, |x| x.1))).or_else(|| ix.locate(l.decl()));
                    let name = RichText::new(l.decl()).monospace();
                    match loc {
                        Some((f, line)) => {
                            if ui.link(name).on_hover_text(format!("{f}:{line}")).clicked() {
                                cx.acts.push(Act::Source(f, Some(line)));
                            }
                        }
                        None => {
                            ui.label(name);
                        }
                    }
                });
                let declaration = l.to_full();
                if let Some(review) = lean_review::get(n, &declaration) {
                    let current = lean_review::current_evidence(&ix, &declaration);
                    let state = if review.matches(n, current) { review.decision.label() } else { "Review needs rechecking" };
                    ui.weak(format!("Statement correspondence · {state}"));
                } else if l.correspondence() != Correspondence::Unreviewed {
                    ui.weak(format!("Earlier correspondence review has no version information · {}", l.correspondence().label()));
                } else {
                    ui.weak("Statement correspondence · Unreviewed");
                }
                if let Some((e, _)) = ix.evidence(l.decl()).first() {
                    egui::CollapsingHeader::new(format!("Latest evidence, {}", e.finished)).id_salt(l.decl()).show(ui, |ui| evidence(cx, ui, e));
                }
            }
            if ui.button("Verify…").clicked() {
                cx.acts.push(Act::Verify(vec![id.clone()]));
            }
        }
        if ix.proof_path(n).is_some() || !n.proof.trim().is_empty() {
            // Read only while open, and at most once per change of the project.
            egui::CollapsingHeader::new(RichText::new("Proof").strong()).default_open(false).show(ui, |ui| {
                if let Some(p) = ix.proof_path(n) {
                    if ui.link(&p).clicked() {
                        cx.acts.push(Act::Source(p.clone(), None));
                    }
                }
                match proof_cached(cx, ui, n) {
                    Some(t) => cx.math(ui, &t, 14.0),
                    None => {
                        ui.weak("The proof file is missing or too large to load here. Open it to read it.");
                    }
                }
            });
        }
        if !n.sources.is_empty() {
            theme::section(ui, "Sources");
            for s in &n.sources {
                if ui.link(s).clicked() {
                    let (f, l) = split_source(s);
                    cx.acts.push(Act::Source(f, l));
                }
            }
        }
        if !n.references.is_empty() {
            theme::section(ui, "References");
            cx.links(ui, &n.references);
        }
        let meta: Vec<String> = [("area", &n.area), ("author", &n.author), ("provenance", &n.provenance), ("confidence", &n.confidence), ("created", &n.created)]
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k}: {v}"))
            .chain((!n.tags.is_empty()).then(|| format!("tags: {}", n.tags.join(", "))))
            .chain([format!("modified: {}", entry.modified_at())])
            .collect();
        theme::section(ui, "Details");
        meta.iter().for_each(|m| {
            ui.weak(m);
        });
        if !n.review_notes.is_empty() {
            cx.math(ui, &format!("*Review notes.* {}", n.review_notes), 14.0);
        }
    } else {
        preview(cx, ui, &rec);
    }
    let back: Vec<(String, String)> = ix
        .backlinks(&id)
        .filter(|(s, r)| !(r.len() == 1 && r.contains(&RefRole::Dependency)) || ix.node(s).is_none())
        .map(|(s, r)| (s.clone(), r.iter().map(|x| x.label()).collect::<Vec<_>>().join(", ")))
        .collect();
    if !back.is_empty() {
        theme::section(ui, &format!("Referenced by ({})", back.len()));
        for (s, why) in back.iter().take(60) {
            ui.horizontal_wrapped(|ui| {
                match ix.get(s).map(|r| &**r) {
                    Some(Record::Edge(e)) => {
                        let (other, verb) = if e.from == id { (&e.to, format!("{} →", e.kind.label())) } else { (&e.from, format!("← {}", e.kind.label())) };
                        ui.weak(verb);
                        cx.link(ui, other);
                    }
                    Some(_) => {
                        cx.link(ui, s);
                        ui.weak(why);
                    }
                    None => {
                        if ui.link(s).clicked() {
                            cx.acts.push(Act::Open(Tab::Doc(s.clone())));
                        }
                        ui.weak("mentions this");
                    }
                }
            });
        }
    }
}

fn dep_row(cx: &mut Cx, ui: &mut Ui, ix: &Index, an: &Analysis, id: &str) {
    ui.horizontal(|ui| {
        match ix.node(id) {
            Some(n) => {
                let (t, i, _) = theme::node_label(n, an.unconditional(id));
                ui.label(RichText::new(i).color(theme::color(t))).on_hover_text(theme::node_status_help(n, an.unconditional(id)));
            }
            None => {
                ui.label(RichText::new("✖").color(theme::color(Tone::Red))).on_hover_text("missing record");
            }
        }
        cx.link(ui, id);
        if let Some(n) = ix.node(id) {
            ui.add(egui::Label::new(RichText::new(&n.title).color(theme::DIM).size(12.5)).truncate());
        }
    });
}
fn req_tree(cx: &mut Cx, ui: &mut Ui, ix: &Index, an: &Analysis, r: &graph::Req) {
    match r {
        graph::Req::Node(i) => dep_row(cx, ui, ix, an, an.id(*i)),
        graph::Req::Missing(m) => dep_row(cx, ui, ix, an, m),
        graph::Req::All(v) => v.iter().for_each(|r| req_tree(cx, ui, ix, an, r)),
        graph::Req::Any(v) => {
            ui.weak("any one of:");
            ui.indent("any", |ui| v.iter().for_each(|r| req_tree(cx, ui, ix, an, r)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn highlighting_preserves_text() {
        let t = "# T\n$x$ and [[a]] [b\n$$\ny\n$$\n```\nz $\n```\n\\begin{proof}\n";
        for l in [Lang::Markdown, Lang::Lean, Lang::Other] {
            assert_eq!(highlight(t, l, 12.0).text, t);
        }
        let l = "theorem a : \"s -- \" = x := by -- c\n/- b\n-/\ndef é := 1";
        assert_eq!(highlight(l, Lang::Lean, 12.0).text, l);
    }
    #[test]
    fn broken_formulas_are_found() {
        let b = broken_formulas("ok $x$\n\n- bad $\\nosuch{1}$\n\n$$\\alpha$$");
        assert_eq!(b.len(), 1, "{b:?}");
    }
}
