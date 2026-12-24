//! Project lifecycle: create, open, migrate, and the single write path for every record.

use crate::fsx::{self, atomic_write, io, Error, Expect, Result};
use crate::model::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

pub const MANIFEST: &str = "project.mathres";
pub const META: &str = ".mathres";
pub const SUBDIRS: &[&str] = &[
    "nodes", "proofs", "edges", "tasks", "verification", "experiments", "references", "journal", "layouts", "attachments", "runs",
];
const AGENT_BEGIN: &str = "<!-- mathres:begin -->";
const AGENT_END: &str = "<!-- mathres:end -->";

#[derive(Clone, Debug)]
pub struct Project {
    pub root: PathBuf,
    /// Manifest file name relative to the root.
    pub manifest_file: String,
    pub manifest: Manifest,
    pub manifest_hash: String,
}

/// What happened to the repository's AGENTS.md during `init`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AgentsFile {
    Created,
    /// One already existed and was left alone; offer `install_agents_section`.
    LeftUntouched,
}

/// Locate the manifest for a path that is either a project directory or the manifest itself.
pub fn find_manifest(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return (path.extension().is_some_and(|e| e == "mathres")).then(|| path.to_path_buf());
    }
    let std = path.join(MANIFEST);
    if std.is_file() {
        return Some(std);
    }
    let mut found: Vec<_> = fs::read_dir(path)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "mathres"))
        .collect();
    found.sort();
    found.into_iter().next()
}

/// Walk up from `start` to the enclosing project, like git does.
pub fn discover(start: &Path) -> Option<PathBuf> {
    let start = std::path::absolute(start).ok()?;
    start.ancestors().find_map(find_manifest)
}

impl Project {
    /// Initialize metadata in `root`. Never modifies files that already exist.
    pub fn init(root: &Path, title: &str, description: &str) -> Result<(Project, AgentsFile)> {
        fs::create_dir_all(root).map_err(io(root))?;
        if let Some(m) = find_manifest(root) {
            return Err(Error::Invalid(format!("{} is already a MathResearch project", m.display())));
        }
        for d in SUBDIRS {
            let p = root.join(META).join(d);
            fs::create_dir_all(&p).map_err(io(&p))?;
        }
        let lean = ["lakefile.toml", "lakefile.lean", "lean-toolchain"]
            .iter()
            .any(|f| root.join(f).is_file())
            .then(|| LeanConfig { workspace: ".".into(), ..Default::default() });
        let manifest = Manifest {
            schema_version: SCHEMA_VERSION,
            project_id: uuid::Uuid::new_v4().to_string(),
            title: title.trim().to_string(),
            description: description.trim().to_string(),
            objectives: vec![],
            source_dirs: vec![".".into()],
            lean,
            preferences: Preferences::default(),
            documents: vec![],
            extra: Default::default(),
        };
        let text = pretty(&manifest);
        atomic_write(&root.join(MANIFEST), text.as_bytes(), &Expect::New, None)?;
        let put = |rel: &str, text: &str| match atomic_write(&root.join(rel), text.as_bytes(), &Expect::New, None) {
            Ok(_) => Ok(true),
            Err(Error::Conflict(_)) => Ok(false),
            Err(e) => Err(e),
        };
        put(".mathres/.gitignore", "cache/\ntrash/\n.tmp-*\n")?;
        put(".mathres/AGENT_PROTOCOL.md", &protocol_text())?;
        let agents = if put("AGENTS.md", &format!("# Agent instructions\n\n{}", agents_section()))? {
            AgentsFile::Created
        } else {
            AgentsFile::LeftUntouched
        };
        Ok((Project::open(root)?, agents))
    }

    /// Open a directory or manifest. Runs no migration and writes nothing.
    pub fn open(path: &Path) -> Result<Project> {
        let path = std::path::absolute(path).map_err(io(path))?;
        let file = find_manifest(&path)
            .ok_or_else(|| Error::Invalid(format!("no .mathres manifest found in {}", path.display())))?;
        let root = file.parent().unwrap_or(Path::new(".")).to_path_buf();
        let text = fsx::read_text(&file, fsx::MAX_RECORD_BYTES)?;
        let manifest = parse_manifest(&text)?;
        Ok(Project {
            root,
            manifest_file: file.file_name().unwrap_or_default().to_string_lossy().into(),
            manifest,
            manifest_hash: fsx::hash(text.as_bytes()),
        })
    }

    pub fn needs_migration(&self) -> bool {
        self.manifest.schema_version < SCHEMA_VERSION
    }

    pub fn meta(&self) -> PathBuf {
        self.root.join(META)
    }
    pub fn backups(&self) -> PathBuf {
        self.meta().join("cache").join("backups")
    }

    pub fn save_manifest(&mut self, m: Manifest) -> Result<()> {
        let path = self.root.join(&self.manifest_file);
        let expect = Expect::Hash(self.manifest_hash.clone());
        self.manifest_hash = atomic_write(&path, pretty(&m).as_bytes(), &expect, Some(&self.backups()))?;
        self.manifest = m;
        Ok(())
    }

    pub fn record_rel(kind: RecordKind, id: &str) -> String {
        format!("{META}/{}/{id}.json", kind.dir())
    }
    pub fn proof_rel(id: &str) -> String {
        format!("{META}/proofs/{id}.md")
    }

    /// Validate and write a record. `rel` keeps the record in the file it was loaded from.
    /// Returns (relative path, new hash).
    pub fn save_record(&self, rec: &Record, rel: Option<&str>, expect: &Expect) -> Result<(String, String)> {
        // Round-trip so that nothing can be written which could not be read back.
        let text = rec.to_json();
        Record::parse(rec.kind(), &text).map_err(Error::Invalid)?;
        let rel = rel.map(str::to_string).unwrap_or_else(|| Self::record_rel(rec.kind(), rec.id()));
        if !rel.starts_with(&format!("{META}/{}/", rec.kind().dir())) {
            return Err(Error::UnsafePath(rel));
        }
        let path = fsx::resolve(&self.root, &rel)?;
        let h = atomic_write(&path, text.as_bytes(), expect, Some(&self.backups()))?;
        Ok((rel, h))
    }

    /// Save a user-edited text file (proof document or a source the user explicitly edited).
    pub fn save_text(&self, rel: &str, text: &str, expect: &Expect) -> Result<String> {
        let path = fsx::resolve(&self.root, rel)?;
        atomic_write(&path, text.as_bytes(), expect, Some(&self.backups()))
    }

    /// Records are never unlinked: deletion moves the file to `.mathres/trash/`.
    pub fn trash(&self, rel: &str, expect: &Expect) -> Result<PathBuf> {
        let path = fsx::resolve(&self.root, rel)?;
        if !rel.starts_with(&format!("{META}/")) {
            return Err(Error::UnsafePath(rel.into()));
        }
        if let Expect::Hash(h) = expect {
            if fsx::hash_file(&path).as_ref() != Some(h) {
                return Err(Error::Conflict(rel.into()));
            }
        }
        let dir = fsx::resolve(&self.root, &format!("{META}/trash"))?;
        fs::create_dir_all(&dir).map_err(io(&dir))?;
        let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S");
        let name = rel.trim_start_matches(".mathres/").replace('/', "__");
        let to = dir.join(format!("{stamp}-{}-{name}", crate::ids::short()));
        fs::rename(&path, &to).map_err(io(&path))?;
        Ok(to)
    }

    /// Add or refresh the delimited MathRES section of AGENTS.md. Call only with user consent.
    /// Text outside the markers is preserved byte for byte.
    /// Install or refresh the MathLedger section of `AGENTS.md`, and refresh `.mathres/AGENT_PROTOCOL.md`
    /// while it is unedited. Returns what happened to the protocol file.
    pub fn install_agents_section(&self) -> Result<ProtocolRefresh> {
        self.install_agents_md()?;
        self.refresh_protocol()
    }

    /// Write the current protocol unless someone edited the file. The file records the hash of the text
    /// written, so an edit is recognised. A file from before that record existed is replaced, and the old
    /// version is kept in the project's backups.
    pub fn refresh_protocol(&self) -> Result<ProtocolRefresh> {
        let path = self.meta().join("AGENT_PROTOCOL.md");
        let want = protocol_text();
        let old = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                atomic_write(&path, want.as_bytes(), &Expect::New, None)?;
                return Ok(ProtocolRefresh::Updated);
            }
            Err(e) => return Err(io(&path)(e)),
        };
        let text = String::from_utf8_lossy(&old);
        if text == want {
            return Ok(ProtocolRefresh::Unchanged);
        }
        if let Some((recorded, body)) = split_protocol(&text) {
            if fsx::hash(body.as_bytes()) != recorded {
                return Ok(ProtocolRefresh::KeptEdited);
            }
        }
        atomic_write(&path, want.as_bytes(), &Expect::Hash(fsx::hash(&old)), Some(&self.backups()))?;
        Ok(ProtocolRefresh::Updated)
    }

    fn install_agents_md(&self) -> Result<()> {
        let path = self.root.join("AGENTS.md");
        let (old, expect) = match fs::read(&path) {
            Ok(b) => {
                let h = fsx::hash(&b);
                (String::from_utf8(b).map_err(|_| Error::Invalid("AGENTS.md is not UTF-8".into()))?, Expect::Hash(h))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (String::new(), Expect::New),
            Err(error) => return Err(io(&path)(error)),
        };
        let new = match (old.find(AGENT_BEGIN), old.find(AGENT_END)) {
            (Some(a), Some(b)) if a < b => {
                format!("{}{}{}", &old[..a], agents_section().trim_end(), &old[b + AGENT_END.len()..])
            }
            (None, None) if matches!(expect, Expect::New) => format!("# Agent instructions\n\n{}", agents_section()),
            (None, None) => {
                let separator = if old.is_empty() || old.ends_with("\n\n") || old.ends_with("\n\r\n") {
                    ""
                } else if old.ends_with('\n') {
                    "\n"
                } else {
                    "\n\n"
                };
                format!("{old}{separator}{}", agents_section())
            }
            _ => return Err(Error::Invalid("AGENTS.md contains an incomplete MathLedger section.".into())),
        };
        if old == new {
            return Ok(());
        }
        atomic_write(&path, new.as_bytes(), &expect, Some(&self.backups()))?;
        Ok(())
    }

    /// Upgrade an older project in place. Originals are kept in `.mathres/cache/migration-v*/`.
    /// The manifest version is bumped last, so an interrupted run can simply be repeated.
    pub fn migrate(&mut self) -> Result<usize> {
        let from = self.manifest.schema_version;
        if from >= SCHEMA_VERSION {
            return Ok(0);
        }
        let keep = self.meta().join("cache").join(format!("migration-v{from}"));
        let mut changed = 0;
        for d in SUBDIRS {
            let p = self.meta().join(d);
            fs::create_dir_all(&p).map_err(io(&p))?;
        }
        for &kind in RecordKind::ALL {
            let dir = self.meta().join(kind.dir());
            for e in walkdir::WalkDir::new(&dir).into_iter().flatten() {
                let p = e.path();
                if !e.file_type().is_file() || p.extension().is_none_or(|x| x != "json") {
                    continue;
                }
                let text = fsx::read_text(p, fsx::MAX_RECORD_BYTES)?;
                // Malformed files are left for the user to repair; validation will report them.
                let Ok(mut v) = serde_json::from_str::<Value>(&text) else { continue };
                let before = v.clone();
                for ver in from..SCHEMA_VERSION {
                    migrate_step(ver, kind, &mut v);
                }
                if v != before {
                    let rel = p.strip_prefix(self.meta()).unwrap_or(p);
                    let copy = keep.join(rel);
                    if !copy.exists() {
                        fs::create_dir_all(copy.parent().unwrap_or(&keep)).map_err(io(&copy))?;
                        fs::write(&copy, &text).map_err(io(&copy))?;
                    }
                    let new = serde_json::to_string_pretty(&v).unwrap_or_default() + "\n";
                    atomic_write(p, new.as_bytes(), &Expect::Hash(fsx::hash(text.as_bytes())), None)?;
                    changed += 1;
                }
            }
        }
        let mut m = self.manifest.clone();
        m.schema_version = SCHEMA_VERSION;
        self.save_manifest(m)?;
        Ok(changed)
    }
}

/// Version 0 is the pre-release draft layout: `kind`/`status`/`dependencies` on nodes and
/// `type` on edges. Each arm upgrades exactly one version.
fn migrate_step(from: u32, kind: RecordKind, v: &mut Value) {
    let Some(o) = v.as_object_mut() else { return };
    let mut rename = |a: &str, b: &str| {
        if !o.contains_key(b) {
            if let Some(x) = o.shift_remove(a) {
                o.insert(b.into(), x);
            }
        }
    };
    if from == 0 {
        match kind {
            RecordKind::Node => {
                rename("kind", "type");
                rename("status", "math_status");
                rename("dependencies", "depends_on");
            }
            RecordKind::Edge => {
                rename("type", "kind");
                rename("source", "from");
                rename("target", "to");
            }
            _ => {}
        }
    }
}

pub fn parse_manifest(text: &str) -> Result<Manifest> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| Error::Invalid(format!("manifest is not valid JSON: {e}")))?;
    let found = v.get("schema_version").and_then(Value::as_u64).unwrap_or(0) as u32;
    if found > SCHEMA_VERSION {
        return Err(Error::NewerSchema { found, supported: SCHEMA_VERSION });
    }
    serde_json::from_value(v).map_err(|e| Error::Invalid(format!("manifest: {e}")))
}

fn pretty(m: &Manifest) -> String {
    serde_json::to_string_pretty(m).expect("manifest serializes") + "\n"
}

/// What `install_agents_section` did with `.mathres/AGENT_PROTOCOL.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtocolRefresh {
    Unchanged,
    Updated,
    /// Someone edited it, so it was left alone.
    KeptEdited,
}

const PROTOCOL_MARK: &str = "<!-- Written by MathLedger; `mathres agents` refreshes it while unedited. sha256:";

/// The protocol as written to projects: a first line recording the hash of the rest.
pub fn protocol_text() -> String {
    let body = crate::AGENT_PROTOCOL;
    format!("{PROTOCOL_MARK}{} -->\n{body}", fsx::hash(body.as_bytes()))
}

/// The recorded hash and the text after the first line, if the file has the record.
fn split_protocol(text: &str) -> Option<(&str, &str)> {
    let (first, body) = text.split_once('\n')?;
    let hash = first.strip_prefix(PROTOCOL_MARK)?.strip_suffix(" -->")?.trim_end_matches('\r');
    Some((hash, body))
}

pub fn agents_section() -> String {
    format!("{AGENT_BEGIN}\n{}\n{AGENT_END}\n", crate::AGENTS_SNIPPET.trim())
}

/// Recent projects, stored per user.
pub fn recent() -> Vec<PathBuf> {
    fs::read(fsx::config_dir().join("recent.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<PathBuf>>(&b).ok())
        .unwrap_or_default()
}
pub fn remember(root: &Path) {
    let mut r = recent();
    r.retain(|p| p != root);
    r.insert(0, root.to_path_buf());
    r.truncate(12);
    let b = serde_json::to_vec_pretty(&r).unwrap_or_default();
    if let Err(e) = atomic_write(&fsx::config_dir().join("recent.json"), &b, &Expect::Any, None) {
        tracing::warn!("could not store recent projects: {e}");
    }
    let mut info = recent_info();
    info.entry(key(root)).or_default().opened = fsx::now();
    save_recent_info(&info);
}

/// Per-user display details of a recent project, kept outside the project so opening never writes to it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RecentInfo {
    /// When it was last opened, as an RFC 3339 time.
    pub opened: String,
    /// A glyph chosen for its card; empty for the default.
    pub icon: String,
}

fn key(root: &Path) -> String {
    root.to_string_lossy().into_owned()
}

pub fn recent_info() -> std::collections::BTreeMap<String, RecentInfo> {
    fs::read(fsx::config_dir().join("recent-info.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_recent_info(info: &std::collections::BTreeMap<String, RecentInfo>) {
    let b = serde_json::to_vec_pretty(info).unwrap_or_default();
    if let Err(e) = atomic_write(&fsx::config_dir().join("recent-info.json"), &b, &Expect::Any, None) {
        tracing::warn!("could not store recent project details: {e}");
    }
}

pub fn set_recent_icon(root: &Path, icon: &str) {
    let mut info = recent_info();
    info.entry(key(root)).or_default().icon = icon.to_string();
    save_recent_info(&info);
}

/// Remove a project from the recent list. The project itself is not touched.
pub fn forget(root: &Path) {
    let mut r = recent();
    r.retain(|p| p != root);
    let b = serde_json::to_vec_pretty(&r).unwrap_or_default();
    if let Err(e) = atomic_write(&fsx::config_dir().join("recent.json"), &b, &Expect::Any, None) {
        tracing::warn!("could not store recent projects: {e}");
    }
    let mut info = recent_info();
    info.remove(&key(root));
    save_recent_info(&info);
}

/// Title of the project at `root`, read from its manifest without opening it.
pub fn peek_title(root: &Path) -> Option<String> {
    let m = find_manifest(root)?;
    let b = fs::read(m).ok()?;
    let v: Value = serde_json::from_slice(&b).ok()?;
    v.get("title").and_then(Value::as_str).map(String::from)
}
