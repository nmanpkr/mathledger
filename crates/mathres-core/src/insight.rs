//! Statistics, proof obligations and the obstruction map. All deterministic counts; nothing here
//! estimates how likely a statement is or how close a proof is to completion.

use crate::graph::{Analysis, Standing, Support};
use crate::index::Index;
use crate::model::*;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Serialize)]
pub struct Stats {
    pub records: usize,
    pub by_type: BTreeMap<&'static str, usize>,
    pub by_math_status: BTreeMap<&'static str, usize>,
    /// Distinct linked declarations with current, locally attested, axiom-clean evidence.
    pub formally_verified_declarations: usize,
    pub linked_declarations: usize,
    /// Marked proved by a researcher, whatever the formal status.
    pub paper_proved: usize,
    /// Of those, results whose recorded prerequisites are not all established.
    pub proved_with_open_dependencies: usize,
    pub open_conjectures: usize,
    pub conditional: usize,
    pub unresolved_dependencies: usize,
    pub failed_approaches: usize,
    pub stale: usize,
    pub edges: usize,
    pub experiments: usize,
    pub references: usize,
    pub tasks: BTreeMap<&'static str, usize>,
}

pub fn stats(ix: &Index, an: &Analysis) -> Stats {
    let mut s = Stats::default();
    let mut decls = BTreeSet::new();
    for r in ix.records() {
        match &**r {
            Record::Node(n) => {
                s.records += 1;
                *s.by_type.entry(n.kind.key()).or_default() += 1;
                *s.by_math_status.entry(n.math_status.key()).or_default() += 1;
                if n.kind.is_claim() && n.math_status == MathStatus::Proved {
                    s.paper_proved += 1;
                    s.proved_with_open_dependencies += (an.support_of(&n.id) != Support::Unconditional) as usize;
                }
                let open = !matches!(
                    n.math_status,
                    MathStatus::Proved | MathStatus::Disproved | MathStatus::Superseded | MathStatus::Withdrawn
                );
                s.open_conjectures += (n.kind == NodeType::Conjecture && open) as usize;
                s.conditional += (n.math_status == MathStatus::Conditional) as usize;
                s.failed_approaches += (n.math_status == MathStatus::FailedApproach) as usize;
                s.stale += (ix.formal(n).status == FormalStatus::Stale) as usize;
                decls.extend(n.lean.iter().map(|l| l.decl()));
            }
            Record::Task(t) => *s.tasks.entry(t.status.key()).or_default() += 1,
            Record::Edge(_) => s.edges += 1,
            Record::Experiment(_) => s.experiments += 1,
            Record::Reference(_) => s.references += 1,
            _ => {}
        }
    }
    s.linked_declarations = decls.len();
    s.formally_verified_declarations =
        decls.iter().filter(|d| ix.decl_status(d).status == FormalStatus::Verified).count();
    s.unresolved_dependencies = (0..an.ids.len())
        .filter(|&i| !an.dependents[i].is_empty() && matches!(an.standing[i], Standing::Unresolved | Standing::Invalid))
        .count()
        + an.missing.iter().map(|m| &m.1).collect::<BTreeSet<_>>().len();
    s
}

#[derive(Clone, Debug, Serialize)]
pub struct Obligation {
    pub id: String,
    pub title: String,
    pub statement: String,
    pub hypotheses: Vec<String>,
    pub math_status: MathStatus,
    /// Objective records that (transitively) depend on this one.
    pub objectives: Vec<String>,
    /// Direct dependents.
    pub needed_by: Vec<String>,
    pub downstream: u32,
    /// All of its own prerequisites are resolved.
    pub ready: bool,
    pub attempts: Vec<String>,
    pub obstructions: Vec<String>,
    pub counterexamples: Vec<String>,
    pub tasks: Vec<(String, TaskStatus)>,
}

pub type Closures = Vec<(String, BTreeMap<u32, usize>)>;

/// Everything known around one record that bears on proving it.
pub fn obligation(ix: &Index, an: &Analysis, objectives: &Closures, id: &str) -> Option<Obligation> {
    let n = ix.node(id)?;
    let i = an.idx(id)?;
    let (mut attempts, mut obstructions, mut counterexamples) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let mut tasks = BTreeMap::new();
    for (src, roles) in ix.backlinks(id) {
        match ix.get(src).map(|r| &**r) {
            Some(Record::Node(_)) if roles.contains(&RefRole::CounterexampleTarget) => {
                counterexamples.insert(src.clone());
            }
            Some(Record::Node(m)) if roles.contains(&RefRole::FailureTarget) => {
                if m.kind == NodeType::Obstruction {
                    obstructions.insert(src.clone());
                } else {
                    attempts.insert(src.clone());
                }
                if let Some(f) = m.failure.as_ref().filter(|f| !f.counterexample.is_empty()) {
                    counterexamples.insert(f.counterexample.clone());
                }
            }
            Some(Record::Edge(e)) if e.to == id => match e.kind {
                EdgeKind::Blocks | EdgeKind::Contradicts => {
                    obstructions.insert(e.from.clone());
                }
                EdgeKind::ProvidesCounterexample => {
                    counterexamples.insert(e.from.clone());
                }
                _ => {}
            },
            Some(Record::Task(t)) if roles.contains(&RefRole::TaskRecord) => {
                tasks.insert(t.id.clone(), t.status);
            }
            _ => {}
        }
    }
    for t in n.tasks.iter().filter_map(|t| ix.task(t)) {
        tasks.insert(t.id.clone(), t.status);
    }
    Some(Obligation {
        id: id.into(),
        title: n.title.clone(),
        statement: n.statement.clone(),
        hypotheses: n.hypotheses.clone(),
        math_status: n.math_status,
        objectives: objectives
            .iter()
            .filter(|(o, up)| o == id || up.contains_key(&(i as u32)))
            .map(|(o, _)| o.clone())
            .collect(),
        needed_by: an.dependents[i].iter().map(|&d| an.id(d).to_string()).collect(),
        downstream: an.downstream[i],
        ready: an.ready(i),
        attempts: attempts.into_iter().collect(),
        obstructions: obstructions.into_iter().collect(),
        counterexamples: counterexamples.into_iter().collect(),
        tasks: tasks.into_iter().collect(),
    })
}

pub fn objective_closures(m: &Manifest, an: &Analysis) -> Closures {
    m.objectives
        .iter()
        .filter(|o| an.idx(&o.record).is_some())
        .map(|o| (o.record.clone(), an.reach(&o.record, true, usize::MAX)))
        .collect()
}

/// All unresolved claims, most depended-upon first.
pub fn obligations(m: &Manifest, ix: &Index, an: &Analysis) -> Vec<Obligation> {
    let obj = objective_closures(m, an);
    let mut v: Vec<Obligation> = ix
        .nodes()
        .filter(|n| n.kind.is_claim() && n.workflow_status != WorkflowStatus::Archived)
        .filter(|n| {
            an.idx(&n.id).is_some_and(|i| matches!(an.standing[i], Standing::Unresolved | Standing::Conditional))
        })
        .filter_map(|n| obligation(ix, an, &obj, &n.id))
        .collect();
    v.sort_by(|a, b| {
        (b.downstream, !b.objectives.is_empty())
            .cmp(&(a.downstream, !a.objectives.is_empty()))
            .then_with(|| a.id.cmp(&b.id))
    });
    v
}

/// A known failure or obstruction and what it bears on.
#[derive(Clone, Debug, Serialize)]
pub struct ObstructionRow {
    pub id: String,
    pub title: String,
    /// `attempt_failed` says nothing about the truth of the target.
    pub kind: FailureKind,
    pub target: String,
    pub counterexample: String,
    /// Strategies or records it blocks or contradicts.
    pub affects: Vec<(EdgeKind, String)>,
    pub alternatives: Vec<String>,
}

pub fn obstruction_map(ix: &Index) -> Vec<ObstructionRow> {
    let relevant = |k| matches!(k, EdgeKind::Blocks | EdgeKind::Contradicts | EdgeKind::ProvidesCounterexample);
    ix.nodes()
        .filter(|n| {
            n.failure.is_some()
                || n.math_status == MathStatus::FailedApproach
                || matches!(n.kind, NodeType::Obstruction | NodeType::Counterexample)
        })
        .map(|n| {
            let f = n.failure.clone().unwrap_or_default();
            let candidate = crate::counterexample::get(n);
            let mut affects: Vec<_> = ix.edges_of(&n.id).filter(|e| e.from == n.id && relevant(e.kind))
                .map(|e| (e.kind, e.to.clone())).collect();
            for target in candidate.targets.iter().skip(1) {
                let entry = (EdgeKind::RelatedTo, target.clone());
                if !affects.contains(&entry) { affects.push(entry); }
            }
            ObstructionRow {
                id: n.id.clone(),
                title: n.title.clone(),
                kind: f.kind,
                target: candidate.targets.first().cloned().unwrap_or(f.target),
                counterexample: f.counterexample,
                affects,
                alternatives: f.alternatives,
            }
        })
        .collect()
}
