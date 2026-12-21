//! Read-only views of a local Git repository. Never commits, pushes, or rewrites anything.

use crate::fsx::{self, Error, Result};
use crate::{bundle_review, Project, Record, RecordKind};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

fn command(root: &Path, args: &[&str]) -> Command {
    let mut c = Command::new("git");
    // Repository configuration is untrusted: switch off what could launch other programs.
    c.args(["--no-optional-locks", "--no-pager", "-c", "core.fsmonitor=false", "-c", "log.showSignature=false"])
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

fn git(root: &Path, args: &[&str]) -> Result<String> {
    let o = command(root, args).output().map_err(|e| Error::Invalid(format!("could not run git: {e}")))?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).into())
    } else {
        Err(Error::Invalid(String::from_utf8_lossy(&o.stderr).trim().into()))
    }
}

fn commit_hash(hash: &str) -> Result<()> {
    if hash.len() >= 7 && hash.len() <= 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(Error::Invalid("Choose a Git commit hash.".into()))
    }
}

/// Compare ledger objects from two historical trees without checking either tree out.
pub fn compare_project(project: &Project, from: &str, to: &str) -> Result<bundle_review::Review> {
    commit_hash(from)?;
    commit_hash(to)?;
    let left = materialize(project, from)?;
    let right = materialize(project, to)?;
    let committed = |folder: &tempfile::TempDir| Project { root: folder.path().to_path_buf(), ..project.clone() };
    Ok(bundle_review::compare(&committed(&left), &committed(&right)))
}

fn materialize(project: &Project, hash: &str) -> Result<tempfile::TempDir> {
    let root = &project.root;
    let prefix = git(root, &["rev-parse", "--show-prefix"])?;
    let prefix = prefix.trim_end_matches(['\n', '\r']);
    let tree = git(root, &["ls-tree", "-r", "-z", "--full-tree", hash, "--", "."])?;
    let files: BTreeMap<_, _> = tree
        .split_terminator('\0')
        .filter_map(|entry| {
            let (metadata, path) = entry.split_once('\t')?;
            let mut fields = metadata.split_whitespace();
            if !matches!(fields.next()?, "100644" | "100755") || fields.next()? != "blob" {
                return None;
            }
            let path = path.strip_prefix(prefix)?;
            Some((path, fields.next()?))
        })
        .collect();
    let folder = tempfile::Builder::new().prefix("mathledger-git-").tempdir().map_err(fsx::io(root))?;
    let mut ledger = Vec::new();
    for (&path, &oid) in &files {
        let Some((directory, file)) = path.strip_prefix(".mathres/").and_then(|path| path.split_once('/')) else {
            continue;
        };
        let kind = RecordKind::ALL.iter().copied().find(|kind| kind.dir() == directory && file.ends_with(".json"));
        if kind.is_some_and(|kind| kind != RecordKind::Evidence) || directory == "proofs" && file.ends_with(".md") {
            ledger.push((path, oid, kind));
        }
    }
    let mut attached = BTreeMap::new();
    read_blobs(root, &ledger, |path, kind, bytes| {
        save_blob(folder.path(), path, bytes)?;
        if kind == Some(RecordKind::Node) {
            if let Ok(text) = std::str::from_utf8(bytes) {
                if let Ok(Record::Node(node)) = Record::parse(RecordKind::Node, text) {
                    let proof = node.proof_file.replace('\\', "/");
                    if let Some((&name, &oid)) = files.get_key_value(proof.trim_start_matches("./")) {
                        if !ledger.iter().any(|(existing, ..)| *existing == name) {
                            attached.insert(name, oid);
                        }
                    }
                }
            }
        }
        Ok(())
    })?;
    let proofs = attached.into_iter().map(|(path, oid)| (path, oid, None)).collect::<Vec<_>>();
    read_blobs(root, &proofs, |path, _, bytes| save_blob(folder.path(), path, bytes))?;
    Ok(folder)
}

fn save_blob(root: &Path, path: &str, bytes: &[u8]) -> Result<()> {
    if !crate::bundle_zip::safe_name(path) || path.split('/').any(|part| part.eq_ignore_ascii_case(".git")) {
        return Err(Error::UnsafePath(path.into()));
    }
    let path = fsx::resolve(root, path)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(fsx::io(parent))?;
    }
    let mut file = std::fs::File::options().write(true).create_new(true).open(&path).map_err(fsx::io(&path))?;
    file.write_all(bytes).map_err(fsx::io(&path))
}

fn read_blobs(
    root: &Path,
    files: &[(&str, &str, Option<RecordKind>)],
    mut consume: impl FnMut(&str, Option<RecordKind>, &[u8]) -> Result<()>,
) -> Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    let mut requests = String::new();
    for (_, oid, _) in files {
        commit_hash(oid)?;
        requests.push_str(oid);
        requests.push('\n');
    }
    let mut child = command(root, &["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(fsx::io(root))?;
    let mut input = child.stdin.take().expect("piped stdin");
    let writer = std::thread::spawn(move || input.write_all(requests.as_bytes()));
    let mut output = BufReader::new(child.stdout.take().expect("piped stdout"));
    let result = (|| {
        let mut header = String::new();
        let mut bytes = Vec::new();
        for &(path, oid, kind) in files {
            header.clear();
            output.read_line(&mut header).map_err(fsx::io(root))?;
            let mut fields = header.split_whitespace();
            let size = match (fields.next(), fields.next(), fields.next()) {
                (Some(found), Some("blob"), Some(size)) if found == oid => size.parse::<usize>().ok(),
                _ => None,
            }
            .filter(|size| *size as u64 <= fsx::MAX_TEXT_BYTES)
            .ok_or_else(|| Error::Invalid(format!("Cannot read historical blob for {path}.")))?;
            bytes.resize(size, 0);
            output.read_exact(&mut bytes).map_err(fsx::io(root))?;
            let mut newline = [0];
            output.read_exact(&mut newline).map_err(fsx::io(root))?;
            if newline != [b'\n'] {
                return Err(Error::Invalid(format!("Incomplete Git response for {path}.")));
            }
            consume(path, kind, &bytes)?;
        }
        Ok(())
    })();
    drop(output);
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(fsx::io(root));
    let written = writer.join().map_err(|_| Error::Invalid("Git request writer exited early.".into()));
    result?;
    written?.map_err(fsx::io(root))?;
    if status?.success() {
        Ok(())
    } else {
        Err(Error::Invalid("Git could not read the requested blobs.".into()))
    }
}

#[derive(Clone, Debug)]
pub struct Commit {
    pub hash: String,
    pub date: String,
    pub author: String,
    pub subject: String,
}

/// Commits touching `rel` (or the whole project).
pub fn log(root: &Path, rel: Option<&str>, limit: usize) -> Result<Vec<Commit>> {
    let n = format!("-{limit}");
    let args = ["log", &n, "--date=iso-strict", "--format=%H%x1f%ad%x1f%an%x1f%s", "--", rel.unwrap_or(".")];
    Ok(git(root, &args)?
        .lines()
        .filter_map(|l| {
            let mut f = l.split('\u{1f}').map(String::from);
            Some(Commit { hash: f.next()?, date: f.next()?, author: f.next()?, subject: f.next()? })
        })
        .collect())
}

/// Uncommitted changes, or the change a commit made.
pub fn diff(root: &Path, rel: Option<&str>, commit: Option<&str>) -> Result<String> {
    let rel = rel.unwrap_or(".");
    match commit {
        Some(c) if c.len() >= 7 && c.chars().all(|x| x.is_ascii_hexdigit()) => {
            git(root, &["show", "--no-ext-diff", "--no-textconv", "--format=%h %ad %an%n%s%n", c, "--", rel])
        }
        Some(_) => Err(Error::Invalid("not a commit hash".into())),
        None => git(root, &["diff", "--no-ext-diff", "--no-textconv", "HEAD", "--", rel]),
    }
}
