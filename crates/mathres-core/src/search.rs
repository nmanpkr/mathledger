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

#[derive(Clone, Debug, Serialize)]
pub struct RelatedHit {
    pub record: Option<String>,
    pub path: Option<String>,
    pub title: String,
    pub terms: Vec<String>,
    pub score: u32,
}

fn normalize(text: &str) -> String {
    let mut normalized = String::new();
    for ch in text.chars() {
        match ch {
            'α' => normalized.push_str(" alpha "),
            'β' => normalized.push_str(" beta "),
            'γ' => normalized.push_str(" gamma "),
            'δ' => normalized.push_str(" delta "),
            'ε' | 'ϵ' => normalized.push_str(" epsilon "),
            'π' => normalized.push_str(" pi "),
            '∀' => normalized.push_str(" forall "),
            '∃' => normalized.push_str(" exists "),
            '∈' => normalized.push_str(" in "),
            '≤' => normalized.push_str(" le "),
            '≥' => normalized.push_str(" ge "),
            '→' => normalized.push_str(" to "),
            '∑' => normalized.push_str(" sum "),
            '∫' => normalized.push_str(" int "),
            '∞' => normalized.push_str(" infty "),
            ch if ch.is_alphanumeric() => normalized.extend(ch.to_lowercase()),
            _ => normalized.push(' '),
        }
    }
    normalized
}

fn useful(term: &str) -> bool {
    (term.chars().count() >= 3 || ["le", "ge", "pi"].contains(&term))
        && !["the", "and", "for", "with", "from", "that", "this", "are", "was", "has", "have", "uses", "then", "than",
            "but", "which", "will", "can", "into", "its", "not", "there", "each", "such", "also", "let", "where", "when",
            "mathrm", "text", "begin", "end", "left", "right", "label", "frac", "are", "proof"].contains(&term)
        && !term.bytes().all(|c| c.is_ascii_digit())
}

/// Ranked lexical overlap for prose or formulas. Matching terms are included as evidence.
pub fn related(project: &crate::Project, ix: &Index, query: &str, limit: usize) -> Vec<RelatedHit> {
    related_with_scope(project, ix, query, limit, true)
}

pub fn related_records(project: &crate::Project, ix: &Index, query: &str, limit: usize) -> Vec<RelatedHit> {
    related_with_scope(project, ix, query, limit, false)
}

fn related_with_scope(project: &crate::Project, ix: &Index, query: &str, limit: usize, include_sources: bool) -> Vec<RelatedHit> {
    use std::collections::{BTreeSet, HashSet};
    let normalized = normalize(query);
    let mut words: BTreeSet<String> = normalized.split_whitespace().filter(|term| useful(term)).take(96).map(str::to_owned).collect();
    let phrase = format!(" {} ", normalized.split_whitespace().collect::<Vec<_>>().join(" "));
    for item in crate::notation::entries(&project.manifest) {
        let tex = normalize(&item.tex);
        let tex = tex.split_whitespace().collect::<Vec<_>>().join(" ");
        if !tex.is_empty() && phrase.contains(&format!(" {tex} ")) {
            words.extend(normalize(&item.name).split_whitespace().filter(|term| useful(term)).map(str::to_owned));
        }
    }
    if words.is_empty() {
        return vec![];
    }
    let score = |title: &str, body: &str, proof: &str| {
        let title_tokens = normalize(title);
        let body_tokens = normalize(body);
        let proof_tokens = normalize(proof);
        let title_tokens: HashSet<_> = title_tokens.split_whitespace().collect();
        let body_tokens: HashSet<_> = body_tokens.split_whitespace().collect();
        let proof_tokens: HashSet<_> = proof_tokens.split_whitespace().collect();
        let mut hits = Vec::new();
        let mut score = 0;
        for word in &words {
            let word = word.as_str();
            let weight = if title_tokens.contains(word) { 9 } else if body_tokens.contains(word) { 4 } else if proof_tokens.contains(word) { 2 } else { 0 };
            if weight != 0 {
                score += weight;
                hits.push(word.to_owned());
            }
        }
        (score, hits)
    };
    let entries: Vec<_> = ix.entries().collect();
    let mut matches: Vec<_> = entries.par_iter().filter_map(|entry| {
        let record = entry.record.as_deref()?;
        if matches!(record.kind(), RecordKind::Edge | RecordKind::Evidence) {
            return None;
        }
        let title = record.title();
        let proof = record.as_node().and_then(|node| ix.proof_path(node)).and_then(|path| ix.docs.get(&path));
        let proof = proof.map_or("", |doc| doc.text.as_ref());
        let (score, terms) = score(&format!("{} {title}", record.id()), entry.haystack(), proof);
        (score > 0).then(|| RelatedHit { record: Some(record.id().into()), path: None, title, terms, score })
    }).collect();
    // Bound file I/O per query and prefer documents, then source files. Indexed proofs are already searched above.
    let mut budget = 24 * 1024 * 1024;
    let files: Vec<_> = ix.sources.iter().filter(|(path, _)| {
        include_sources &&
        [".md", ".txt", ".tex", ".rst", ".lean", ".py", ".rs", ".cpp", ".cc", ".c", ".hpp", ".h"]
            .iter().any(|ext| path.ends_with(ext))
    }).collect();
    let mut files = files;
    files.sort_by_key(|(path, _)| (![".md", ".txt", ".rst", ".tex"].iter().any(|ext| path.ends_with(ext)), *path));
    for (path, info) in files {
        if info.len > budget || info.len > 2 * 1024 * 1024 {
            continue;
        }
        budget -= info.len;
        let Ok(file) = crate::fsx::resolve(&project.root, path) else { continue };
        let Ok(content) = crate::fsx::read_text(&file, info.len) else { continue };
        let (score, terms) = score(path, &content, "");
        if score > 0 {
            matches.push(RelatedHit { record: None, path: Some(path.clone()), title: path.clone(), terms, score });
        }
    }
    matches.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.record.is_none().cmp(&b.record.is_none())).then_with(|| a.title.cmp(&b.title)));
    matches.truncate(limit);
    matches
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
