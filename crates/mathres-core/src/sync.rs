//! Event-driven synchronization: filesystem events are debounced and parsed on a worker thread;
//! the owner of the index applies the results.

use crate::index::{self, classify, Body, Parsed};
use crate::project::{Project, META};
use crate::{fsx, lean};
use notify::{RecursiveMode, Watcher as _};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

const DEBOUNCE: Duration = Duration::from_millis(120);
/// Never let a steady stream of writes postpone updates for longer than this.
const MAX_DELAY: Duration = Duration::from_millis(750);
/// A malformed record is re-read before it is reported: it may be a write in progress.
const RETRY: Duration = Duration::from_millis(300);

enum Msg {
    Paths(Vec<PathBuf>),
    Rescan,
    Stop,
}

pub struct Watcher {
    tx: Sender<Msg>,
    pub updates: Receiver<Vec<Parsed>>,
    _inner: notify::RecommendedWatcher,
}

impl Watcher {
    /// `wake` is called whenever a batch is ready, e.g. to request a repaint.
    pub fn start(p: &Project, wake: impl Fn() + Send + 'static) -> Result<Watcher, String> {
        let (tx, rx) = mpsc::channel();
        let (out, updates) = mpsc::channel();
        let etx = tx.clone();
        let mut inner = notify::recommended_watcher(move |r: notify::Result<notify::Event>| {
            let _ = match r {
                Ok(e) if e.need_rescan() => etx.send(Msg::Rescan),
                Ok(e) if matches!(e.kind, notify::EventKind::Access(_)) => Ok(()),
                Ok(e) => etx.send(Msg::Paths(e.paths)),
                // The OS dropped events; compare everything.
                Err(_) => etx.send(Msg::Rescan),
            };
        })
        .map_err(|e| e.to_string())?;
        // Watch directories individually so that huge build trees (.lake, target) are not watched.
        inner.watch(&p.root, RecursiveMode::NonRecursive).map_err(|e| e.to_string())?;
        let mut dirs = BTreeSet::from([p.root.join(META)]);
        for r in index::source_roots(p) {
            let d = if r.is_empty() { Ok(p.root.clone()) } else { fsx::resolve(&p.root, &r) };
            let Ok(d) = d else { continue };
            if !r.is_empty() {
                let _ = inner.watch(&d, RecursiveMode::NonRecursive);
            }
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if e.file_type().is_ok_and(|t| t.is_dir()) && !index::skip_dir(&name) && name != META {
                    dirs.insert(e.path());
                }
            }
        }
        for d in dirs {
            if let Err(e) = inner.watch(&d, RecursiveMode::Recursive) {
                tracing::warn!("cannot watch {}: {e}", d.display());
            }
        }
        let w = Worker {
            key: lean::machine_key(),
            known: index::list_files(p).into_iter().collect(),
            p: p.clone(),
            dirty: BTreeSet::new(),
        };
        std::thread::Builder::new()
            .name("mathres-sync".into())
            .spawn(move || w.run(rx, out, wake))
            .map_err(|e| e.to_string())?;
        Ok(Watcher { tx, updates, _inner: inner })
    }

    /// Compare the whole project with the index again.
    pub fn rescan(&self) {
        let _ = self.tx.send(Msg::Rescan);
    }
}
impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
    }
}

struct Worker {
    p: Project,
    key: Vec<u8>,
    known: BTreeSet<String>,
    dirty: BTreeSet<String>,
}

impl Worker {
    fn note(&mut self, path: &Path) {
        let Some(rel) = fsx::rel(&self.p.root, path).filter(|r| !r.is_empty()) else { return };
        if rel.split('/').any(index::skip_dir) || rel.starts_with(".mathres/cache") || rel.starts_with(".mathres/trash") {
            return;
        }
        if path.is_dir() {
            // A directory appeared or was renamed: its files may get no events of their own.
            for e in walkdir::WalkDir::new(path).into_iter().flatten().filter(|e| e.file_type().is_file()) {
                self.dirty.extend(fsx::rel(&self.p.root, e.path()).filter(|r| classify(&self.p, r).is_some()));
            }
            return;
        }
        if !path.exists() {
            let prefix = format!("{rel}/");
            let gone = self.known.range(prefix.clone()..).take_while(|k| k.starts_with(&prefix)).cloned();
            self.dirty.extend(gone);
        }
        if classify(&self.p, &rel).is_some() {
            self.dirty.insert(rel);
        }
    }

    fn run(mut self, rx: Receiver<Msg>, out: Sender<Vec<Parsed>>, wake: impl Fn()) {
        let mut retry: BTreeMap<String, Instant> = BTreeMap::new();
        let (mut first, mut last, mut rescan) = (None::<Instant>, Instant::now(), false);
        loop {
            let idle = first.is_none() && retry.is_empty();
            match rx.recv_timeout(if idle { Duration::from_secs(3600) } else { Duration::from_millis(40) }) {
                Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(m) => {
                    match m {
                        Msg::Paths(v) => v.iter().for_each(|p| self.note(p)),
                        _ => rescan = true,
                    }
                    if rescan || !self.dirty.is_empty() {
                        first.get_or_insert_with(Instant::now);
                        last = Instant::now();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = Instant::now();
            let mut batch = vec![];
            if first.is_some_and(|f| last.elapsed() >= DEBOUNCE || f.elapsed() >= MAX_DELAY) {
                first = None;
                if std::mem::take(&mut rescan) {
                    self.dirty.extend(index::list_files(&self.p));
                    self.dirty.extend(self.known.iter().cloned());
                }
                for rel in std::mem::take(&mut self.dirty) {
                    let Some(f) = index::parse_file(&self.p, &self.key, &rel) else { continue };
                    if matches!(f.body, Body::Invalid { .. }) {
                        retry.insert(rel, now + RETRY);
                    } else {
                        retry.remove(&rel);
                        batch.push(f);
                    }
                }
            }
            let ready: Vec<String> = retry.iter().filter(|(_, t)| **t <= now).map(|(r, _)| r.clone()).collect();
            for rel in ready {
                retry.remove(&rel);
                batch.extend(index::parse_file(&self.p, &self.key, &rel));
            }
            if !batch.is_empty() {
                for f in &batch {
                    if matches!(f.body, Body::Deleted) {
                        self.known.remove(&f.rel);
                    } else {
                        self.known.insert(f.rel.clone());
                    }
                }
                if out.send(batch).is_err() {
                    return;
                }
                wake();
            }
        }
    }
}

/// Three-way merge of two record versions by top-level field. `Err` lists fields that both sides
/// changed differently and that a human must decide.
pub fn merge3(base: &Value, mine: &Value, theirs: &Value) -> Result<Value, Vec<String>> {
    let empty = Map::new();
    let obj = |v| Value::as_object(v).unwrap_or(&empty);
    let (b, m, t) = (obj(base), obj(mine), obj(theirs));
    let mut out = t.clone();
    let mut conflicts = vec![];
    let keys: BTreeSet<&String> = b.keys().chain(m.keys()).chain(t.keys()).collect();
    for k in keys.into_iter().filter(|k| *k != "modified") {
        let (bv, mv, tv) = (b.get(k), m.get(k), t.get(k));
        if mv == bv || mv == tv {
            continue;
        }
        if tv != bv {
            conflicts.push(k.clone());
            continue;
        }
        match mv {
            Some(v) => out.insert(k.clone(), v.clone()),
            None => out.shift_remove(k),
        };
    }
    if conflicts.is_empty() {
        Ok(Value::Object(out))
    } else {
        Err(conflicts)
    }
}
