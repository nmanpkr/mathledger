//! State of one open project. The UI thread owns the index; loading, analysis and verification
//! run on worker threads and report back through channels.

use eframe::egui;
use mathres_core::fsx::{self, Expect};
use mathres_core::index::{self, Body, Delta};
use mathres_core::insight::{self, Obligation, ObstructionRow, Stats};
use mathres_core::lean::Plan;
use mathres_core::snapshot::{self, Event};
use mathres_core::sync::{merge3, Watcher};
use mathres_core::validate::{self, Diagnostic};
use mathres_core::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Everything computed from the index. Replaced as a whole when a background pass finishes.
#[derive(Default)]
pub struct Derived {
    pub an: Analysis,
    pub stats: Stats,
    pub diagnostics: Vec<Diagnostic>,
    pub obligations: Vec<Obligation>,
    pub obstructions: Vec<ObstructionRow>,
    pub events: Vec<Event>,
}

enum Msg {
    Loaded(Box<Index>),
    Derived(Box<Derived>),
    Log(String),
    Verified(std::result::Result<Vec<Evidence>, String>),
}

/// An editable copy of something on disk, with undo history and conflict tracking.
pub struct Edit<T> {
    /// None until first saved.
    pub rel: Option<String>,
    hash: Option<String>,
    /// Content last read from or written to disk.
    pub saved: T,
    pub draft: T,
    seen: T,
    undo: Vec<T>,
    redo: Vec<T>,
    touched: Instant,
    /// Hashes of earlier versions written here; late watcher messages about them are ignored.
    past: Vec<String>,
    /// External version that collides with unsaved changes.
    pub conflict: Option<(T, String)>,
    pub error: Option<String>,
}

impl<T: Clone + PartialEq> Edit<T> {
    pub fn existing(v: T, rel: String, hash: String) -> Self {
        Self { rel: Some(rel), hash: Some(hash), ..Self::new(v) }
    }
    pub fn new(v: T) -> Self {
        Edit {
            rel: None,
            hash: None,
            saved: v.clone(),
            seen: v.clone(),
            draft: v,
            undo: vec![],
            redo: vec![],
            touched: Instant::now(),
            past: vec![],
            conflict: None,
            error: None,
        }
    }
    pub fn dirty(&self) -> bool {
        self.rel.is_none() || self.draft != self.saved
    }
    /// Call after the widgets ran. Groups quick successive changes into one undo step.
    pub fn track(&mut self) {
        if self.draft != self.seen {
            if self.touched.elapsed() > Duration::from_millis(700) || self.undo.is_empty() {
                self.undo.push(self.seen.clone());
                if self.undo.len() > 200 {
                    self.undo.remove(0);
                }
            }
            self.redo.clear();
            self.seen = self.draft.clone();
            self.touched = Instant::now();
            self.error = None;
        }
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo(&mut self) {
        if let Some(v) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.draft, v.clone()));
            self.seen = v;
        }
    }
    pub fn redo(&mut self) {
        if let Some(v) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.draft, v.clone()));
            self.seen = v;
        }
    }
    /// Take note of the version currently on disk.
    pub fn observe(&mut self, disk: &T, hash: &str) {
        if self.hash.as_deref() == Some(hash) || self.past.iter().any(|p| p == hash) {
            return;
        }
        if *disk == self.draft || !self.dirty() {
            if *disk != self.draft {
                self.undo.push(self.draft.clone());
            }
            self.rebase(disk.clone(), hash.into());
            self.draft = disk.clone();
            self.seen = disk.clone();
        } else if self.conflict.as_ref().is_none_or(|c| c.1 != hash) {
            self.conflict = Some((disk.clone(), hash.into()));
        }
    }
    /// Make `disk` the version that the next save replaces, keeping the draft.
    fn rebase(&mut self, disk: T, hash: String) {
        self.saved = disk;
        self.hash = Some(hash);
        self.conflict = None;
        self.error = None;
    }
    pub fn keep_mine(&mut self) {
        if let Some((t, h)) = self.conflict.take() {
            self.rebase(t, h);
        }
    }
    pub fn take_theirs(&mut self) {
        if let Some((t, h)) = self.conflict.take() {
            self.undo.push(self.draft.clone());
            self.draft = t.clone();
            self.seen = t.clone();
            self.rebase(t, h);
        }
    }
    fn expect(&self) -> Expect {
        self.hash.clone().map(Expect::Hash).unwrap_or(Expect::New)
    }
    fn stored(&mut self, v: T, rel: String, hash: String) {
        self.past.extend(self.hash.take());
        let keep = self.past.len().saturating_sub(20);
        self.past.drain(..keep);
        self.rel = Some(rel);
        self.rebase(v, hash);
    }
    fn autosave_due(&self, secs: u32) -> bool {
        secs > 0
            && self.rel.is_some()
            && self.draft != self.saved
            && self.conflict.is_none()
            && self.error.is_none()
            && self.touched.elapsed() > Duration::from_secs(secs as u64)
    }
}

#[derive(Default)]
pub struct Verification {
    pub queue: VecDeque<Plan>,
    pub running: Option<Plan>,
    cancel: Arc<AtomicBool>,
    pub log: Vec<String>,
}

pub struct ApplicationLogEntry {
    pub text: String,
    /// Record ID and source path captured when the update was logged.
    pub record: Option<(String, String)>,
}

pub struct Session {
    pub p: Project,
    pub ix: Arc<Index>,
    pub d: Arc<Derived>,
    pub loading: bool,
    pub opened: Instant,
    pub load_time: Option<Duration>,
    watcher: Option<Watcher>,
    pub watch_error: Option<String>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    analyze: Sender<(Project, Arc<Index>)>,
    pub records: HashMap<String, Edit<Record>>,
    pub docs: HashMap<String, Edit<String>>,
    pub verify: Verification,
    pub selected: BTreeSet<String>,
    /// Record shown in the inspector.
    pub focus: Option<String>,
    back: Vec<String>,
    forward: Vec<String>,
    pub log: Vec<ApplicationLogEntry>,
    pub toasts: Vec<(String, bool, Instant)>,
    /// Set when layouts changed on disk.
    pub layouts_changed: bool,
    ctx: egui::Context,
}

impl Session {
    pub fn open(p: Project, ctx: &egui::Context) -> Session {
        let (tx, rx) = channel();
        let (atx, arx) = channel::<(Project, Arc<Index>)>();
        let c = ctx.clone();
        // Start watching before scanning, so no change can fall between the two.
        let (watcher, watch_error) = match Watcher::start(&p, move || c.request_repaint()) {
            Ok(w) => (Some(w), None),
            Err(e) => (None, Some(e)),
        };
        let (t, c, proj) = (tx.clone(), ctx.clone(), p.clone());
        std::thread::spawn(move || {
            let _ = t.send(Msg::Loaded(Box::new(Index::load(&proj))));
            c.request_repaint();
        });
        let (t, c) = (tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            while let Ok(mut job) = arx.recv() {
                while let Ok(newer) = arx.try_recv() {
                    job = newer;
                }
                let (p, ix) = job;
                let an = Analysis::build(&ix);
                if let Err(e) = snapshot::record_events(&p, &ix) {
                    tracing::warn!("journal: {e}");
                }
                let d = Derived {
                    stats: insight::stats(&ix, &an),
                    diagnostics: validate::validate(&p, &ix, &an),
                    obligations: insight::obligations(&p.manifest, &ix, &an),
                    obstructions: insight::obstruction_map(&ix),
                    events: snapshot::read_events(&p, 1000),
                    an,
                };
                if t.send(Msg::Derived(Box::new(d))).is_err() {
                    return;
                }
                c.request_repaint();
            }
        });
        Session {
            p,
            ix: Default::default(),
            d: Default::default(),
            loading: true,
            opened: Instant::now(),
            load_time: None,
            watcher,
            watch_error,
            tx,
            rx,
            analyze: atx,
            records: HashMap::new(),
            docs: HashMap::new(),
            verify: Verification::default(),
            selected: BTreeSet::new(),
            focus: None,
            back: vec![],
            forward: vec![],
            log: vec![],
            toasts: vec![],
            layouts_changed: true,
            ctx: ctx.clone(),
        }
    }

    pub fn an(&self) -> &Analysis {
        &self.d.an
    }
    pub fn note(&mut self, s: impl Into<String>) {
        self.log_update(s.into(), None);
    }
    fn log_update(&mut self, text: String, record: Option<(String, String)>) {
        self.log.push(ApplicationLogEntry { text: format!("{}  {text}", &fsx::now()[11..19]), record });
        if self.log.len() > 2000 {
            self.log.drain(..500);
        }
    }
    pub fn toast(&mut self, s: impl Into<String>, error: bool) {
        let s = s.into();
        self.note(s.clone());
        self.toasts.push((s, error, Instant::now()));
    }
    fn reanalyze(&self) {
        let _ = self.analyze.send((self.p.clone(), self.ix.clone()));
    }

    /// Process background results. Called once per frame.
    pub fn poll(&mut self) {
        let msgs: Vec<Msg> = self.rx.try_iter().collect();
        for m in msgs {
            match m {
                Msg::Loaded(ix) => {
                    self.ix = Arc::from(ix);
                    self.loading = false;
                    self.load_time = Some(self.opened.elapsed());
                    let n = self.ix.records().count();
                    self.note(format!("indexed {n} records in {} ms", self.opened.elapsed().as_millis()));
                    self.reanalyze();
                }
                Msg::Derived(d) => self.d = Arc::from(d),
                Msg::Log(l) => {
                    self.verify.log.push(l);
                    if self.verify.log.len() > 5000 {
                        self.verify.log.drain(..1000);
                    }
                }
                Msg::Verified(r) => {
                    if let Some(p) = self.verify.running.take() {
                        let ix = Arc::make_mut(&mut self.ix);
                        p.decls.iter().for_each(|d| {
                            ix.pending.remove(d);
                        });
                        ix.revision += 1;
                    }
                    match r {
                        Ok(ev) => {
                            let rels: Vec<String> =
                                ev.iter().map(|e| Project::record_rel(RecordKind::Evidence, &e.id)).collect();
                            self.refresh(&rels);
                            let good = ev.iter().filter(|e| e.outcome != Outcome::Failed).count();
                            self.toast(format!("Verification finished: {good} of {} declarations accepted", ev.len()), good < ev.len());
                        }
                        Err(e) => {
                            self.toast(format!("Verification did not complete: {e}"), true);
                            self.reanalyze();
                        }
                    }
                    self.start_next();
                }
            }
        }
        if !self.loading {
            let batches: Vec<_> = self.watcher.iter().flat_map(|w| w.updates.try_iter()).collect();
            for b in batches {
                self.apply(b);
            }
        }
        self.autosave();
    }

    fn apply(&mut self, batch: Vec<index::Parsed>) {
        // Docs outside `proofs/` and other sources are opened by path, so observe them directly.
        for f in &batch {
            if matches!(f.body, Body::Source { .. }) && self.docs.contains_key(&f.rel) {
                if let Ok(t) = self.read(&f.rel) {
                    let h = fsx::hash(t.as_bytes());
                    if let Some(e) = self.docs.get_mut(&f.rel) {
                        e.observe(&t, &h);
                    }
                }
            }
        }
        let rev = self.ix.revision;
        let d: Delta = Arc::make_mut(&mut self.ix).apply(batch);
        self.layouts_changed |= d.layouts;
        if d.manifest {
            match Project::open(&self.p.root) {
                Ok(p) if p.manifest_hash != self.p.manifest_hash => {
                    self.p = p;
                    self.note("project manifest reloaded");
                    self.reanalyze();
                }
                Ok(_) => {}
                Err(e) => self.toast(format!("Manifest is invalid, keeping the last good version: {e}"), true),
            }
        }
        if self.ix.revision == rev {
            return;
        }
        let mut other_files = Vec::new();
        for rel in d.files {
            let record = self.ix.file(&rel).filter(|entry| entry.error.is_none()).and_then(|entry| entry.record.as_ref());
            if let Some(record) = record.filter(|record| self.ix.entry(record.id()).is_some_and(|entry| entry.rel == rel)) {
                self.log_update(format!("updated {}", record.title()), Some((record.id().into(), rel)));
            } else {
                other_files.push(rel);
            }
        }
        if !other_files.is_empty() {
            let shown = other_files.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
            let more = other_files.len().saturating_sub(3);
            self.note(format!("updated {shown}{}", if more > 0 { format!(" and {more} more") } else { String::new() }));
        }
        let ix = self.ix.clone();
        for (id, e) in &mut self.records {
            if let Some((r, h)) = ix.entry(id).filter(|x| x.error.is_none()).and_then(|x| Some((x.record.clone()?, x.hash.clone()))) {
                e.observe(&r, &h);
            }
        }
        for (rel, e) in &mut self.docs {
            if let Some(d) = ix.docs.get(rel) {
                e.observe(&d.text.to_string(), &d.hash);
            }
        }
        self.reanalyze();
    }

    /// Re-read specific files now instead of waiting for the watcher.
    pub fn refresh(&mut self, rels: &[String]) {
        let key = lean::machine_key();
        let b = rels.iter().filter_map(|r| index::parse_file(&self.p, &key, r)).collect();
        self.apply(b);
    }
    pub fn rescan(&mut self) {
        if let Some(w) = &self.watcher {
            w.rescan();
        }
    }

    // --- Selection and navigation ---------------------------------------------------------------

    pub fn select(&mut self, id: &str) {
        if self.focus.as_deref() != Some(id) {
            self.back.extend(self.focus.take());
            self.forward.clear();
            self.focus = Some(id.into());
        }
        self.selected = BTreeSet::from([id.to_string()]);
    }
    pub fn go(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.back, &mut self.forward) } else { (&mut self.forward, &mut self.back) };
        if let Some(id) = from.pop() {
            to.extend(self.focus.take());
            self.selected = BTreeSet::from([id.clone()]);
            self.focus = Some(id);
        }
    }
    pub fn can_go(&self, back: bool) -> bool {
        !if back { &self.back } else { &self.forward }.is_empty()
    }

    // --- Editing --------------------------------------------------------------------------------

    /// Open an edit buffer for an existing record. False if there is no valid version to edit.
    pub fn edit_record(&mut self, id: &str) -> bool {
        if self.records.contains_key(id) {
            return true;
        }
        let Some(e) = self.ix.entry(id) else { return false };
        let Some(r) = &e.record else { return false };
        self.records.insert(id.into(), Edit::existing((**r).clone(), e.rel.clone(), e.hash.clone()));
        true
    }
    pub fn read(&self, rel: &str) -> std::result::Result<String, String> {
        fsx::resolve(&self.p.root, rel).and_then(|p| fsx::read_text(&p, fsx::MAX_TEXT_BYTES)).map_err(|e| e.to_string())
    }
    /// Open a text document. A missing proof file starts empty and is created on first save.
    pub fn edit_doc(&mut self, rel: &str) -> std::result::Result<(), String> {
        if self.docs.contains_key(rel) {
            return Ok(());
        }
        let path = fsx::resolve(&self.p.root, rel).map_err(|e| e.to_string())?;
        let e = if path.exists() {
            let t = self.read(rel)?;
            let h = fsx::hash(t.as_bytes());
            Edit::existing(t, rel.into(), h)
        } else {
            Edit::new(String::new())
        };
        self.docs.insert(rel.into(), e);
        Ok(())
    }

    pub fn save_record(&mut self, id: &str) -> bool {
        let Some(e) = self.records.get_mut(id) else { return false };
        if !e.dirty() {
            return true;
        }
        if e.conflict.is_some() {
            return false;
        }
        let mut r = e.draft.clone();
        r.set_modified(&fsx::now());
        if e.rel.is_none() && self.ix.exists(id) {
            e.error = Some(format!("id `{id}` is already in use"));
            return false;
        }
        match self.p.save_record(&r, e.rel.as_deref(), &e.expect()) {
            Ok((rel, h)) => {
                e.stored(r.clone(), rel.clone(), h);
                e.draft = r.clone();
                e.seen = r;
                self.refresh(&[rel]);
                true
            }
            Err(Error::Conflict(_)) => {
                let rel = e.rel.clone().unwrap_or_else(|| Project::record_rel(r.kind(), id));
                self.refresh(&[rel]);
                if let Some(e) = self.records.get_mut(id).filter(|e| e.conflict.is_none()) {
                    e.error = Some("the file changed on disk and its new content is not valid; fix or revert it first".into());
                }
                false
            }
            Err(x) => {
                e.error = Some(x.to_string());
                false
            }
        }
    }

    pub fn save_doc(&mut self, rel: &str) -> bool {
        let Some(e) = self.docs.get_mut(rel) else { return false };
        if !e.dirty() {
            return true;
        }
        if e.conflict.is_some() {
            return false;
        }
        let t = e.draft.clone();
        match self.p.save_text(rel, &t, &e.expect()) {
            Ok(h) => {
                e.stored(t, rel.into(), h);
                self.refresh(&[rel.to_string()]);
                true
            }
            Err(Error::Conflict(_)) => {
                let disk = self.read(rel);
                if let (Some(e), Ok(t)) = (self.docs.get_mut(rel), disk) {
                    let h = fsx::hash(t.as_bytes());
                    e.past.clear();
                    e.observe(&t, &h);
                }
                false
            }
            Err(x) => {
                e.error = Some(x.to_string());
                false
            }
        }
    }

    /// Merge an external version into the draft where both sides changed different fields.
    pub fn merge(&mut self, id: &str) {
        let Some(e) = self.records.get_mut(id) else { return };
        let Some((theirs, h)) = e.conflict.clone() else { return };
        match merge3(&e.saved.to_value(), &e.draft.to_value(), &theirs.to_value()) {
            Ok(v) => match Record::from_value(theirs.kind(), v) {
                Ok(m) => {
                    e.undo.push(e.draft.clone());
                    e.draft = m.clone();
                    e.seen = m;
                    e.rebase(theirs, h);
                    self.toast("Merged both versions; review and save", false);
                }
                Err(x) => e.error = Some(x),
            },
            Err(f) => e.error = Some(format!("both versions changed: {}. Choose one.", f.join(", "))),
        }
    }

    fn autosave(&mut self) {
        let secs = self.p.manifest.preferences.autosave_seconds;
        let r: Vec<String> = self.records.iter().filter(|(_, e)| e.autosave_due(secs)).map(|(k, _)| k.clone()).collect();
        let d: Vec<String> = self.docs.iter().filter(|(_, e)| e.autosave_due(secs)).map(|(k, _)| k.clone()).collect();
        r.iter().for_each(|k| {
            self.save_record(k);
        });
        d.iter().for_each(|k| {
            self.save_doc(k);
        });
        if secs > 0 && self.unsaved().next().is_some() {
            self.ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
    pub fn unsaved(&self) -> impl Iterator<Item = &String> {
        self.records
            .iter()
            .filter(|(_, e)| e.dirty())
            .map(|(k, _)| k)
            .chain(self.docs.iter().filter(|(_, e)| e.draft != e.saved).map(|(k, _)| k))
    }
    pub fn save_all(&mut self) -> bool {
        let r: Vec<String> = self.records.iter().filter(|(_, e)| e.dirty()).map(|(k, _)| k.clone()).collect();
        let d: Vec<String> = self.docs.iter().filter(|(_, e)| e.draft != e.saved).map(|(k, _)| k.clone()).collect();
        let a = r.iter().filter(|k| !self.save_record(k)).count();
        let b = d.iter().filter(|k| !self.save_doc(k)).count();
        a + b == 0
    }

    /// One-off change to a stored record (status buttons, Kanban moves, graph edits). Goes through
    /// an open editor if there is one, so the two can never disagree.
    pub fn modify(&mut self, id: &str, f: impl FnOnce(&mut Record)) -> bool {
        let open = self.records.contains_key(id);
        if !self.edit_record(id) {
            self.toast(format!("{id} cannot be edited until its file is valid"), true);
            return false;
        }
        let Some(e) = self.records.get_mut(id) else { return false };
        if open && e.conflict.is_some() {
            self.toast(format!("resolve the conflict in {id} first"), true);
            return false;
        }
        f(&mut e.draft);
        e.track();
        let ok = self.save_record(id);
        if !ok {
            let why = self.records.get(id).and_then(|e| e.error.clone()).unwrap_or_else(|| "it changed on disk".into());
            self.toast(format!("could not save {id}: {why}"), true);
        }
        if !open {
            self.records.remove(id);
        }
        ok
    }

    /// Create a record immediately.
    pub fn create(&mut self, r: Record) -> bool {
        match self.p.save_record(&r, None, &Expect::New) {
            Ok((rel, _)) => {
                self.refresh(&[rel]);
                true
            }
            Err(e) => {
                self.toast(format!("could not create {}: {e}", r.id()), true);
                false
            }
        }
    }

    pub fn delete(&mut self, id: &str) {
        let Some(e) = self.ix.entry(id) else {
            self.records.remove(id);
            return;
        };
        let (rel, hash) = (e.rel.clone(), e.hash.clone());
        match self.p.trash(&rel, &Expect::Hash(hash)) {
            Ok(_) => {
                self.records.remove(id);
                self.selected.remove(id);
                self.refresh(&[rel]);
                self.toast(format!("Moved {id} to .mathres/trash"), false);
            }
            Err(x) => self.toast(format!("could not delete {id}: {x}"), true),
        }
    }

    pub fn save_manifest(&mut self, m: Manifest) -> std::result::Result<(), String> {
        let scope = |m: &Manifest| (m.source_dirs.clone(), m.lean.clone());
        let rescan = scope(&m) != scope(&self.p.manifest);
        self.p.save_manifest(m).map_err(|e| e.to_string())?;
        if rescan {
            // Different directories: watch and index them from scratch.
            let c = self.ctx.clone();
            match Watcher::start(&self.p, move || c.request_repaint()) {
                Ok(w) => self.watcher = Some(w),
                Err(e) => self.watch_error = Some(e),
            }
            let mut ix = Index::load(&self.p);
            ix.revision = self.ix.revision + 1;
            ix.pending = self.ix.pending.clone();
            self.ix = Arc::new(ix);
        }
        self.reanalyze();
        Ok(())
    }

    // --- Verification ---------------------------------------------------------------------------

    /// Only called from the approval dialog.
    pub fn enqueue(&mut self, plans: Vec<Plan>) {
        let ix = Arc::make_mut(&mut self.ix);
        for p in &plans {
            ix.pending.extend(p.decls.iter().cloned());
        }
        ix.revision += 1;
        self.verify.queue.extend(plans);
        self.start_next();
    }
    fn start_next(&mut self) {
        if self.verify.running.is_some() {
            return;
        }
        let Some(plan) = self.verify.queue.pop_front() else { return };
        self.verify.cancel = Arc::default();
        self.verify.log.push(format!("--- {} ---", plan.source_file));
        let (p, pl, cancel, tx, ctx) = (self.p.clone(), plan.clone(), self.verify.cancel.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = verify::execute(&p, &pl, &cancel, &mut |l| {
                let _ = tx.send(Msg::Log(l.into()));
                ctx.request_repaint();
            });
            let _ = tx.send(Msg::Verified(r.map_err(|e| e.to_string())));
            ctx.request_repaint();
        });
        self.verify.running = Some(plan);
    }
    pub fn cancel_verification(&mut self) {
        self.verify.cancel.store(true, Ordering::Relaxed);
        let ix = Arc::make_mut(&mut self.ix);
        for p in self.verify.queue.drain(..) {
            p.decls.iter().for_each(|d| {
                ix.pending.remove(d);
            });
        }
        ix.revision += 1;
    }

    /// Records per day over the recorded history, for the activity timeline.
    pub fn activity(&self) -> BTreeMap<String, usize> {
        let mut m = BTreeMap::new();
        for e in &self.d.events {
            *m.entry(e.at.chars().take(10).collect()).or_default() += 1;
        }
        m
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Do not leave Lean processes behind.
        self.verify.cancel.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e() -> Edit<String> {
        Edit::existing("a".into(), "f".into(), "h1".into())
    }
    #[test]
    fn clean_buffers_follow_the_disk_and_dirty_ones_conflict() {
        let mut x = e();
        x.observe(&"b".into(), "h2");
        assert!(x.draft == "b" && !x.dirty());
        x.draft = "mine".into();
        x.track();
        x.observe(&"theirs".into(), "h3");
        assert_eq!(x.draft, "mine");
        assert!(x.conflict.is_some() && !x.autosave_due(1));
        x.take_theirs();
        assert!(x.draft == "theirs" && x.conflict.is_none());
        x.undo();
        assert_eq!(x.draft, "mine", "the overwritten draft can be recovered");
    }
    #[test]
    fn keeping_mine_targets_the_new_disk_version() {
        let mut x = e();
        x.draft = "mine".into();
        x.observe(&"theirs".into(), "h3");
        x.keep_mine();
        assert_eq!(x.expect(), Expect::Hash("h3".into()));
        assert!(x.dirty() && x.draft == "mine");
    }
    #[test]
    fn late_notifications_about_own_writes_are_ignored() {
        let mut x = e();
        x.draft = "b".into();
        x.stored("b".into(), "f".into(), "h2".into());
        x.observe(&"a".into(), "h1");
        assert!(x.draft == "b" && x.conflict.is_none());
    }
    #[test]
    fn undo_and_redo() {
        let mut x = e();
        x.draft = "b".into();
        x.track();
        x.undo();
        assert_eq!(x.draft, "a");
        x.redo();
        assert_eq!(x.draft, "b");
    }
}
