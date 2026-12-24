//! Project-wide diagnostics. Pure function of the index and analysis.

use crate::graph::{standing, Analysis, Standing, Support};
use crate::index::Index;
use crate::model::*;
use crate::project::Project;
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Diagnostic {
    pub severity: Severity,
    /// Stable machine-readable code.
    pub code: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub record: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file: String,
    pub message: String,
}

const FORMAL_CLAIMS: &[&str] = &["formal_status", "verification_status", "formal_verification_status", "verified", "lean_verified"];

pub fn validate(p: &Project, ix: &Index, an: &Analysis) -> Vec<Diagnostic> {
    use Severity::*;
    let mut out = vec![];
    let mut add = |severity, code, record: &str, message: String| {
        let file = ix.entry(record).map(|e| e.rel.clone()).unwrap_or_default();
        out.push(Diagnostic { severity, code, record: record.into(), file, message });
    };

    if ix.sources.len() > crate::index::MANY_SOURCES {
        add(Info, "many_sources", "", format!("{} source files are watched, which slows opening; list only the relevant folders in `source_dirs` (Project settings)", ix.sources.len()));
    }
    for d in &p.manifest.documents {
        let found = crate::fsx::resolve(&p.root, &d.path).is_ok_and(|f| f.is_file());
        if !found {
            add(Warning, "missing_document", "", format!("`{}` is marked as a {} in {} but does not exist", d.path, if d.kind.is_document() { "document" } else { "diagram" }, p.manifest_file));
        }
    }
    for (id, files) in ix.duplicates() {
        let v: Vec<_> = files.iter().map(String::as_str).collect();
        add(Error, "duplicate_id", id, format!("id `{id}` is used by {} files: {}; only the first is active", v.len(), v.join(", ")));
    }
    for (i, c) in an.cycles.iter().map(|c| (true, c)).chain(an.soft_cycles.iter().map(|c| (false, c))) {
        let names: Vec<_> = c.iter().take(12).map(|&i| an.id(i)).collect();
        let more = if c.len() > 12 { format!(" and {} more", c.len() - 12) } else { String::new() };
        let list = format!("{}{more}", names.join(" → "));
        if i {
            add(Error, "logical_cycle", names[0], format!("circular proof dependency between {list}"));
        } else {
            add(Warning, "strategy_cycle", names[0], format!("circular dependency through alternative strategies: {list}"));
        }
    }

    for rec in ix.records() {
        let id = rec.id();
        for (k, _) in rec.extra().iter().filter(|(k, _)| !k.starts_with("x_") && *k != "$schema") {
            if rec.kind() == RecordKind::Node && FORMAL_CLAIMS.contains(&k.as_str()) {
                add(Warning, "formal_status_ignored", id, format!("`{k}` is ignored: formal status is derived from verification evidence only"));
            } else {
                add(Warning, "unknown_field", id, format!("unknown field `{k}` (preserved but ignored; prefix custom fields with `x_`)"));
            }
        }
        let mut seen = BTreeSet::new();
        for (t, role) in rec.refs() {
            if !ix.exists(&t) && seen.insert(t.clone()) {
                let logical = matches!(role, RefRole::Dependency | RefRole::StrategyRequirement)
                    || rec.as_edge().is_some_and(|e| e.kind.is_logical());
                let sev = if role == RefRole::EvidenceRecord { Info } else if logical || role == RefRole::EdgeFrom || role == RefRole::EdgeTo { Error } else { Warning };
                add(sev, "missing_reference", id, format!("refers to `{t}`, which does not exist"));
            }
        }
        match &**rec {
            Record::Node(n) => node(p, ix, an, n, &mut add),
            Record::Task(t) => {
                if t.status == TaskStatus::Completed && t.acceptance.iter().any(|c| matches!(c, Criterion::Item { done: false, .. })) {
                    add(Info, "acceptance_open", id, "task is completed but has unchecked acceptance criteria".into());
                }
            }
            Record::Evidence(e) if !ix.entry(id).is_some_and(|x| x.attested) => {
                add(Info, "unattested_evidence", id, format!("evidence for `{}` was not produced on this machine or was edited; it does not count as verified here", e.declaration));
            }
            _ => {}
        }
    }

    let mut pairs: HashMap<(&str, EdgeKind, &str), &str> = HashMap::new();
    for e in ix.edges() {
        if e.from == e.to {
            add(Error, "self_edge", &e.id, format!("edge connects `{}` to itself", e.from));
        }
        if let Some(first) = pairs.insert((&e.from, e.kind, &e.to), &e.id) {
            add(Warning, "duplicate_edge", &e.id, format!("same relation as edge `{first}`"));
        }
        for end in [&e.from, &e.to] {
            if ix.get(end).is_some_and(|r| r.kind() != RecordKind::Node) {
                add(Warning, "edge_endpoint", &e.id, format!("`{end}` is not a mathematical record"));
            }
        }
    }

    for (rel, d) in &ix.docs {
        let stem = rel.rsplit('/').next().and_then(|s| s.strip_suffix(".md")).unwrap_or("");
        for t in wiki_links(&d.text).into_iter().collect::<BTreeSet<_>>() {
            if !ix.exists(&t) {
                out.push(Diagnostic { severity: Warning, code: "missing_reference", record: String::new(), file: rel.clone(), message: format!("links to `{t}`, which does not exist") });
            }
        }
        let used = ix.node(stem).is_some() || ix.nodes().any(|n| n.proof_file == *rel);
        if !used {
            out.push(Diagnostic { severity: Info, code: "orphan_proof", record: String::new(), file: rel.clone(), message: "proof document is not attached to any record".into() });
        }
    }
    for e in ix.invalid_files() {
        let kept = if e.record.is_some() { " (showing the last valid version)" } else { "" };
        out.push(Diagnostic {
            severity: Error,
            code: "invalid_file",
            record: e.record.as_ref().map(|r| r.id().to_string()).unwrap_or_default(),
            file: e.rel.clone(),
            message: format!("{}{kept}", e.error.as_deref().unwrap_or("")),
        });
    }
    out.sort_by(|a, b| (a.severity, &a.file, a.code, &a.message).cmp(&(b.severity, &b.file, b.code, &b.message)));
    out
}

fn node(p: &Project, ix: &Index, an: &Analysis, n: &Node, add: &mut impl FnMut(Severity, &'static str, &str, String)) {
    use Severity::*;
    let id = n.id.as_str();
    if n.math_status == MathStatus::Proved {
        if n.kind == NodeType::NumericalObservation {
            add(Error, "observation_marked_proved", id, "a numerical observation cannot be proved; use a computational certificate or a theorem".into());
        }
        if n.kind == NodeType::Conjecture {
            add(Warning, "conjecture_marked_proved", id, "conjecture is marked proved; change its type once the proof is accepted".into());
        }
        if n.kind == NodeType::ComputationalCertificate && n.rigor.unwrap_or_default() == Rigor::Heuristic {
            add(Error, "heuristic_marked_proved", id, "a heuristic computation is evidence, not proof; set `rigor` if it is certified".into());
        }
        if !n.kind.foundational() && an.support_of(id) != Support::Unconditional && standing(n) == Standing::Established {
            add(Warning, "proved_with_open_dependencies", id, "marked proved, but not every recorded prerequisite is established; it is shown as conditional".into());
        }
        if n.kind.is_claim() && n.kind != NodeType::ExternalResult && n.lean.is_empty() && ix.proof_path(n).is_none() && n.proof.trim().is_empty()
            && an.idx(id).is_some_and(|i| an.info[i].alternatives.is_empty())
        {
            add(Info, "no_proof_recorded", id, "marked proved without a proof document, attached proof record or Lean declaration".into());
        }
    }
    if n.math_status == MathStatus::Conditional && n.hypotheses.is_empty() && an.idx(id).is_some_and(|i| an.prereqs[i].is_empty()) {
        add(Warning, "conditional_without_hypotheses", id, "conditional result does not say what it is conditional on".into());
    }
    if n.math_status == MathStatus::FailedApproach {
        match &n.failure {
            None => add(Warning, "failure_undocumented", id, "failed approach has no `failure` details".into()),
            Some(f) if f.target.is_empty() => add(Info, "failure_without_target", id, "`failure.target` does not say what was being attempted".into()),
            _ => {}
        }
        if n.kind != NodeType::ProofStrategy && n.kind != NodeType::Proof {
            add(Warning, "claim_marked_failed", id, "`failed_approach` describes a strategy or proof attempt; a claim is not refuted by a failed attempt".into());
        }
    }
    if n.failure.as_ref().is_some_and(|f| f.kind == FailureKind::Impossibility) && n.math_status != MathStatus::Proved && n.kind == NodeType::Obstruction {
        add(Warning, "impossibility_unproved", id, "recorded as an established impossibility, but the obstruction itself is not marked proved".into());
    }
    if !n.proof_file.is_empty() {
        let rel = n.proof_file.replace('\\', "/");
        if !ix.docs.contains_key(&rel) && !crate::fsx::resolve(&p.root, &rel).is_ok_and(|f| f.is_file()) {
            add(Error, "missing_proof_file", id, format!("proof file `{rel}` not found"));
        }
    }
    for s in &n.sources {
        let (f, _) = split_source(s);
        if !ix.sources.contains_key(&f) && !crate::fsx::resolve(&p.root, &f).is_ok_and(|f| f.exists()) {
            add(Warning, "missing_source", id, format!("source file `{f}` not found"));
        }
    }
    for l in &n.lean {
        if let Err(e) = crate::lean::check_name(l.decl()) {
            add(Error, "bad_declaration_name", id, e);
        } else if ix.locate(l.decl()).is_none() && l.file().is_none_or(|f| !ix.sources.contains_key(f)) {
            add(Warning, "declaration_not_found", id, format!("Lean declaration `{}` was not found in the project's sources", l.decl()));
        }
        if l.correspondence() == Correspondence::Disputed {
            add(Warning, "correspondence_disputed", id, format!("`{}` was reviewed as not matching the informal statement", l.decl()));
        }
    }
    if ix.formal(n).status == FormalStatus::Stale {
        add(Warning, "stale_verification", id, ix.formal(n).why);
    }
}

/// Split `path:line`.
pub fn split_source(s: &str) -> (String, Option<usize>) {
    let s = s.replace('\\', "/");
    match s.rsplit_once(':') {
        Some((a, b)) if !a.is_empty() => match b.parse() {
            Ok(l) => (a.into(), Some(l)),
            Err(_) => (s, None),
        },
        _ => (s, None),
    }
}
