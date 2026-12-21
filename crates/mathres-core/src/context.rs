//! Deterministic handoff documents for external agents. Output is only returned to the caller;
//! nothing is ever transmitted.

use crate::graph::{Analysis, Group, Req, Support};
use crate::index::Index;
use crate::insight;
use crate::model::*;
use crate::project::Project;
use crate::snapshot::{self, Snapshot};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Detail {
    /// Ids, types, titles, statuses and dependencies.
    Metadata,
    /// Plus statements, hypotheses and conclusions.
    Statements,
    /// Plus complete proofs.
    Proofs,
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Records the handoff is about: theorems, tasks, or any selection.
    pub focus: Vec<String>,
    pub area: String,
    /// How many dependency levels to include below the focus.
    pub depth: usize,
    pub detail: Detail,
    /// Dependencies below the focus get statements at most, unless this is set.
    pub dependency_proofs: bool,
    pub obligations: bool,
    pub failed_approaches: bool,
    pub evidence: bool,
    /// Mention proof/source files by path instead of embedding proofs.
    pub paths_only: bool,
    /// 0 = unlimited. Whole sections are dropped, never cut mid-statement.
    pub max_chars: usize,
    /// Only records that changed since this checkpoint.
    pub since: Option<String>,
}
impl Default for Options {
    fn default() -> Self {
        Options {
            focus: vec![],
            area: String::new(),
            depth: 1,
            detail: Detail::Statements,
            dependency_proofs: false,
            obligations: true,
            failed_approaches: true,
            evidence: true,
            paths_only: true,
            max_chars: 0,
            since: None,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Handoff {
    pub text: String,
    pub chars: usize,
    /// chars / 4. Approximate: no tokenizer is bundled.
    pub approx_tokens: usize,
    pub included: Vec<String>,
    /// Selected records that did not fit the size limit.
    pub omitted: Vec<String>,
}

struct Section {
    id: String,
    heading: &'static str,
    md: String,
    json: Value,
}

pub fn generate(p: &Project, ix: &Index, an: &Analysis, o: &Options, as_json: bool) -> crate::Result<Handoff> {
    let base = o.since.as_deref().map(|n| snapshot::load_checkpoint(p, n)).transpose()?;
    for f in &o.focus {
        if !ix.exists(f) {
            return Err(crate::Error::Invalid(format!("unknown record `{f}`")));
        }
    }
    let changes = base.as_ref().map(|b| snapshot::diff(b, &Snapshot::take(ix)));
    let changed: Option<BTreeSet<&str>> = changes.as_ref().map(|c| c.iter().map(|e| e.id.as_str()).collect());
    let keep = |id: &str| changed.as_ref().is_none_or(|c| c.contains(id));

    // Focus records, then tasks' own records, then dependencies by distance.
    let mut focus: Vec<String> = vec![];
    let push = |v: &mut Vec<String>, id: &str| {
        if !v.iter().any(|x| x == id) {
            v.push(id.into());
        }
    };
    let mut tasks = vec![];
    for f in &o.focus {
        match ix.get(f).map(|r| &**r) {
            Some(Record::Task(t)) => {
                push(&mut tasks, f);
                t.records.iter().for_each(|r| push(&mut focus, r));
            }
            Some(Record::Edge(e)) => {
                push(&mut focus, &e.from);
                push(&mut focus, &e.to);
            }
            _ => push(&mut focus, f),
        }
    }
    if !o.area.is_empty() {
        let prefix = format!("{}/", o.area);
        for n in ix.nodes().filter(|n| n.area == o.area || n.area.starts_with(&prefix)) {
            push(&mut focus, &n.id);
        }
    }
    if focus.is_empty() && tasks.is_empty() {
        if o.since.is_some() {
            ix.nodes().filter(|n| keep(&n.id)).for_each(|n| push(&mut focus, &n.id));
            ix.tasks().filter(|t| keep(&t.id)).for_each(|t| push(&mut tasks, &t.id));
        } else {
            p.manifest.objectives.iter().filter(|o| ix.exists(&o.record)).for_each(|o| push(&mut focus, &o.record));
            ix.tasks().filter(|t| t.status == TaskStatus::Active).for_each(|t| push(&mut tasks, &t.id));
        }
    }
    let mut dist: BTreeMap<u32, usize> = BTreeMap::new();
    for f in &focus {
        for (i, d) in an.reach(f, true, o.depth) {
            dist.entry(i).and_modify(|e| *e = d.min(*e)).or_insert(d);
        }
    }
    let mut deps: Vec<(usize, &str)> =
        dist.iter().map(|(i, d)| (*d, an.id(*i))).filter(|(_, id)| !focus.iter().any(|f| f == id)).collect();
    deps.sort();

    let mut sections: Vec<Section> = vec![];
    let mut add = |id: &str, heading, md, json| sections.push(Section { id: id.into(), heading, md, json });
    for t in tasks.iter().filter(|t| keep(t)).filter_map(|t| ix.task(t)) {
        let j = Record::Task(t.clone()).to_value();
        add(&t.id, "Tasks", task_md(t), j);
    }
    for id in focus.iter().filter(|i| keep(i)) {
        if let Some(n) = ix.node(id) {
            let (md, j) = node_section(p, ix, an, n, o, o.detail);
            add(id, "Focus", md, j);
        } else if let Some(r) = ix.get(id) {
            add(id, "Focus", format!("### {} `{id}`\n```json\n{}```\n", r.title(), r.to_json()), r.to_value());
        }
    }
    if o.obligations {
        for id in &focus {
            if let Some(f) = an.frontier(id).filter(|f| f.target_support != Support::Unconditional) {
                if !(f.mandatory.is_empty() && f.groups.is_empty()) {
                    let mut s = format!("### Open prerequisites of `{id}`\n");
                    items_md(&f.mandatory, 0, &mut s);
                    groups_md(&f.groups, 0, &mut s);
                    let _ = writeln!(s, "_{}_", f.caveat);
                    add(id, "Obligations", s, serde_json::to_value(&f).unwrap_or_default());
                }
            }
        }
    }
    if o.failed_approaches {
        let wanted: BTreeSet<&str> = focus.iter().map(String::as_str).chain(deps.iter().map(|d| d.1)).collect();
        for r in insight::obstruction_map(ix) {
            let about = wanted.contains(r.target.as_str()) || r.affects.iter().any(|(_, a)| wanted.contains(a.as_str()));
            let dup = focus.contains(&r.id);
            if let Some(n) = ix.node(&r.id).filter(|_| about && !dup && keep(&r.id)) {
                let (md, j) = node_section(p, ix, an, n, o, o.detail.min(Detail::Statements));
                add(&r.id, "Failed approaches and obstructions", md, j);
            }
        }
    }
    let dep_detail = if o.dependency_proofs { o.detail } else { o.detail.min(Detail::Statements) };
    for (_, id) in deps.iter().filter(|(_, i)| keep(i)) {
        if let Some(n) = ix.node(id) {
            let (md, j) = node_section(p, ix, an, n, o, dep_detail);
            add(id, "Dependencies", md, j);
        }
    }

    let header = json!({
        "project": p.manifest.title,
        "objectives": p.manifest.objectives,
        "since": o.since,
        "note": "Generated deterministically from project files. Statuses are as recorded; formal status is derived from local verification evidence.",
        "protocol": ".mathres/AGENT_PROTOCOL.md",
    });
    let mut head_md = format!("# Handoff: {}\n\n", p.manifest.title);
    for ob in &p.manifest.objectives {
        let link = if ob.record.is_empty() { String::new() } else { format!(" (`{}`)", ob.record) };
        let _ = writeln!(head_md, "- Objective: {}{link}", ob.title);
    }
    head_md += "\nStatuses are as recorded by researchers; formal status is derived from local evidence. Record format: `.mathres/AGENT_PROTOCOL.md`.\n";
    let events = changes.unwrap_or_default();
    if let Some(s) = &o.since {
        let _ = writeln!(head_md, "\n## Changes since `{s}`\n");
        for e in &events {
            let arrow = if e.from.is_empty() && e.to.is_empty() { String::new() } else { format!(": {} → {}", dash(&e.from), dash(&e.to)) };
            let _ = writeln!(head_md, "- `{}` {}{arrow}", e.id, e.change);
        }
        if events.is_empty() {
            head_md += "- none\n";
        }
    }

    // Keep whole sections in priority order until the limit is reached.
    let budget = if o.max_chars == 0 { usize::MAX } else { o.max_chars };
    let reserve = 200;
    let (mut used, mut kept, mut omitted) = (head_md.chars().count() + reserve, vec![], vec![]);
    for s in sections {
        let cost = if as_json { s.json.to_string().chars().count() + 1 } else { s.md.chars().count() + s.heading.len() + 8 };
        if used.saturating_add(cost) <= budget {
            used += cost;
            kept.push(s);
        } else {
            omitted.push(s.id);
        }
    }
    let mut included: Vec<String> = vec![];
    kept.iter().for_each(|s| push(&mut included, &s.id));
    omitted.retain(|i| !included.contains(i));
    omitted.dedup();

    let text = if as_json {
        let mut v = header;
        let o = v.as_object_mut().expect("object");
        o.retain(|_, v| !v.is_null());
        if !events.is_empty() {
            o.insert("changes".into(), serde_json::to_value(&events).unwrap_or_default());
        }
        for s in kept {
            let k = s.heading.to_lowercase().replace(' ', "_");
            o.entry(k).or_insert_with(|| json!([])).as_array_mut().expect("array").push(s.json);
        }
        if !omitted.is_empty() {
            o.insert("omitted_for_size".into(), json!(omitted));
        }
        v.to_string()
    } else {
        let mut heading = "";
        let mut s = head_md;
        for x in kept {
            if x.heading != heading {
                heading = x.heading;
                let _ = write!(s, "\n## {heading}\n");
            }
            let _ = write!(s, "\n{}", x.md);
        }
        if !omitted.is_empty() {
            let shown: Vec<_> = omitted.iter().take(8).map(|i| format!("`{i}`")).collect();
            let _ = write!(s, "\n_{} records omitted to fit the size limit: {}_\n", omitted.len(), shown.join(", "));
        }
        s
    };
    let chars = text.chars().count();
    Ok(Handoff { chars, approx_tokens: chars.div_ceil(4), text, included, omitted })
}

fn req_text(an: &Analysis, r: &Req) -> String {
    let join = |v: &[Req], sep: &str| v.iter().map(|r| req_text(an, r)).collect::<Vec<_>>().join(sep);
    match r {
        Req::Node(i) => an.id(*i).into(),
        Req::Missing(m) => format!("{m} (missing)"),
        Req::All(v) => join(v, " AND "),
        Req::Any(v) => format!("({})", join(v, " OR ")),
    }
}

fn dash(s: &str) -> &str {
    if s.is_empty() { "–" } else { s }
}

fn task_md(t: &Task) -> String {
    let mut s = format!("### Task `{}`: {}\n- status: {} · priority: {}\n", t.id, t.title, t.status, t.priority);
    let mut line = |k: &str, v: &str| {
        if !v.is_empty() {
            let _ = writeln!(s, "- {k}: {v}");
        }
    };
    line("objective", &t.objective);
    line("assignee", &t.assignee);
    line("records", &t.records.join(", "));
    line("depends on", &t.depends_on.join(", "));
    line("deliverables", &t.deliverables.join("; "));
    for c in &t.acceptance {
        line(if c.done() { "[x] accept" } else { "[ ] accept" }, c.text());
    }
    for p in t.progress.iter().rev().take(3).rev() {
        line("progress", p.note());
    }
    if !t.description.is_empty() {
        let _ = write!(s, "\n{}\n", t.description.trim());
    }
    s
}

fn items_md(items: &[crate::graph::Item], ind: usize, s: &mut String) {
    for i in items {
        let tag = if i.missing { "missing record" } else if i.ready { "open, own prerequisites resolved" } else { "open, blocked by others" };
        let _ = writeln!(s, "{}- `{}` ({tag})", "  ".repeat(ind), i.id);
    }
}
fn groups_md(gs: &[Group], ind: usize, s: &mut String) {
    let pad = "  ".repeat(ind);
    for g in gs {
        let _ = writeln!(s, "{pad}- `{}` needs ONE of:", g.owner);
        for r in &g.routes {
            let _ = writeln!(s, "{pad}  - {}{}", r.label, if r.live { "" } else { " (failed/abandoned)" });
            items_md(&r.items, ind + 2, s);
            groups_md(&r.nested, ind + 2, s);
        }
    }
}

/// Status line that never lets a conditional or unsupported result read as an unconditional proof.
pub fn status_phrase(ix: &Index, an: &Analysis, n: &Node) -> String {
    let mut s = n.math_status.key().to_string();
    if n.math_status == MathStatus::Proved && !n.kind.foundational() && an.support_of(&n.id) != Support::Unconditional {
        s += " (but recorded prerequisites are not all established)";
    }
    let f = ix.formal(n).status;
    if f != FormalStatus::NotAttempted {
        let _ = write!(s, " · formal: {f}");
    }
    if n.review_status != ReviewStatus::Unreviewed {
        let _ = write!(s, " · review: {}", n.review_status);
    }
    s
}

fn node_section(p: &Project, ix: &Index, an: &Analysis, n: &Node, o: &Options, detail: Detail) -> (String, Value) {
    let mut s = format!("### {} `{}`: {}\n- status: {}\n", n.kind.label(), n.id, n.title, status_phrase(ix, an, n));
    let mut j = Map::new();
    j.insert("id".into(), json!(n.id));
    j.insert("type".into(), json!(n.kind));
    j.insert("title".into(), json!(n.title));
    j.insert("status".into(), json!(status_phrase(ix, an, n)));
    let mut put = |s: &mut String, k: &str, v: Value, text: String| {
        if !text.trim().is_empty() {
            let _ = writeln!(s, "- {}: {text}", k.replace('_', " "));
            j.insert(k.into(), v);
        }
    };
    if let Some(r) = n.rigor {
        put(&mut s, "rigor", json!(r), r.label().into());
    }
    if let Some(i) = an.idx(&n.id) {
        // Alternatives are listed separately: they are not simultaneous requirements.
        let d: Vec<String> = an.info[i].mandatory.iter().map(|r| req_text(an, r)).collect();
        put(&mut s, "depends_on", json!(d), d.join(", "));
        let alts: Vec<String> = an.info[i]
            .alternatives
            .iter()
            .map(|a| format!("[{}{}] {}", a.label, if a.live { "" } else { ", failed/abandoned" }, req_text(an, &a.req)))
            .collect();
        put(&mut s, "proof_routes_any_one_suffices", json!(alts), alts.join(" OR "));
    }
    let rel: Vec<String> = ix
        .edges_of(&n.id)
        .filter(|e| !e.kind.is_logical())
        .map(|e| if e.from == n.id { format!("{} {}", e.kind, e.to) } else { format!("{} {} this", e.from, e.kind) })
        .collect();
    put(&mut s, "relations", json!(rel), rel.join("; "));
    if detail >= Detail::Statements {
        put(&mut s, "statement", json!(n.statement), n.statement.trim().into());
        put(&mut s, "hypotheses", json!(n.hypotheses), n.hypotheses.join("; "));
        put(&mut s, "conclusions", json!(n.conclusions), n.conclusions.join("; "));
    }
    if let Some(f) = &n.failure {
        put(&mut s, "failure_kind", json!(f.kind), f.kind.label().into());
        put(&mut s, "target", json!(f.target), f.target.clone());
        if detail >= Detail::Statements {
            put(&mut s, "assumptions", json!(f.assumptions), f.assumptions.join("; "));
            put(&mut s, "point_of_failure", json!(f.point_of_failure), f.point_of_failure.clone());
            put(&mut s, "invalid_inference", json!(f.invalid_inference), f.invalid_inference.clone());
            put(&mut s, "counterexample", json!(f.counterexample), f.counterexample.clone());
            put(&mut s, "might_work_if", json!(f.might_work_if), f.might_work_if.clone());
        }
    }
    if o.evidence {
        for l in &n.lean {
            let f = ix.decl_status(l.decl());
            let c = l.correspondence().label();
            let t = format!("{} [{}] {}; informal match: {c}", l.decl(), f.status, f.why);
            put(&mut s, &format!("lean_{}", l.decl()), json!({"status": f.status, "detail": f.why, "correspondence": l.correspondence()}), t);
        }
    }
    put(&mut s, "sources", json!(n.sources), n.sources.join(", "));
    let path = ix.proof_path(n);
    if let Some(f) = &path {
        put(&mut s, "proof_file", json!(f), f.clone());
    }
    // `paths_only` replaces document contents, but inline proofs have no path to point at.
    if detail == Detail::Proofs && (!o.paths_only || path.is_none()) {
        if let Some(t) = ix.proof_text(p, n) {
            let _ = write!(s, "\n{}\n", t.trim());
            j.insert("proof".into(), json!(t));
        }
    }
    (s, Value::Object(j))
}
