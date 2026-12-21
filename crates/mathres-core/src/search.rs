//! Local search: free-text terms plus `key:value` filters. No embeddings, no model.

use crate::graph::Analysis;
use crate::index::{Entry, Index};
use crate::model::*;
use rayon::prelude::*;
use serde::Serialize;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub terms: Vec<String>,
    /// Same key: OR. Different keys: AND.
    pub filters: Vec<(String, Vec<String>)>,
    pub unknown: Vec<String>,
}

pub const KEYS: &[(&str, &str)] = &[
    ("kind", "record kind: node, task, experiment, reference, journal, verification"),
    ("type", "mathematical type, e.g. lemma"),
    ("status", "mathematical or task status"),
    ("formal", "derived formal status, e.g. stale"),
    ("review", "review status"),
    ("area", "research area (includes sub-areas)"),
    ("tag", "tag"),
    ("file", "record, proof or linked source path"),
    ("decl", "Lean declaration name"),
    ("dep", "records that directly depend on this id"),
    ("refs", "anything referencing this id"),
    ("author", "author or assignee"),
    ("after", "modified on or after YYYY-MM-DD"),
    ("before", "modified before YYYY-MM-DD"),
];

impl Query {
    pub fn parse(s: &str) -> Query {
        let mut q = Query::default();
        for tok in tokens(s) {
            let kv = tok.split_once(':').filter(|(k, v)| !v.is_empty() && k.chars().all(|c| c.is_ascii_alphabetic()));
            match kv {
                Some((k, v)) if KEYS.iter().any(|(n, _)| *n == k.to_lowercase()) => {
                    let k = k.to_lowercase();
                    let v = v.to_lowercase();
                    match q.filters.iter_mut().find(|(n, _)| *n == k) {
                        Some((_, vs)) => vs.push(v),
                        None => q.filters.push((k, vec![v])),
                    }
                }
                _ => q.terms.push(tok.to_lowercase()),
            }
        }
        q
    }
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty() && self.filters.is_empty()
    }
}

/// Whitespace-separated, with double quotes grouping.
fn tokens(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted) = (vec![], String::new(), false);
    for c in s.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[derive(Clone, Debug, Serialize)]
pub struct Hit {
    pub id: String,
    pub kind: RecordKind,
    pub title: String,
    pub score: u32,
}

pub fn search(ix: &Index, an: &Analysis, q: &Query, limit: usize) -> Vec<Hit> {
    let entries: Vec<&Entry> = ix.entries().collect();
    let mut hits: Vec<Hit> = entries
        .par_iter()
        .filter_map(|e| {
            let r = e.record.as_deref()?;
            let wants_edges = q.filters.iter().any(|(k, v)| k == "kind" && v.iter().any(|v| v == "edge"));
            if r.kind() == RecordKind::Edge && !wants_edges {
                return None;
            }
            if !q.filters.iter().all(|(k, vs)| vs.iter().any(|v| matches(ix, an, e, r, k, v))) {
                return None;
            }
            let (id, title) = (r.id().to_lowercase(), r.title().to_lowercase());
            let proof = r.as_node().and_then(|n| ix.docs.get(&ix.proof_path(n)?)).map(|d| d.lower.as_str());
            let mut score = 0;
            for t in &q.terms {
                let t = t.as_str();
                score += if id == t {
                    100
                } else if title.starts_with(t) || id.starts_with(t) {
                    40
                } else if title.contains(t) || id.contains(t) {
                    20
                } else if e.haystack().contains(t) {
                    5
                } else if proof.is_some_and(|p| p.contains(t)) {
                    2
                } else {
                    return None;
                };
            }
            Some(Hit { id: r.id().into(), kind: r.kind(), title: r.title(), score })
        })
        .collect();
    hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
    hits.truncate(limit);
    hits
}

fn matches(ix: &Index, an: &Analysis, e: &Entry, r: &Record, key: &str, v: &str) -> bool {
    let norm = |s: &str| s.replace([' ', '-'], "_");
    let node = r.as_node();
    match key {
        "kind" => r.kind().key() == v,
        "type" => node.is_some_and(|n| n.kind.key() == norm(v)),
        "status" => match r {
            Record::Node(n) => n.math_status.key() == norm(v),
            Record::Task(t) => t.status.key() == norm(v),
            _ => false,
        },
        "formal" => node.is_some_and(|n| ix.formal(n).status.key().contains(&norm(v)) && (v != "verified" || ix.formal(n).status == FormalStatus::Verified)),
        "review" => node.is_some_and(|n| n.review_status.key() == norm(v)),
        "area" => {
            let a = r.area().to_lowercase();
            a == v || a.starts_with(&format!("{v}/"))
        }
        "tag" => r.tags().iter().any(|t| t.to_lowercase() == v),
        "file" => {
            e.rel.to_lowercase().contains(v)
                || match r {
                    Record::Node(n) => {
                        n.sources.iter().any(|s| s.to_lowercase().contains(v))
                            || n.lean.iter().any(|l| l.file().is_some_and(|f| f.to_lowercase().contains(v)) || ix.locate(l.decl()).is_some_and(|(f, _)| f.to_lowercase().contains(v)))
                            || ix.proof_path(n).is_some_and(|f| f.to_lowercase().contains(v))
                    }
                    Record::Experiment(x) => x.sources.iter().chain(&x.outputs).any(|s| s.to_lowercase().contains(v)),
                    _ => false,
                }
        }
        "decl" => match r {
            Record::Node(n) => n.lean.iter().any(|l| l.decl().to_lowercase().contains(v)),
            Record::Evidence(x) => x.declaration.to_lowercase().contains(v),
            _ => false,
        },
        "dep" => node.is_some_and(|n| an.idx(&n.id).is_some_and(|i| an.prereqs[i].iter().any(|&p| an.id(p).eq_ignore_ascii_case(v)))),
        "refs" => r.refs().iter().any(|(t, _)| t.eq_ignore_ascii_case(v)),
        "author" => r.author().to_lowercase().contains(v),
        "after" => e.modified_at() >= v,
        "before" => e.modified_at() < v,
        _ => false,
    }
}
