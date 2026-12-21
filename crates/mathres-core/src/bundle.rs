//! Prepare a shareable copy of a project and check the exact files that will be exported.

use crate::fsx::{self, io, Error, Result};
use crate::{index, project, validate, Analysis, Index, Project, Record};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use walkdir::WalkDir;

#[derive(Clone, Debug, Serialize)]
pub struct Item {
    pub path: String,
    pub category: &'static str,
    pub required_by: Vec<String>,
    pub selected: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Finding {
    pub path: String,
    pub line: Option<usize>,
    pub reason: &'static str,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Plan {
    pub files: BTreeMap<String, Item>,
    pub missing: Vec<String>,
}

impl Plan {
    pub fn minimum(&mut self) {
        for item in self.files.values_mut() {
            item.selected = !item.required_by.is_empty();
        }
    }

    pub fn everything(&mut self) {
        for item in self.files.values_mut() {
            item.selected = true;
        }
    }

    pub fn select_path(&mut self, path: &str, selected: bool) -> bool {
        let path = path.trim().replace('\\', "/");
        let path = path.trim_start_matches("./").trim_end_matches('/');
        let prefix = format!("{path}/");
        let mut found = false;
        for item in self.files.values_mut().filter(|item| item.path == path || item.path.starts_with(&prefix)) {
            if selected || item.required_by.is_empty() {
                item.selected = selected;
            }
            found = true;
        }
        found
    }
}

fn category(path: &str) -> &'static str {
    if path.starts_with(".mathres/runs/") {
        "Runs"
    } else if path.starts_with(".mathres/replays/") {
        "Replay history"
    } else if path.starts_with(".mathres/journal/") {
        "Journals"
    } else if path.starts_with(".mathres/") || path.ends_with(".mathres") || path == "AGENTS.md" {
        "Ledger"
    } else if path.ends_with(".lean")
        || ["lean-toolchain", "lakefile.toml", "lake-manifest.json"].contains(&path.rsplit('/').next().unwrap_or(path))
    {
        "Lean"
    } else if [".md", ".pdf", ".tex", ".bib", ".txt"].iter().any(|ext| path.ends_with(ext)) {
        "Documents"
    } else if [
        ".py", ".sh", ".bat", ".ps1", ".rs", ".jl", ".ipynb", ".r", ".c", ".cc", ".cpp", ".h", ".hpp", ".js", ".ts",
        ".java", ".go", ".toml", ".cmake",
    ]
    .iter()
    .any(|ext| path.ends_with(ext))
        || path.ends_with("Makefile")
        || path.ends_with("CMakeLists.txt")
    {
        "Scripts and source"
    } else {
        "Other files"
    }
}

fn required(dependencies: &mut BTreeMap<String, BTreeSet<String>>, path: &str, reason: &str) {
    let path = path.replace('\\', "/");
    let path = path.trim().trim_start_matches("./");
    let path = path.rsplit_once(':').filter(|(_, line)| line.parse::<usize>().is_ok()).map_or(path, |(file, _)| file);
    if !path.is_empty() && !path.contains("://") {
        dependencies.entry(path.into()).or_default().insert(reason.into());
    }
}

fn excluded_dir(name: &str) -> bool {
    matches!(name, ".git" | ".lake" | ".venv" | ".cache" | ".aws" | ".ssh" | "cache" | "trash")
        || (!name.starts_with('.') && index::skip_dir(name))
}

pub const MANUSCRIPT_OUTLINE: &str = ".mathres/manuscripts/outline.json";

pub fn plan(project: &Project, ix: &Index) -> Result<Plan> {
    let mut deps = BTreeMap::new();
    required(&mut deps, &project.manifest_file, "Project manifest");
    for path in ["AGENTS.md", ".mathres/AGENT_PROTOCOL.md", ".mathres/.gitignore"] {
        if fsx::resolve(&project.root, path).is_ok_and(|source| source.is_file()) {
            required(&mut deps, path, "MathLedger project support file");
        }
    }
    let outline = fsx::resolve(&project.root, MANUSCRIPT_OUTLINE)?;
    if outline.is_file() {
        required(&mut deps, MANUSCRIPT_OUTLINE, "Saved manuscript outline");
        let text = fsx::read_text(&outline, fsx::MAX_RECORD_BYTES)?;
        if let Ok(saved) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(items) = saved["items"].as_array() {
                for item in items.iter().filter(|item| item["kind"] == "figure") {
                    if let Some(path) = item["file"].as_str() {
                        required(&mut deps, path, "Manuscript figure");
                    }
                }
            }
        }
    }
    if let Some(lean) = &project.manifest.lean {
        let workspace = crate::lean::workspace_rel(lean);
        for name in ["lean-toolchain", "lakefile.lean", "lakefile.toml", "lake-manifest.json"] {
            let path = if workspace.is_empty() { name.into() } else { format!("{workspace}/{name}") };
            if fsx::resolve(&project.root, &path).is_ok_and(|file| file.is_file()) {
                required(&mut deps, &path, "Lean workspace");
            }
        }
    }
    for entry in ix.entries() {
        if !entry.rel.starts_with(".mathres/journal/") && !entry.rel.starts_with(".mathres/verification/") {
            required(&mut deps, &entry.rel, "Ledger record");
        }
        let Some(record) = entry.record.as_deref() else { continue };
        match record {
            Record::Node(node) => {
                for path in crate::reproduction::recipe(&node.extra).inputs {
                    required(&mut deps, &path, &node.id);
                }
                if let Some(path) = ix.proof_path(node) {
                    required(&mut deps, &path, &node.id);
                }
                for path in &node.sources {
                    required(&mut deps, path, &node.id);
                }
                for link in &node.lean {
                    if let Some(path) = link.file() {
                        required(&mut deps, path, &node.id);
                    } else if let Some((path, _)) = ix.locate(link.decl()) {
                        required(&mut deps, &path, &node.id);
                    }
                }
            }
            Record::Experiment(experiment) => {
                for path in crate::reproduction::recipe(&experiment.extra).inputs {
                    required(&mut deps, &path, &experiment.id);
                }
                for path in experiment.sources.iter().chain(&experiment.outputs) {
                    required(&mut deps, path, &experiment.id);
                }
            }
            Record::Reference(reference) => required(&mut deps, &reference.file, &reference.id),
            Record::Task(task) => {
                if let Some(anchor) = crate::passage::Passage::from_task(task) {
                    required(&mut deps, &anchor.path, &task.id);
                }
            }
            _ => {}
        }
    }
    if let Some(lean) = &project.manifest.lean {
        // Lake's default targets can import modules beyond the declarations linked in records.
        let workspace = crate::lean::workspace_rel(lean);
        let prefix = if workspace.is_empty() { String::new() } else { format!("{workspace}/") };
        for path in ix.sources.keys().filter(|path| path.starts_with(&prefix) && path.ends_with(".lean")) {
            required(&mut deps, path, "Configured Lean workspace");
        }
    }
    let mut files = BTreeMap::new();
    let walker = WalkDir::new(&project.root).follow_links(false).into_iter().filter_entry(|entry| {
        entry.depth() == 0 || !entry.file_type().is_dir() || !excluded_dir(&entry.file_name().to_string_lossy())
    });
    for entry in walker {
        let entry = entry.map_err(|e| Error::Invalid(e.to_string()))?;
        if !entry.file_type().is_file() || fsx::is_temp(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let Some(path) = fsx::rel(&project.root, entry.path()) else { continue };
        if path.starts_with(".mathres/journal/events/") || path.starts_with(".mathres/checkpoints/") {
            continue;
        }
        let category = category(&path);
        let required_by = deps.remove(&path).unwrap_or_default().into_iter().collect::<Vec<_>>();
        let hidden = path.split('/').any(|part| part.starts_with('.') && part != ".mathres");
        let selected = !required_by.is_empty()
            || (category == "Ledger"
                || category == "Lean"
                || category == "Documents"
                || category == "Scripts and source")
                && (!hidden || path == ".mathres/.gitignore");
        files.insert(path.clone(), Item { path, category, required_by, selected });
    }
    let missing = deps
        .into_iter()
        .map(|(path, why)| format!("{path} (required by {})", why.into_iter().collect::<Vec<_>>().join(", ")))
        .collect();
    Ok(Plan { files, missing })
}

fn suspicious(line: &str) -> Option<&'static str> {
    let trim = line.trim();
    let lower = trim.to_ascii_lowercase();
    if lower.starts_with("-----begin ") && lower.contains("private key-----") {
        return Some("Private key header");
    }
    let prefixes = ["sk-proj-", "sk-ant-", "ghp_", "github_pat_", "xoxb-", "xoxp-", "sk_live_", "AIza"];
    if prefixes.iter().any(|prefix| {
        trim.match_indices(prefix).any(|(i, _)| {
            trim[i + prefix.len()..]
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                .count()
                >= 16
        })
    }) {
        return Some("Token-like credential");
    }
    if let Some((key, value)) = lower.split_once('=').or_else(|| lower.split_once(':')) {
        let key = key.trim().trim_matches(['"', '\'']).replace(['-', ' '], "_");
        let value = value.trim().trim_matches(['"', '\'', ',']);
        if ["api_key", "access_token", "secret_key", "password", "client_secret", "private_key"]
            .iter()
            .any(|suffix| key.ends_with(suffix))
            && value.len() >= 8
            && !value.contains(['$', '<', '{', ' '])
            && !["example", "placeholder", "changeme", "your_", "process.", "os."]
                .iter()
                .any(|hint| value.contains(hint))
        {
            return Some("Possible credential assignment");
        }
    }
    None
}

fn check_file(root: &Path, rel: &str, findings: &mut Vec<Finding>) -> Result<()> {
    let path = fsx::resolve(root, rel)?;
    let name = rel.rsplit('/').next().unwrap_or(rel);
    if (name == ".env" || name.starts_with(".env.") || matches!(name, "id_rsa" | "id_ed25519" | ".netrc" | "_netrc"))
        && !name.ends_with(".example")
    {
        findings.push(Finding { path: rel.into(), line: None, reason: "Credential file name" });
    }
    let mut data = Vec::new();
    const SCAN_LIMIT: u64 = 16 * 1024 * 1024;
    File::open(&path).map_err(io(&path))?.take(SCAN_LIMIT + 1).read_to_end(&mut data).map_err(io(&path))?;
    if data.len() as u64 > SCAN_LIMIT {
        findings.push(Finding { path: rel.into(), line: None, reason: "File exceeds automated text scan limit" });
        return Ok(());
    }
    let decoded;
    let bytes = data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data);
    let text = if data.starts_with(&[0xff, 0xfe]) || data.starts_with(&[0xfe, 0xff]) {
        let little = data[0] == 0xff;
        decoded = String::from_utf16_lossy(
            &data[2..]
                .chunks_exact(2)
                .map(|c| if little { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
                .collect::<Vec<_>>(),
        );
        decoded.as_str()
    } else if let Ok(text) = std::str::from_utf8(bytes) {
        if text.contains('\0') {
            findings.push(Finding { path: rel.into(), line: None, reason: "Binary content needs manual review" });
            return Ok(());
        }
        text
    } else {
        findings.push(Finding {
            path: rel.into(),
            line: None,
            reason: "Binary or unrecognized text encoding needs manual review",
        });
        return Ok(());
    };
    for (i, line) in text.lines().enumerate() {
        if let Some(reason) = suspicious(line) {
            findings.push(Finding { path: rel.into(), line: Some(i + 1), reason });
        }
    }
    Ok(())
}

#[derive(Serialize)]
pub struct Review {
    pub warnings: Vec<String>,
    pub findings: Vec<Finding>,
}

pub struct Staged {
    folder: tempfile::TempDir,
    pub review: Review,
}

impl Staged {
    pub fn path(&self) -> &Path {
        self.folder.path()
    }

    pub fn publish(&self, target: &Path, accept_findings: bool) -> Result<()> {
        if !accept_findings && !self.review.findings.is_empty() {
            return Err(Error::Invalid("Review the privacy findings before exporting.".into()));
        }
        if target.try_exists().map_err(io(target))? {
            return Err(Error::Invalid("Choose an export path that does not already exist.".into()));
        }
        if target.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
            crate::bundle_zip::write(self.path(), target)
        } else {
            fs::rename(self.path(), target).map_err(io(target))
        }
    }
}

pub fn stage(project: &Project, plan: &Plan, parent: &Path) -> Result<Staged> {
    if !plan.missing.is_empty() {
        return Err(Error::Invalid(format!("Required files are missing: {}", plan.missing.join(", "))));
    }
    let parent = parent.canonicalize().map_err(io(parent))?;
    if parent.starts_with(project.root.canonicalize().map_err(io(&project.root))?) {
        return Err(Error::Invalid("Choose an export location outside the source project.".into()));
    }
    let folder = tempfile::Builder::new().prefix(".mathledger-share-").tempdir_in(&parent).map_err(io(&parent))?;
    let root = folder.path();
    for part in project::SUBDIRS {
        let path = root.join(project::META).join(part);
        fs::create_dir_all(&path).map_err(io(&path))?;
    }
    let mut findings = Vec::new();
    for item in plan.files.values() {
        if !item.selected {
            if !item.required_by.is_empty() {
                return Err(Error::Invalid(format!("{} is required by {}.", item.path, item.required_by.join(", "))));
            }
            continue;
        }
        let source = fsx::resolve(&project.root, &item.path)?;
        let dest = fsx::resolve(root, &item.path)?;
        let dir = dest.parent().expect("project file has a parent");
        fs::create_dir_all(dir).map_err(io(dir))?;
        let mut reader = File::open(&source).map_err(io(&source))?;
        let mut writer = File::options().write(true).create_new(true).open(&dest).map_err(io(&dest))?;
        std::io::copy(&mut reader, &mut writer).map_err(io(&dest))?;
        writer.flush().map_err(io(&dest))?;
        check_file(root, &item.path, &mut findings)?;
    }
    let protocol = root.join(".mathres/AGENT_PROTOCOL.md");
    if !protocol.exists() {
        fs::write(&protocol, crate::AGENT_PROTOCOL).map_err(io(&protocol))?;
    }
    let ignore = root.join(".mathres/.gitignore");
    if !ignore.exists() {
        fs::write(&ignore, "cache/\ntrash/\n.tmp-*\n").map_err(io(&ignore))?;
    }
    let agents = root.join("AGENTS.md");
    if !agents.exists() {
        fs::write(
            &agents,
            format!("# Agent instructions\n\n{}", crate::project::agents_section()),
        )
        .map_err(io(&agents))?;
    }
    let staged = Project::open(&root.join(&project.manifest_file))?;
    let ix = Index::load(&staged);
    let mut warnings = Vec::new();
    for diagnostic in validate::validate(&staged, &ix, &Analysis::build(&ix)) {
        match diagnostic.severity {
            validate::Severity::Error => return Err(Error::Invalid(format!("Staged project: {}", diagnostic.message))),
            validate::Severity::Warning => warnings.push(diagnostic.message),
            validate::Severity::Info => {}
        }
    }
    if staged.manifest.lean.is_some() {
        warnings.push(
            "Lean was not executed. The recipient can verify from the staged project with its configured toolchain."
                .into(),
        );
    }
    let report_name = (1..).map(|number| {
        if number == 1 { "MATHLEDGER-SHARE.md".into() } else { format!("MATHLEDGER-SHARE-{number}.md") }
    }).find(|name: &String| !root.join(name).exists()).expect("a fresh report name is available");
    let readme = root.join(&report_name);
    let mut report = File::options().write(true).create_new(true).open(&readme).map_err(io(&readme))?;
    writeln!(report, "# MathLedger project\n\nOpen {} in MathLedger.\n\n## Included files\n", project.manifest_file)
        .map_err(io(&readme))?;
    for item in plan.files.values().filter(|file| file.selected) {
        writeln!(report, "- {}", item.path.replace('\n', " ")).map_err(io(&readme))?;
    }
    crate::reproduction::write_bundle_notes(&mut report, &ix, staged.manifest.lean.is_some()).map_err(io(&readme))?;
    if !warnings.is_empty() {
        writeln!(report, "\n## Validation notes\n").map_err(io(&readme))?;
        for warning in &warnings {
            writeln!(report, "- {warning}").map_err(io(&readme))?;
        }
    }
    report.flush().map_err(io(&readme))?;
    check_file(root, &report_name, &mut findings)?;
    Ok(Staged { folder, review: Review { warnings, findings } })
}
