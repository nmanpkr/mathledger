//! Snapshots summarize every record so that two points in time can be compared. They drive the
//! observed-change journal and incremental handoffs.

use crate::fsx::{self, atomic_write, Expect, Result};
use crate::index::Index;
use crate::model::*;
use crate::project::{Project, META};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Summary {
    pub kind: RecordKind,
    pub hash: String,
    pub title: String,
    /// Mathematical or task status.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub formal: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub deps: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub proof_hash: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub at: String,
    pub records: BTreeMap<String, Summary>,
}

impl Snapshot {
    pub fn take(ix: &Index) -> Snapshot {
        let mut records = BTreeMap::new();
        for e in ix.entries() {
            let Some(r) = e.record.as_deref() else { continue };
            let mut s = Summary { kind: r.kind(), hash: e.hash.clone(), title: r.title(), ..Default::default() };
            match r {
                Record::Node(n) => {
                    s.status = n.math_status.key().into();
                    s.formal = ix.formal(n).status.key().into();
                    let mut d = n.depends_on.clone();
                    n.strategies.iter().flat_map(|x| &x.requires).for_each(|x| x.ids(&mut d));
                    let edges = ix.edges_of(&n.id).filter(|e| e.kind.is_logical() && e.from == n.id);
                    d.extend(edges.map(|e| e.to.clone()));
                    s.deps = d.into_iter().collect::<BTreeSet<_>>().into_iter().collect();
                    if let Some(doc) = ix.proof_path(n).and_then(|p| ix.docs.get(&p)) {
                        s.proof_hash = doc.hash.clone();
                    }
                }
                Record::Task(t) => s.status = t.status.key().into(),
                Record::Evidence(e) => s.status = e.outcome.key().into(),
                _ => {}
            }
            records.insert(r.id().to_string(), s);
        }
        Snapshot { at: fsx::now(), records }
    }
}

/// One observed difference. These state what changed in the files, never what it means.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Event {
    pub at: String,
    pub id: String,
    pub kind: String,
    /// created, removed, status, formal, dependencies, proof, edited
    pub change: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub to: String,
    pub title: String,
}

pub fn diff(old: &Snapshot, new: &Snapshot) -> Vec<Event> {
    let mut out = vec![];
    let ids: BTreeSet<&String> = old.records.keys().chain(new.records.keys()).collect();
    for id in ids {
        let mut ev = |s: &Summary, change: &str, from: &str, to: &str| {
            out.push(Event {
                at: new.at.clone(),
                id: id.clone(),
                kind: s.kind.key().into(),
                change: change.into(),
                from: from.into(),
                to: to.into(),
                title: s.title.clone(),
            })
        };
        match (old.records.get(id), new.records.get(id)) {
            (None, Some(n)) => ev(n, "created", "", &n.status),
            (Some(o), None) => ev(o, "removed", &o.status, ""),
            (Some(o), Some(n)) if o != n => {
                let mut named = false;
                if o.status != n.status {
                    ev(n, "status", &o.status, &n.status);
                    named = true;
                }
                if o.formal != n.formal {
                    ev(n, "formal", &o.formal, &n.formal);
                    named = true;
                }
                if o.deps != n.deps {
                    let minus = |a: &[String], b: &[String]| {
                        a.iter().filter(|x| !b.contains(x)).cloned().collect::<Vec<_>>().join(", ")
                    };
                    ev(n, "dependencies", &minus(&o.deps, &n.deps), &minus(&n.deps, &o.deps));
                    named = true;
                }
                if o.proof_hash != n.proof_hash {
                    ev(n, "proof", "", "");
                    named = true;
                }
                if !named && o.hash != n.hash {
                    ev(n, "edited", "", "");
                }
            }
            _ => {}
        }
    }
    out
}

/// Compare with the last state seen by any MathRES process and append the differences to
/// `journal/events/<date>.jsonl`. The first run only stores a baseline.
pub fn record_events(p: &Project, ix: &Index) -> Result<Vec<Event>> {
    if !p.manifest.preferences.record_events {
        return Ok(vec![]);
    }
    let path = p.meta().join("cache").join("last-seen.json");
    let new = Snapshot::take(ix);
    let old: Option<Snapshot> = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let events = old.as_ref().map(|o| diff(o, &new)).unwrap_or_default();
    if !events.is_empty() {
        let dir = p.meta().join("journal").join("events");
        std::fs::create_dir_all(&dir).map_err(fsx::io(&dir))?;
        let f = dir.join(format!("{}.jsonl", &new.at[..10]));
        let text: String = events.iter().map(|e| serde_json::to_string(e).unwrap_or_default() + "\n").collect();
        let mut h = std::fs::OpenOptions::new().create(true).append(true).open(&f).map_err(fsx::io(&f))?;
        h.write_all(text.as_bytes()).map_err(fsx::io(&f))?;
    }
    if old.is_none() || !events.is_empty() {
        atomic_write(&path, &serde_json::to_vec(&new).unwrap_or_default(), &Expect::Any, None)?;
    }
    Ok(events)
}

/// Observed events, newest first. Two processes may log the same change; exact repeats within a
/// few seconds are merged here rather than coordinated with locks.
pub fn read_events(p: &Project, limit: usize) -> Vec<Event> {
    let dir = p.meta().join("journal").join("events");
    let mut files: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    files.sort();
    let mut out: Vec<Event> = vec![];
    for f in files.iter().rev() {
        let Ok(t) = fsx::read_text(f, fsx::MAX_TEXT_BYTES) else { continue };
        let mut day: Vec<Event> = t.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
        day.sort_by(|a, b| b.at.cmp(&a.at));
        out.extend(day);
        if out.len() >= limit {
            break;
        }
    }
    let mut seen: BTreeMap<(String, String, String, String), i64> = BTreeMap::new();
    out.retain(|e| {
        let t = chrono::DateTime::parse_from_rfc3339(&e.at).map(|d| d.timestamp()).unwrap_or(0);
        let k = (e.id.clone(), e.change.clone(), e.from.clone(), e.to.clone());
        seen.insert(k, t).is_none_or(|p| (p - t).abs() > 5)
    });
    out.truncate(limit);
    out
}

// --- Checkpoints -------------------------------------------------------------------------------

fn checkpoint_rel(name: &str) -> Result<String> {
    crate::ids::check(name).map_err(fsx::Error::Invalid)?;
    Ok(format!("{META}/checkpoints/{name}.json"))
}
pub fn save_checkpoint(p: &Project, name: &str, ix: &Index) -> Result<()> {
    let b = serde_json::to_vec_pretty(&Snapshot::take(ix)).unwrap_or_default();
    atomic_write(&fsx::resolve(&p.root, &checkpoint_rel(name)?)?, &b, &Expect::Any, None)?;
    Ok(())
}
pub fn load_checkpoint(p: &Project, name: &str) -> Result<Snapshot> {
    let t = fsx::read_text(&fsx::resolve(&p.root, &checkpoint_rel(name)?)?, fsx::MAX_TEXT_BYTES)?;
    serde_json::from_str(&t).map_err(|e| fsx::Error::Invalid(format!("checkpoint `{name}`: {e}")))
}
pub fn checkpoints(p: &Project) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(p.meta().join("checkpoints"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".json").map(String::from))
        .filter(|n| crate::ids::check(n).is_ok())
        .collect();
    v.sort();
    v
}
