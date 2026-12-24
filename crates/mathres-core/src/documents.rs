//! Project documents and diagrams: notes, papers and write-ups shown in the Documents view, and
//! figures shown in the Diagrams view.
//!
//! A document is a file in the project. It is listed when the project marks it (the manifest's
//! `documents` list, which people and agents edit), when a record links to it, or when it is any
//! other note in the source directories. Marking never copies or changes the file itself.

use crate::index::Index;
use crate::model::{DocKind, DocumentEntry, Record};
use crate::project::Project;
use crate::{fsx, Error, Result};
use std::collections::{BTreeMap, BTreeSet};

/// File types the Documents view lists.
pub const EXTENSIONS: [&str; 7] = ["md", "markdown", "txt", "tex", "rst", "pdf", "html"];

/// Image types the Diagrams view lists.
pub const IMAGE_EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"];

fn ext(rel: &str) -> String {
    let name = rel.rsplit('/').next().unwrap_or(rel).to_ascii_lowercase();
    name.rsplit_once('.').map(|(_, e)| e.to_string()).unwrap_or_default()
}
pub fn is_document(rel: &str) -> bool {
    EXTENSIONS.contains(&ext(rel).as_str())
}
pub fn is_image(rel: &str) -> bool {
    IMAGE_EXTENSIONS.contains(&ext(rel).as_str())
}
fn of_kind(rel: &str, kind: DocKind) -> bool {
    match kind {
        DocKind::Document => is_document(rel),
        DocKind::Diagram => is_image(rel),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// Marked as a document by the project.
    Marked,
    /// Linked from a record.
    Linked,
    /// Any other note in the source directories.
    Other,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub path: String,
    pub title: String,
    pub note: String,
    pub tags: Vec<String>,
    pub group: Group,
    /// Records that link to the file.
    pub linked_by: Vec<String>,
    pub exists: bool,
}

/// Files linked from a record, with the records linking each.
pub fn linked(ix: &Index) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut add = |path: &str, id: &str| {
        let path = path.split('#').next().unwrap_or(path).trim().trim_start_matches("./").replace('\\', "/");
        if (is_document(&path) || is_image(&path)) && !path.contains("://") {
            out.entry(path).or_default().insert(id.to_string());
        }
    };
    for r in ix.records() {
        match &**r {
            Record::Node(n) => {
                add(&n.proof_file, &n.id);
                n.sources.iter().for_each(|s| add(s, &n.id));
            }
            Record::Experiment(e) => e.sources.iter().chain(&e.outputs).for_each(|s| add(s, &e.id)),
            Record::Journal(j) => {
                // Markdown links: [text](path)
                for part in j.body.split("](").skip(1) {
                    if let Some(end) = part.find(')') {
                        add(&part[..end], &j.id);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Images embedded in Markdown notes as `![alt](path)`, with the notes embedding each.
/// Reads every note of up to 2 MB, so callers cache the result.
pub fn embedded(p: &Project, ix: &Index) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for rel in ix.sources.keys() {
        if !matches!(ext(rel).as_str(), "md" | "markdown") {
            continue;
        }
        for img in scanned(p, rel).map(|s| s.images).unwrap_or_default() {
            out.entry(img).or_default().insert(rel.clone());
        }
    }
    out
}

/// Project paths of the images a note embeds, for notes of up to 2 MB.
fn read_images(file: &std::path::Path, rel: &str, len: u64) -> Vec<String> {
    if !matches!(ext(rel).as_str(), "md" | "markdown") || len > 2 * 1024 * 1024 {
        return vec![];
    }
    let Ok(text) = fsx::read_text(file, 2 * 1024 * 1024) else { return vec![] };
    let dir = rel.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default();
    let mut out = vec![];
    for part in text.split("![").skip(1) {
        let Some(target) = part.split_once("](").and_then(|(_, t)| t.split(')').next()) else { continue };
        let target = target.split_whitespace().next().unwrap_or("");
        if is_image(target) && !target.contains("://") {
            let joined = if let Some(abs) = target.strip_prefix('/') { abs.to_string() } else { format!("{dir}{target}") };
            out.extend(normalize(&joined));
        }
    }
    out
}

fn normalize(rel: &str) -> Option<String> {
    let rel = rel.replace('\\', "/");
    let mut parts: Vec<&str> = vec![];
    for c in rel.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            c => parts.push(c),
        }
    }
    Some(parts.join("/"))
}

/// Per-file results kept between listings, keyed by path and checked against size and modification time,
/// so a listing after a change re-reads only the files that changed.
#[derive(Clone)]
struct Scanned {
    stamp: (u64, Option<std::time::SystemTime>),
    heading: Option<String>,
    images: Vec<String>,
}

fn scanned(p: &Project, rel: &str) -> Option<Scanned> {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<std::collections::HashMap<std::path::PathBuf, Scanned>>> = OnceLock::new();
    let file = fsx::resolve(&p.root, rel).ok()?;
    let meta = std::fs::metadata(&file).ok()?;
    let stamp = (meta.len(), meta.modified().ok());
    let cache = CACHE.get_or_init(Default::default);
    if let Some(s) = cache.lock().unwrap().get(&file).filter(|s| s.stamp == stamp) {
        return Some(s.clone());
    }
    let s = Scanned { stamp, heading: read_heading(&file), images: read_images(&file, rel, meta.len()) };
    let mut c = cache.lock().unwrap();
    if c.len() > 50_000 {
        c.clear();
    }
    c.insert(file, s.clone());
    Some(s)
}

fn heading(p: &Project, rel: &str) -> Option<String> {
    if !matches!(ext(rel).as_str(), "md" | "markdown") {
        return None;
    }
    scanned(p, rel)?.heading
}

/// First Markdown heading in the opening 8 KB of a file.
fn read_heading(file: &std::path::Path) -> Option<String> {
    use std::io::Read;
    let mut buf = vec![0; 8192];
    let mut f = std::fs::File::open(file).ok()?;
    let n = f.read(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf[..n]);
    text.lines().find_map(|l| l.strip_prefix("# ").map(|t| t.trim().to_string())).filter(|t| !t.is_empty())
}

/// Every document or diagram, marked ones first, then linked ones, then the rest; each group by title.
pub fn list(p: &Project, ix: &Index, kind: DocKind) -> Vec<Item> {
    let mut links = linked(ix);
    if kind == DocKind::Diagram {
        for (img, notes) in embedded(p, ix) {
            links.entry(img).or_default().extend(notes);
        }
    }
    let mut out: BTreeMap<String, Item> = BTreeMap::new();
    let file_name = |rel: &str| rel.rsplit('/').next().unwrap_or(rel).to_string();
    let exists = |rel: &str| fsx::resolve(&p.root, rel).is_ok_and(|f| f.is_file());
    for d in p.manifest.documents.iter().filter(|d| d.kind == kind) {
        let title = if d.title.trim().is_empty() { heading(p, &d.path).unwrap_or_else(|| file_name(&d.path)) } else { d.title.clone() };
        out.insert(
            d.path.clone(),
            Item {
                path: d.path.clone(),
                title,
                note: d.note.clone(),
                tags: d.tags.clone(),
                group: Group::Marked,
                linked_by: links.get(&d.path).map(|s| s.iter().cloned().collect()).unwrap_or_default(),
                exists: exists(&d.path),
            },
        );
    }
    let mut other = |path: &str, group: Group, linked_by: Vec<String>| {
        out.entry(path.to_string()).or_insert_with(|| Item {
            path: path.to_string(),
            title: heading(p, path).unwrap_or_else(|| file_name(path)),
            note: String::new(),
            tags: vec![],
            group,
            linked_by,
            exists: exists(path),
        });
    };
    for (path, ids) in links.iter().filter(|(p, _)| of_kind(p, kind)) {
        other(path, Group::Linked, ids.iter().cloned().collect());
    }
    for path in ix.sources.keys().chain(ix.docs.keys()) {
        if of_kind(path, kind) && !path.starts_with(".mathres/") {
            other(path, Group::Other, vec![]);
        }
    }
    let mut v: Vec<Item> = out.into_values().collect();
    v.sort_by(|a, b| (a.group, a.title.to_lowercase()).cmp(&(b.group, b.title.to_lowercase())));
    v
}

/// Normalize a path given by a person or agent to a project-relative path of an existing file.
pub fn project_path(p: &Project, path: &str) -> Result<String> {
    let given = std::path::Path::new(path);
    let rel = if given.is_absolute() {
        fsx::rel(&p.root, given).ok_or_else(|| Error::Invalid(format!("{path} is outside the project folder")))?
    } else {
        path.replace('\\', "/").trim_start_matches("./").to_string()
    };
    let file = fsx::resolve(&p.root, &rel)?;
    if !file.is_file() {
        return Err(Error::Invalid(format!("{rel} is not a file in the project")));
    }
    Ok(rel)
}

/// Mark files as documents or diagrams. A file marked before is updated: its kind changes, and a
/// non-empty title, note or tag list replaces the old one. Returns the paths added or changed.
pub fn mark(p: &mut Project, paths: &[String], kind: DocKind, title: &str, note: &str, tags: &[String]) -> Result<Vec<String>> {
    let mut m = p.manifest.clone();
    let mut added = vec![];
    for path in paths {
        let rel = project_path(p, path)?;
        if kind == DocKind::Diagram && !is_image(&rel) {
            return Err(Error::Invalid(format!("{rel} is not an image; diagrams must be one of: {}", IMAGE_EXTENSIONS.join(", "))));
        }
        if added.contains(&rel) {
            continue;
        }
        let title = if paths.len() == 1 { title } else { "" };
        match m.documents.iter_mut().find(|d| d.path == rel) {
            Some(d) => {
                let before = d.clone();
                d.kind = kind;
                if !title.is_empty() {
                    d.title = title.into();
                }
                if !note.is_empty() {
                    d.note = note.into();
                }
                if !tags.is_empty() {
                    d.tags = tags.to_vec();
                }
                if *d == before {
                    continue;
                }
            }
            None => m.documents.push(DocumentEntry { path: rel.clone(), title: title.into(), note: note.into(), kind, tags: tags.to_vec() }),
        }
        added.push(rel);
    }
    if !added.is_empty() {
        p.save_manifest(m)?;
    }
    Ok(added)
}

/// Remove the document or diagram mark. The file is not touched. Returns whether it was marked.
pub fn unmark(p: &mut Project, path: &str) -> Result<bool> {
    let rel = path.replace('\\', "/").trim_start_matches("./").to_string();
    let mut m = p.manifest.clone();
    let before = m.documents.len();
    m.documents.retain(|d| d.path != rel);
    if m.documents.len() == before {
        return Ok(false);
    }
    p.save_manifest(m)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_documents_and_diagrams_without_touching_files() {
        let dir = tempfile::tempdir().unwrap();
        let (mut p, _) = Project::init(dir.path(), "T", "").unwrap();
        std::fs::create_dir_all(dir.path().join("docs/img")).unwrap();
        std::fs::write(dir.path().join("docs/a.md"), "# Alpha note\n\n![fig](img/f.svg)\n").unwrap();
        std::fs::write(dir.path().join("docs/img/f.svg"), "<svg/>").unwrap();
        assert_eq!(mark(&mut p, &["docs/a.md".into()], DocKind::Document, "", "start here", &[]).unwrap(), ["docs/a.md"]);
        assert!(mark(&mut p, &["docs/a.md".into()], DocKind::Diagram, "", "", &[]).is_err(), "not an image");
        assert!(mark(&mut p, &["../outside.md".into()], DocKind::Document, "", "", &[]).is_err());
        mark(&mut p, &["docs/img/f.svg".into()], DocKind::Diagram, "Figure", "", &["corridor".into()]).unwrap();
        let ix = crate::index::Index::load(&p);
        let docs = list(&p, &ix, DocKind::Document);
        assert_eq!((docs[0].title.as_str(), docs[0].group), ("Alpha note", Group::Marked));
        let diagrams = list(&p, &ix, DocKind::Diagram);
        assert_eq!(diagrams.len(), 1);
        assert_eq!((diagrams[0].title.as_str(), diagrams[0].tags.as_slice()), ("Figure", ["corridor".to_string()].as_slice()));
        assert!(embedded(&p, &ix).get("docs/img/f.svg").is_some_and(|s| s.contains("docs/a.md")));
        assert!(unmark(&mut p, "docs/a.md").unwrap());
        assert!(dir.path().join("docs/a.md").is_file());
    }
}
