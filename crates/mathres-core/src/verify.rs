//! From records to verification plans, and from finished checks to stored evidence.

use crate::fsx::{Expect, Result};
use crate::index::Index;
use crate::lean::{self, Plan};
use crate::model::*;
use crate::project::Project;
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

/// Every declaration linked by a record, with the linking record ids.
pub fn linked(ix: &Index) -> BTreeMap<String, Vec<String>> {
    let mut m: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for n in ix.nodes() {
        for l in &n.lean {
            m.entry(l.decl().to_string()).or_default().push(n.id.clone());
        }
    }
    m
}

/// Group declarations by source file. `wanted` holds record ids or declaration names; empty means
/// every linked declaration. The second value explains what could not be planned.
pub fn plans(p: &Project, ix: &Index, wanted: &[String]) -> (Vec<Plan>, Vec<String>) {
    let links = linked(ix);
    let mut problems = vec![];
    let mut decls: Vec<String> = vec![];
    if wanted.is_empty() {
        decls.extend(links.keys().cloned());
    }
    for w in wanted {
        match ix.node(w) {
            Some(n) if n.lean.is_empty() => problems.push(format!("`{w}` has no linked Lean declaration")),
            Some(n) => decls.extend(n.lean.iter().map(|l| l.decl().to_string())),
            None if links.contains_key(w) || ix.locate(w).is_some() => decls.push(w.clone()),
            None => problems.push(format!("`{w}` is neither a record nor a known Lean declaration")),
        }
    }
    decls.sort();
    decls.dedup();
    let mut files: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for d in decls {
        let explicit = ix.nodes().flat_map(|n| &n.lean).find(|l| l.decl() == d && l.file().is_some());
        let file = explicit.and_then(|l| l.file()).map(|f| f.replace('\\', "/")).or_else(|| ix.locate(&d).map(|l| l.0));
        match file {
            Some(f) => files.entry(f).or_default().push(d),
            None => problems.push(format!("source file of `{d}` not found; set `file` in the record's `lean` entry")),
        }
    }
    let mut out = vec![];
    for (f, ds) in files {
        let recs = ds.iter().filter_map(|d| Some((d.clone(), links.get(d)?.clone()))).collect();
        match lean::plan(p, &f, &ds, recs) {
            Ok(x) => out.push(x),
            Err(e) => problems.push(format!("{f}: {e}")),
        }
    }
    (out, problems)
}

/// Run an approved plan and store one attested evidence file per declaration.
pub fn execute(p: &Project, plan: &Plan, cancel: &AtomicBool, log: &mut dyn FnMut(&str)) -> Result<Vec<Evidence>> {
    let mut all = lean::run(p, plan, cancel, log)?;
    let key = lean::machine_key();
    for e in &mut all {
        lean::attest(e, &key);
        p.save_record(&Record::Evidence(e.clone()), None, &Expect::New)?;
    }
    Ok(all)
}
