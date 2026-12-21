use crate::{fsx, Error, Expect, Index, Project, Record, RecordKind};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct FieldChange {
    pub name: String,
    pub local: Option<Value>,
    pub incoming: Option<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    IncomingOnly,
    LocalOnly,
    Changed,
}

impl Presence {
    pub fn label(self) -> &'static str {
        match self {
            Self::IncomingOnly => "Incoming only",
            Self::LocalOnly => "Local only",
            Self::Changed => "Changed",
        }
    }
}

#[derive(Clone, Debug)]
pub struct RecordChange {
    pub id: String,
    pub title: String,
    pub presence: Presence,
    pub fields: Vec<FieldChange>,
    pub proof_changed: bool,
    pub files: Vec<FileChange>,
    local_hash: Option<String>,
    incoming_hash: Option<String>,
    local_proof: Option<String>,
    incoming_proof: Option<String>,
}

#[derive(Clone, Debug)]
pub struct FileChange {
    pub path: String,
    local_hash: Option<String>,
    incoming_hash: Option<String>,
}

impl FileChange {
    pub fn needs_choice(&self) -> bool {
        self.local_hash.is_some() && self.incoming_hash.is_some()
    }

    pub fn label(&self) -> &'static str {
        match (&self.local_hash, &self.incoming_hash) {
            (_, None) => "Missing from bundle",
            (None, Some(_)) => "Will be added",
            _ => "Local and incoming versions differ",
        }
    }
}

#[derive(Debug)]
pub struct Review {
    pub title: String,
    pub changes: Vec<RecordChange>,
    pub issues: Vec<String>,
}

pub fn compare_path(local: &Project, path: &Path) -> fsx::Result<Review> {
    with_project(path, |incoming| Ok(compare(local, incoming)))
}

fn with_project<T>(path: &Path, operation: impl FnOnce(&Project) -> fsx::Result<T>) -> fsx::Result<T> {
    let archive = if path.is_file() && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
        Some(crate::bundle_zip::unpack(path)?)
    } else {
        None
    };
    let project = Project::open(archive.as_ref().map_or(path, tempfile::TempDir::path))?;
    operation(&project)
}

fn proof_hash(project: &Project, index: &Index, id: &str) -> Option<String> {
    index
        .node(id)
        .and_then(|node| index.proof_path(node))
        .and_then(|path| fsx::resolve(&project.root, &path).ok())
        .and_then(|path| if path.is_file() { fsx::hash_file(&path) } else { None })
}

fn linked_files(record: &Record, index: &Index) -> BTreeSet<String> {
    let mut paths = Vec::new();
    match record {
        Record::Node(node) => {
            paths.extend(crate::reproduction::recipe(&node.extra).inputs);
            paths.extend(node.sources.iter().cloned());
            paths.extend(node.lean.iter().filter_map(|link| {
                link.file().map(str::to_owned).or_else(|| index.locate(link.decl()).map(|(path, _)| path))
            }));
        }
        Record::Experiment(experiment) => {
            paths.extend(crate::reproduction::recipe(&experiment.extra).inputs);
            paths.extend(experiment.sources.iter().chain(&experiment.outputs).cloned());
        }
        Record::Reference(reference) => paths.push(reference.file.clone()),
        Record::Task(task) => {
            if let Some(anchor) = crate::passage::Passage::from_task(task) {
                paths.push(anchor.path);
            }
        }
        _ => {}
    }
    paths
        .into_iter()
        .filter(|path| !path.trim().is_empty() && !path.contains("://"))
        .map(|path| crate::validate::split_source(path.trim()).0.trim_start_matches("./").to_owned())
        .collect()
}

fn resource(project: &Project, rel: &str) -> fsx::Result<std::path::PathBuf> {
    let mesh = rel.split('/').map(str::to_ascii_lowercase).collect::<Vec<_>>();
    if mesh.iter().any(|part| matches!(part.as_str(), ".git" | ".agents" | ".codex" | ".aws" | ".ssh"))
        || rel.to_ascii_lowercase() == project.manifest_file.to_ascii_lowercase()
        || (mesh.first().is_some_and(|part| part == ".mathres")
            && !mesh.get(1).is_some_and(|part| matches!(part.as_str(), "attachments" | "proofs")))
    {
        return Err(Error::UnsafePath(rel.into()));
    }
    fsx::resolve(&project.root, rel)
}

fn file_hash(project: &Project, rel: &str) -> Option<String> {
    resource(project, rel).ok().filter(|path| path.is_file()).and_then(|path| fsx::hash_file(&path))
}

/// Apply one reviewed record. Check both snapshots again and use the ordinary
/// conflict-checked record writer. Incoming proof text gets its own file.
pub fn apply_path(local: &Project, path: &Path, reviewed: &RecordChange) -> fsx::Result<()> {
    apply_with_files(local, path, reviewed, &BTreeSet::new())
}

pub fn apply_with_files(
    local: &Project,
    path: &Path,
    reviewed: &RecordChange,
    replace: &BTreeSet<String>,
) -> fsx::Result<()> {
    with_project(path, |incoming| {
        let left = Index::load(local);
        let right = Index::load(incoming);
        let id = &reviewed.id;
        let stale = || Error::Conflict(format!("review for {id}; compare again before applying"));
        let existing = left.entry(id);
        let incoming_entry = right.entry(id).ok_or_else(stale)?;
        let incoming_record = incoming_entry.record.as_deref().ok_or_else(stale)?;
        if left.duplicates().chain(right.duplicates()).any(|(duplicate, _)| duplicate == id)
            || existing.map(|entry| &entry.hash) != reviewed.local_hash.as_ref()
            || Some(&incoming_entry.hash) != reviewed.incoming_hash.as_ref()
            || proof_hash(local, &left, id) != reviewed.local_proof
            || proof_hash(incoming, &right, id) != reviewed.incoming_proof
        {
            return Err(stale());
        }
        if incoming_record.kind() == RecordKind::Evidence
            || existing.is_some_and(|entry| entry.kind != incoming_record.kind() || entry.error.is_some())
        {
            return Err(Error::Invalid(format!("{id} has conflicting record kinds or an invalid local record.")));
        }
        let missing = incoming_record
            .refs()
            .into_iter()
            .filter(|(target, _)| target != id && left.get(target).is_none())
            .map(|(target, _)| target)
            .collect::<BTreeSet<_>>();
        if !missing.is_empty() {
            return Err(Error::Invalid(format!(
                "Apply the referenced records first: {}",
                missing.into_iter().collect::<Vec<_>>().join(", ")
            )));
        }
        // Check every resource before writing any of them. Already-copied matching
        // content makes a retry safe if an earlier attempt stopped partway through.
        let mut copies = Vec::new();
        for rel in linked_files(incoming_record, &right) {
            let source = resource(incoming, &rel)?;
            let dest = resource(local, &rel)?;
            let here = file_hash(local, &rel);
            let there = file_hash(incoming, &rel);
            let file = reviewed.files.iter().find(|file| file.path == rel);
            if file.is_some_and(|file| there != file.incoming_hash) || file.is_none() && here != there {
                return Err(stale());
            }
            if here == there && here.is_some() {
                continue;
            }
            let Some(want) = there else {
                if here.is_some() {
                    continue;
                }
                return Err(Error::Invalid(format!("Linked file is missing: {rel}")));
            };
            if file.is_none_or(|file| here != file.local_hash) {
                return Err(stale());
            }
            if here.is_some() && !replace.contains(&rel) {
                return Err(Error::Invalid(format!("Review {rel} and choose whether to replace the local file.")));
            }
            let expect = here.map_or(Expect::New, Expect::Hash);
            copies.push((source, dest, expect, want));
        }
        let mut record = incoming_record.clone();
        if let Record::Node(node) = &mut record {
            if let Some(source) = right.proof_path(node) {
                let proof = fsx::read_text(&fsx::resolve(&incoming.root, &source)?, fsx::MAX_TEXT_BYTES)?;
                let hash = fsx::hash(proof.as_bytes());
                if Some(&hash) != reviewed.incoming_proof.as_ref() {
                    return Err(stale());
                }
                let dest = format!(".mathres/proofs/imported/{id}-{hash}.md");
                match local.save_text(&dest, &proof, &Expect::New) {
                    Ok(_) => {}
                    Err(Error::Conflict(_))
                        if fsx::hash_file(&fsx::resolve(&local.root, &dest)?).as_ref() == Some(&hash) => {}
                    Err(error) => return Err(error),
                }
                node.proof_file = dest;
            } else if fsx::resolve(&local.root, &Project::proof_rel(id))?.is_file() {
                return Err(Error::Invalid(format!("{id} has a local default proof file. Resolve that attachment before applying an incoming record without an attached proof.")));
            }
        }
        for (source, dest, expect, want) in copies {
            let bytes = std::fs::read(&source).map_err(fsx::io(&source))?;
            if fsx::hash(&bytes) != want {
                return Err(stale());
            }
            fsx::atomic_write(&dest, &bytes, &expect, Some(&local.backups()))?;
        }
        let expect = existing.map_or(Expect::New, |entry| Expect::Hash(entry.hash.clone()));
        local.save_record(&record, existing.map(|entry| entry.rel.as_str()), &expect)?;
        Ok(())
    })
}

pub fn compare(local: &Project, incoming: &Project) -> Review {
    let left_index = Index::load(local);
    let right_index = Index::load(incoming);
    let mut issues = Vec::new();
    for (label, index) in [("Local", &left_index), ("Incoming", &right_index)] {
        issues.extend(
            index
                .invalid_files()
                .map(|entry| format!("{label} {}: {}", entry.rel, entry.error.as_deref().unwrap_or("invalid record"))),
        );
        issues.extend(index.duplicates().map(|(id, _)| format!("{label}: duplicate record ID {id}")));
    }
    let ids: BTreeSet<_> = left_index
        .entries()
        .chain(right_index.entries())
        .filter_map(|entry| entry.record.as_ref())
        .filter(|record| record.kind() != RecordKind::Evidence)
        .map(|record| record.id())
        .collect();
    let mut changes = Vec::new();
    for id in ids {
        let left = left_index.get(id);
        let right = right_index.get(id);
        let record = right.or(left).expect("ID came from a valid record");
        let left_fields = left.map(|record| record.to_value());
        let right_fields = right.map(|record| record.to_value());
        let a = left_fields.as_ref().and_then(Value::as_object);
        let b = right_fields.as_ref().and_then(Value::as_object);
        let names: BTreeSet<_> = a
            .into_iter()
            .flat_map(|object| object.keys())
            .chain(b.into_iter().flat_map(|object| object.keys()))
            .collect();
        let fields: Vec<_> = names
            .into_iter()
            .filter_map(|name| {
                let local = a.and_then(|object| object.get(name));
                let incoming = b.and_then(|object| object.get(name));
                (local != incoming).then(|| FieldChange {
                    name: name.clone(),
                    local: local.cloned(),
                    incoming: incoming.cloned(),
                })
            })
            .collect();
        let local_proof = proof_hash(local, &left_index, id);
        let incoming_proof = proof_hash(incoming, &right_index, id);
        let proof_changed = local_proof != incoming_proof;
        let files: Vec<_> = right
            .map(|record| linked_files(record, &right_index))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|path| {
                let local_hash = file_hash(local, &path);
                let incoming_hash = file_hash(incoming, &path);
                (local_hash != incoming_hash || incoming_hash.is_none()).then_some(FileChange {
                    path,
                    local_hash,
                    incoming_hash,
                })
            })
            .collect();
        let presence = match (left, right) {
            (None, Some(_)) => Presence::IncomingOnly,
            (Some(_), None) => Presence::LocalOnly,
            _ if !fields.is_empty() || proof_changed || !files.is_empty() => Presence::Changed,
            _ => continue,
        };
        changes.push(RecordChange {
            id: id.into(),
            title: record.title(),
            presence,
            fields,
            proof_changed,
            files,
            local_proof,
            incoming_proof,
            local_hash: left_index.entry(id).map(|entry| entry.hash.clone()),
            incoming_hash: right_index.entry(id).map(|entry| entry.hash.clone()),
        });
    }
    Review { title: incoming.manifest.title.clone(), changes, issues }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Expect, Node, NodeType, Record};

    #[test]
    fn linked_resources_require_explicit_replacement_and_are_checked_again() {
        let root = tempfile::tempdir().unwrap();
        let (local, _) = Project::init(&root.path().join("local"), "Local", "").unwrap();
        let (incoming, _) = Project::init(&root.path().join("incoming"), "Incoming", "").unwrap();
        let node = Node {
            id: "lem-input".into(),
            kind: NodeType::Lemma,
            title: "Input lemma".into(),
            sources: vec!["scripts/run.py:3".into(), "data/input.csv".into()],
            ..Default::default()
        };
        incoming.save_record(&Record::Node(node), None, &Expect::New).unwrap();
        incoming.save_text("scripts/run.py", "incoming", &Expect::New).unwrap();
        incoming.save_text("data/input.csv", "sample", &Expect::New).unwrap();
        local.save_text("scripts/run.py", "local", &Expect::New).unwrap();
        let reviewed = compare(&local, &incoming);
        let change = &reviewed.changes[0];
        assert_eq!(change.files.len(), 2);
        assert!(apply_path(&local, &incoming.root, change).is_err());
        assert!(!local.root.join("data/input.csv").exists());
        let replace = BTreeSet::from(["scripts/run.py".into()]);
        incoming.save_text("scripts/run.py", "edited", &Expect::Any).unwrap();
        assert!(matches!(apply_with_files(&local, &incoming.root, change, &replace), Err(Error::Conflict(_))));
        let fresh = compare(&local, &incoming);
        apply_with_files(&local, &incoming.root, &fresh.changes[0], &replace).unwrap();
        assert_eq!(std::fs::read_to_string(local.root.join("scripts/run.py")).unwrap(), "edited");
        assert_eq!(std::fs::read_to_string(local.root.join("data/input.csv")).unwrap(), "sample");
    }

    #[test]
    fn review_distinguishes_statement_and_proof_changes_without_writing() {
        let root = tempfile::tempdir().unwrap();
        let (local, _) = Project::init(&root.path().join("local"), "Local", "").unwrap();
        let (incoming, _) = Project::init(&root.path().join("incoming"), "Incoming", "").unwrap();
        for (project, statement, proof) in [(&local, "Old claim", "Old proof"), (&incoming, "New claim", "New proof")] {
            let node = Node {
                id: "lem-a".into(),
                kind: NodeType::Lemma,
                title: "A lemma".into(),
                statement: statement.into(),
                ..Default::default()
            };
            project.save_record(&Record::Node(node), None, &Expect::New).unwrap();
            project.save_text(&Project::proof_rel("lem-a"), proof, &Expect::New).unwrap();
        }
        let review = compare(&local, &incoming);
        let change = &review.changes[0];
        assert_eq!(change.presence, Presence::Changed);
        assert!(change.proof_changed);
        let statement = change.fields.iter().find(|field| field.name == "statement").unwrap();
        assert_eq!(statement.local, Some(serde_json::json!("Old claim")));
        assert_eq!(statement.incoming, Some(serde_json::json!("New claim")));
        assert_eq!(Index::load(&local).node("lem-a").unwrap().statement, "Old claim");
        let archive = root.path().join("incoming.zip");
        crate::bundle_zip::write(&incoming.root, &archive).unwrap();
        let zipped = compare_path(&local, &archive).unwrap();
        assert_eq!(zipped.changes.len(), 1);
        assert!(zipped.changes[0].proof_changed);
        let local_path = local.root.join(Project::proof_rel("lem-a"));
        std::fs::write(&local_path, "Changed after review").unwrap();
        assert!(matches!(apply_path(&local, &archive, change), Err(Error::Conflict(_))));
        let fresh = compare_path(&local, &archive).unwrap();
        apply_path(&local, &archive, &fresh.changes[0]).unwrap();
        let ix = Index::load(&local);
        let node = ix.node("lem-a").unwrap();
        assert_eq!(node.statement, "New claim");
        assert_eq!(ix.proof_text(&local, node).as_deref(), Some("New proof"));
        assert_eq!(std::fs::read_to_string(local_path).unwrap(), "Changed after review");
    }
}
