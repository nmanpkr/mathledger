//! In-memory index over the canonical files. Disposable: it can always be rebuilt by `scan`.
//!
//! Parsing is separated from applying so that a worker thread can read files while the owner of
//! the `Index` (the UI thread) only pays for small hash-map updates.

use crate::fsx;
use crate::lean::{self, Symbol};
use crate::model::*;
use crate::project::{Project, META};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Record(RecordKind),
    Proof,
    Manifest,
    Events,
    Layout,
    Source,
}

const SKIP_DIRS: &[&str] = &["target", "node_modules", "__pycache__", "venv", "site-packages", "lake-packages"];
/// Directories that hold generated, installed or private tool data: never project sources.
/// All hidden directories (`.git`, `.lake`, `.cache`, `.venv`, …) are skipped except our own.
pub fn skip_dir(name: &str) -> bool {
    SKIP_DIRS.contains(&name) || (name.starts_with('.') && name.len() > 1 && name != META)
}
/// Above this many source files, validation suggests narrower source directories.
pub const MANY_SOURCES: usize = 20_000;

/// Classify a project-relative path; `None` means the index does not care about it.
pub fn classify(p: &Project, rel: &str) -> Option<FileKind> {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    if fsx::is_temp(name) {
        return None;
    }
    if rel == p.manifest_file {
        return Some(FileKind::Manifest);
    }
    if let Some(r) = rel.strip_prefix(".mathres/") {
        let (dir, rest) = r.split_once('/')?;
        if rest.split('/').any(|c| c.starts_with('.')) {
            return None;
        }
        if dir == "proofs" {
            return rest.ends_with(".md").then_some(FileKind::Proof);
        }
        if dir == "journal" && rest.starts_with("events/") {
            return rest.ends_with(".jsonl").then_some(FileKind::Events);
        }
        if dir == "layouts" {
            return rest.ends_with(".json").then_some(FileKind::Layout);
        }
        return RecordKind::ALL
            .iter()
            .find(|k| k.dir() == dir && rest.ends_with(".json"))
            .map(|k| FileKind::Record(*k));
    }
    if rel.split('/').any(|c| skip_dir(c) || c == META) {
        return None;
    }
    let in_scope = source_roots(p).iter().any(|r| r.is_empty() || rel.starts_with(&format!("{r}/")));
    in_scope.then_some(FileKind::Source)
}

/// Normalized source directories ("" = project root), including the Lean workspace.
pub fn source_roots(p: &Project) -> Vec<String> {
    let norm = |s: &str| {
        let s = s.replace('\\', "/");
        let s = s.trim_matches('/').trim_start_matches("./");
        if s == "." { String::new() } else { s.to_string() }
    };
    let mut v: Vec<String> = p.manifest.source_dirs.iter().map(|s| norm(s)).collect();
    if let Some(l) = &p.manifest.lean {
        v.push(lean::workspace_rel(l));
    }
    v.sort();
    v.dedup();
    v
}

#[derive(Clone, Debug)]
pub struct Parsed {
    pub rel: String,
    pub hash: String,
    pub modified: String,
    pub len: u64,
    pub body: Body,
}
#[derive(Clone, Debug)]
pub enum Body {
    Deleted,
    Record { rec: Arc<Record>, attested: bool },
    Invalid { kind: RecordKind, error: String },
    Proof(Arc<str>),
    Source { symbols: Option<Vec<Symbol>> },
    /// Manifest, layout and event files: the owner reloads them itself.
    Other(FileKind),
}

/// Read and parse one file. A missing file yields `Deleted`.
pub fn parse_file(p: &Project, key: &[u8], rel: &str) -> Option<Parsed> {
    let kind = classify(p, rel)?;
    let gone = |rel: &str| Parsed { rel: rel.into(), hash: String::new(), modified: String::new(), len: 0, body: Body::Deleted };
    let path = match fsx::resolve(&p.root, rel) {
        Ok(x) => x,
        Err(e) => {
            return match kind {
                FileKind::Record(k) => Some(Parsed { body: Body::Invalid { kind: k, error: e.to_string() }, ..gone(rel) }),
                _ => None,
            }
        }
    };
    let Ok(meta) = std::fs::metadata(&path) else { return Some(gone(rel)) };
    if !meta.is_file() {
        return None;
    }
    let mut out = Parsed {
        rel: rel.into(),
        hash: String::new(),
        modified: meta.modified().map(fsx::fmt_time).unwrap_or_default(),
        len: meta.len(),
        body: Body::Deleted,
    };
    out.body = match kind {
        FileKind::Record(k) => match fsx::read_text(&path, fsx::MAX_RECORD_BYTES) {
            Ok(text) => {
                out.hash = fsx::hash(text.as_bytes());
                match Record::parse(k, &text) {
                    Ok(rec) => {
                        let attested = matches!(&rec, Record::Evidence(e) if lean::attested(e, key));
                        Body::Record { rec: Arc::new(rec), attested }
                    }
                    Err(error) => Body::Invalid { kind: k, error },
                }
            }
            Err(e) => Body::Invalid { kind: k, error: e.to_string() },
        },
        FileKind::Proof => {
            let text = fsx::read_text(&path, fsx::MAX_TEXT_BYTES).ok()?;
            out.hash = fsx::hash(text.as_bytes());
            Body::Proof(text.into())
        }
        FileKind::Source => {
            let name = rel.rsplit('/').next().unwrap_or(rel);
            if name.ends_with(".lean") {
                match fsx::read_text(&path, fsx::MAX_TEXT_BYTES) {
                    Ok(text) => {
                        out.hash = fsx::hash(text.as_bytes());
                        Body::Source { symbols: Some(lean::scan(&text)) }
                    }
                    // Too large or not UTF-8: still fingerprint it, without listing declarations.
                    Err(_) => {
                        out.hash = fsx::hash_file(&path).unwrap_or_default();
                        Body::Source { symbols: None }
                    }
                }
            } else {
                if matches!(name, "lean-toolchain" | "lakefile.toml" | "lake-manifest.json") {
                    out.hash = fsx::hash_file(&path).unwrap_or_default();
                }
                Body::Source { symbols: None }
            }
        }
        k => Body::Other(k),
    };
    Some(out)
}

/// List every indexable file.
pub fn list_files(p: &Project) -> Vec<String> {
    let mut out = vec![];
    let mut walk = |dir: &Path, meta: bool| {
        let it = walkdir::WalkDir::new(dir).follow_links(false).into_iter().filter_entry(|e| {
            let n = e.file_name().to_string_lossy();
            e.depth() == 0 || !e.file_type().is_dir() || (!skip_dir(&n) && (meta || n != META))
        });
        for e in it.flatten().filter(|e| !e.file_type().is_dir()) {
            if let Some(r) = fsx::rel(&p.root, e.path()) {
                if classify(p, &r).is_some() {
                    out.push(r);
                }
            }
        }
    };
    for d in crate::project::SUBDIRS {
        walk(&p.meta().join(d), true);
    }
    for r in source_roots(p) {
        if let Ok(d) = if r.is_empty() { Ok(p.root.clone()) } else { fsx::resolve(&p.root, &r) } {
            walk(&d, false);
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Parse the whole project in parallel.
pub fn scan(p: &Project, key: &[u8]) -> Vec<Parsed> {
    list_files(p).par_iter().filter_map(|r| parse_file(p, key, r)).collect()
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub rel: String,
    pub kind: RecordKind,
    /// Hash of the current on-disk content, valid or not.
    pub hash: String,
    pub modified: String,
    /// Last valid version; kept while the on-disk version is malformed.
    pub record: Option<Arc<Record>>,
    /// Why the current on-disk version is invalid.
    pub error: Option<String>,
    pub attested: bool,
    haystack: String,
}
impl Entry {
    /// Explicit timestamp if the record carries one, otherwise the file's.
    pub fn modified_at(&self) -> &str {
        match self.record.as_ref().map(|r| r.modified()) {
            Some(m) if !m.is_empty() => m,
            _ => &self.modified,
        }
    }
    pub fn haystack(&self) -> &str {
        &self.haystack
    }
}

#[derive(Clone, Debug)]
pub struct Doc {
    pub text: Arc<str>,
    pub lower: String,
    pub hash: String,
    pub modified: String,
    links: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct SourceFile {
    pub modified: String,
    pub len: u64,
    pub hash: String,
    pub symbols: Option<Vec<Symbol>>,
}

#[derive(Default, Clone)]
pub struct Index {
    files: HashMap<String, Entry>,
    /// id -> files claiming it. More than one is a duplicate; the first path wins.
    claims: BTreeMap<String, BTreeSet<String>>,
    /// target id -> referencing record id (or proof path) -> roles.
    backlinks: HashMap<String, BTreeMap<String, BTreeSet<RefRole>>>,
    evidence: HashMap<String, BTreeSet<String>>,
    symbols: HashMap<String, BTreeSet<String>>,
    pub docs: BTreeMap<String, Doc>,
    pub sources: BTreeMap<String, SourceFile>,
    /// Declarations currently queued or running.
    pub pending: HashSet<String>,
    /// Incremented by every `apply` that changed something.
    pub revision: u64,
}

/// Formal status of a declaration or record plus a one-line explanation.
#[derive(Clone, Debug, PartialEq)]
pub struct Formal {
    pub status: FormalStatus,
    pub why: String,
}

#[derive(Debug, Default)]
pub struct Delta {
    /// Record ids whose active version appeared, changed or disappeared.
    pub ids: BTreeSet<String>,
    pub files: Vec<String>,
    pub manifest: bool,
    pub layouts: bool,
}

impl Index {
    pub fn load(p: &Project) -> Index {
        let mut i = Index::default();
        i.apply(scan(p, &lean::machine_key()));
        i
    }

    /// Merge parsed files. Cost is proportional to the changed files, not the project.
    pub fn apply(&mut self, mut batch: Vec<Parsed>) -> Delta {
        let mut d = Delta::default();
        // Deletions first, so a rename is not mistaken for a duplicate id.
        batch.sort_by_key(|f| !matches!(f.body, Body::Deleted));
        for f in batch {
            if self.apply_one(f, &mut d) {
                self.revision += 1;
            }
        }
        d
    }

    fn apply_one(&mut self, f: Parsed, d: &mut Delta) -> bool {
        let Parsed { rel, hash, modified, len, body } = f;
        match body {
            Body::Other(k) => {
                d.manifest |= k == FileKind::Manifest;
                d.layouts |= k == FileKind::Layout;
                false
            }
            Body::Deleted => {
                let mut hit = false;
                if let Some(e) = self.files.get(&rel).cloned() {
                    if let Some(r) = &e.record {
                        self.reclaim(r.id(), &mut d.ids, |s| s.claim(r.id(), &rel, false));
                    }
                    self.files.remove(&rel);
                    hit = true;
                }
                hit |= self.set_doc(&rel, None);
                hit |= self.set_source(&rel, None);
                if hit {
                    d.files.push(rel);
                } else if rel.ends_with(".mathres") {
                    d.manifest = true;
                }
                hit
            }
            Body::Record { rec, attested } => {
                let old = self.files.get(&rel).cloned();
                if old.as_ref().is_some_and(|o| o.error.is_none() && o.hash == hash && !hash.is_empty()) {
                    return false;
                }
                let id = rec.id().to_string();
                let haystack = haystack(&rec);
                let entry = Entry { rel: rel.clone(), kind: rec.kind(), hash, modified, record: Some(rec), error: None, attested, haystack };
                let old_id = old.and_then(|o| o.record).map(|r| r.id().to_string());
                if let Some(o) = old_id.filter(|o| *o != id) {
                    self.reclaim(&o, &mut d.ids, |s| s.claim(&o, &rel, false));
                }
                self.reclaim(&id, &mut d.ids, |s| {
                    s.files.insert(rel.clone(), entry);
                    s.claim(&id, &rel, true);
                });
                d.files.push(rel);
                true
            }
            Body::Invalid { kind, error } => {
                let e = self.files.entry(rel.clone()).or_insert_with(|| Entry {
                    rel: rel.clone(),
                    kind,
                    hash: String::new(),
                    modified: String::new(),
                    record: None,
                    error: None,
                    attested: false,
                    haystack: String::new(),
                });
                e.hash = hash;
                e.modified = modified;
                e.error = Some(error);
                d.files.push(rel);
                true
            }
            Body::Proof(text) => {
                let links = wiki_links(&text);
                let lower = text.to_lowercase();
                let hit = self.set_doc(&rel, Some(Doc { text, lower, hash, modified, links }));
                if hit {
                    d.files.push(rel);
                }
                hit
            }
            Body::Source { symbols } => {
                let hit = self.set_source(&rel, Some(SourceFile { modified, len, hash, symbols }));
                if hit {
                    d.files.push(rel);
                }
                hit
            }
        }
    }

    fn claim(&mut self, id: &str, rel: &str, add: bool) {
        if add {
            self.claims.entry(id.into()).or_default().insert(rel.into());
        } else if let Some(s) = self.claims.get_mut(id) {
            s.remove(rel);
            if s.is_empty() {
                self.claims.remove(id);
            }
        }
    }

    /// Run `f`, then move reverse references from the previously active version of `id` to the new one.
    fn reclaim(&mut self, id: &str, ids: &mut BTreeSet<String>, f: impl FnOnce(&mut Self)) {
        let before = self.get(id).cloned();
        f(self);
        let after = self.get(id).cloned();
        if before.as_ref().map(Arc::as_ptr) == after.as_ref().map(Arc::as_ptr) {
            return;
        }
        ids.insert(id.into());
        if let Some(b) = before {
            self.unlink(id, b.refs().into_iter().map(|r| r.0));
            if let Record::Evidence(e) = &*b {
                if let Some(s) = self.evidence.get_mut(&e.declaration) {
                    s.remove(id);
                }
            }
        }
        if let Some(a) = after {
            for (t, role) in a.refs() {
                self.backlinks.entry(t).or_default().entry(id.into()).or_default().insert(role);
            }
            if let Record::Evidence(e) = &*a {
                self.evidence.entry(e.declaration.clone()).or_default().insert(id.into());
            }
        }
    }

    fn unlink(&mut self, src: &str, targets: impl Iterator<Item = String>) {
        for t in targets {
            if let Some(m) = self.backlinks.get_mut(&t) {
                m.remove(src);
                if m.is_empty() {
                    self.backlinks.remove(&t);
                }
            }
        }
    }

    fn set_doc(&mut self, rel: &str, doc: Option<Doc>) -> bool {
        let old = self.docs.remove(rel);
        let changed = old.as_ref().map(|d| &d.hash) != doc.as_ref().map(|d| &d.hash);
        if let Some(o) = old {
            self.unlink(rel, o.links.into_iter());
        }
        if let Some(n) = doc {
            for l in &n.links {
                self.backlinks.entry(l.clone()).or_default().entry(rel.into()).or_default().insert(RefRole::Mention);
            }
            self.docs.insert(rel.into(), n);
        }
        changed
    }

    fn set_source(&mut self, rel: &str, src: Option<SourceFile>) -> bool {
        let old = self.sources.remove(rel);
        for s in old.iter().flat_map(|o| &o.symbols).flatten() {
            if let Some(f) = self.symbols.get_mut(&s.name) {
                f.remove(rel);
            }
        }
        for s in src.iter().flat_map(|o| &o.symbols).flatten() {
            self.symbols.entry(s.name.clone()).or_default().insert(rel.into());
        }
        let key = |s: &SourceFile| (s.hash.clone(), s.modified.clone(), s.len);
        let changed = old.as_ref().map(key) != src.as_ref().map(key);
        if let Some(s) = src {
            self.sources.insert(rel.into(), s);
        }
        changed
    }

    // --- Queries -----------------------------------------------------------------------------

    /// The entry that currently owns `id`.
    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.files.get(self.claims.get(id)?.first()?)
    }
    pub fn get(&self, id: &str) -> Option<&Arc<Record>> {
        self.entry(id)?.record.as_ref()
    }
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.get(id)?.as_node()
    }
    pub fn task(&self, id: &str) -> Option<&Task> {
        self.get(id)?.as_task()
    }
    pub fn exists(&self, id: &str) -> bool {
        self.claims.contains_key(id)
    }
    pub fn file(&self, rel: &str) -> Option<&Entry> {
        self.files.get(rel)
    }
    /// Active records in id order.
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.claims.values().filter_map(|f| self.files.get(f.first()?))
    }
    pub fn records(&self) -> impl Iterator<Item = &Arc<Record>> {
        self.entries().filter_map(|e| e.record.as_ref())
    }
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.records().filter_map(|r| r.as_node())
    }
    pub fn tasks(&self) -> impl Iterator<Item = &Task> {
        self.records().filter_map(|r| r.as_task())
    }
    pub fn edges(&self) -> impl Iterator<Item = &Edge> {
        self.records().filter_map(|r| r.as_edge())
    }
    pub fn invalid_files(&self) -> impl Iterator<Item = &Entry> {
        self.files.values().filter(|e| e.error.is_some())
    }
    pub fn duplicates(&self) -> impl Iterator<Item = (&String, &BTreeSet<String>)> {
        self.claims.iter().filter(|(_, f)| f.len() > 1)
    }
    pub fn backlinks(&self, id: &str) -> impl Iterator<Item = (&String, &BTreeSet<RefRole>)> {
        self.backlinks.get(id).into_iter().flatten()
    }
    pub fn all_targets(&self) -> impl Iterator<Item = (&String, &BTreeMap<String, BTreeSet<RefRole>>)> {
        self.backlinks.iter()
    }
    /// Edge records touching `id`.
    pub fn edges_of<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Edge> + 'a {
        self.backlinks(id)
            .filter(|(_, r)| r.contains(&RefRole::EdgeFrom) || r.contains(&RefRole::EdgeTo))
            .filter_map(|(s, _)| self.get(s)?.as_edge())
    }

    /// Relative path of the proof document for a node, explicit or by naming convention.
    pub fn proof_path(&self, n: &Node) -> Option<String> {
        if !n.proof_file.is_empty() {
            return Some(n.proof_file.replace('\\', "/"));
        }
        let r = Project::proof_rel(&n.id);
        self.docs.contains_key(&r).then_some(r)
    }
    /// Proof text, from the index or (for documents outside `proofs/`) from disk.
    pub fn proof_text(&self, p: &Project, n: &Node) -> Option<String> {
        if let Some(r) = self.proof_path(n) {
            if let Some(d) = self.docs.get(&r) {
                return Some(d.text.to_string());
            }
            return fsx::read_text(&fsx::resolve(&p.root, &r).ok()?, fsx::MAX_TEXT_BYTES).ok();
        }
        (!n.proof.trim().is_empty()).then(|| n.proof.clone())
    }

    /// Source file and line of a declaration, found by the heuristic scanner.
    pub fn locate(&self, decl: &str) -> Option<(String, usize)> {
        let f = self.symbols.get(decl)?.first()?;
        let line = self.sources.get(f)?.symbols.as_ref()?.iter().find(|s| s.name == decl)?.line;
        Some((f.clone(), line))
    }

    /// All evidence for a declaration, newest first.
    pub fn evidence(&self, decl: &str) -> Vec<(&Evidence, bool)> {
        let mut v: Vec<_> = self
            .evidence
            .get(decl)
            .into_iter()
            .flatten()
            .filter_map(|id| {
                let e = self.entry(id)?;
                match &**e.record.as_ref()? {
                    Record::Evidence(x) => Some((x, e.attested)),
                    _ => None,
                }
            })
            .collect();
        v.sort_by(|a, b| (&b.0.finished, &b.0.id).cmp(&(&a.0.finished, &a.0.id)));
        v
    }

    /// Files whose content no longer matches the evidence fingerprint.
    pub fn stale_files<'a>(&self, e: &'a Evidence) -> Vec<&'a str> {
        e.fingerprint
            .iter()
            .filter(|(f, h)| match self.sources.get(*f) {
                Some(s) => s.hash != **h,
                None => !h.is_empty(),
            })
            .map(|(f, _)| f.as_str())
            .collect()
    }

    /// Status of one declaration, derived from its newest locally attested evidence.
    pub fn decl_status(&self, decl: &str) -> Formal {
        let f = |status, why: String| Formal { status, why };
        if self.pending.contains(decl) {
            return f(FormalStatus::Pending, "queued or running".into());
        }
        let all = self.evidence(decl);
        let Some((e, _)) = all.iter().find(|(_, ok)| *ok) else {
            return match all.first() {
                Some(_) => f(
                    FormalStatus::Unverified,
                    "evidence exists but was not produced on this machine (or was edited); re-run verification".into(),
                ),
                None => f(FormalStatus::Unverified, "no verification evidence".into()),
            };
        };
        let stale = self.stale_files(e);
        if e.fingerprint.is_empty() || !stale.is_empty() {
            return f(FormalStatus::Stale, format!("changed since verification: {}", stale.join(", ")));
        }
        let s = match e.outcome {
            Outcome::Verified => FormalStatus::Verified,
            Outcome::VerifiedWithAssumptions => FormalStatus::VerifiedWithAssumptions,
            Outcome::Failed => FormalStatus::Failed,
        };
        f(s, e.detail.clone())
    }

    /// Status of a record: the weakest status among its linked declarations.
    pub fn formal(&self, n: &Node) -> Formal {
        let rank = |s: FormalStatus| match s {
            FormalStatus::Failed => 0,
            FormalStatus::Stale => 1,
            FormalStatus::Pending => 2,
            FormalStatus::Unverified | FormalStatus::NotAttempted => 3,
            FormalStatus::VerifiedWithAssumptions => 4,
            FormalStatus::Verified => 5,
        };
        n.lean
            .iter()
            .map(|l| {
                let mut f = self.decl_status(l.decl());
                f.why = format!("{}: {}", l.decl(), f.why);
                f
            })
            .min_by_key(|f| rank(f.status))
            .unwrap_or(Formal { status: FormalStatus::NotAttempted, why: "no Lean declaration linked".into() })
    }

    /// Distinct research areas including every parent level.
    pub fn areas(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for a in self.records().map(|r| r.area()).filter(|a| !a.is_empty()) {
            let mut acc = String::new();
            for part in a.split('/').filter(|s| !s.is_empty()) {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(part);
                out.insert(acc.clone());
            }
        }
        out
    }
}

fn haystack(r: &Record) -> String {
    // Searching the compact JSON covers every field, including unknown ones.
    fn push(v: &serde_json::Value, out: &mut String) {
        match v {
            serde_json::Value::String(s) => {
                out.push_str(s);
                out.push('\n');
            }
            serde_json::Value::Array(a) => a.iter().for_each(|v| push(v, out)),
            serde_json::Value::Object(o) => o.values().for_each(|v| push(v, out)),
            serde_json::Value::Null | serde_json::Value::Bool(_) => {}
            n => {
                out.push_str(&n.to_string());
                out.push('\n');
            }
        }
    }
    if matches!(r, Record::Edge(_)) {
        return r.title().to_lowercase();
    }
    let mut s = String::new();
    push(&r.to_value(), &mut s);
    s.to_lowercase()
}
