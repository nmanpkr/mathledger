//! Filesystem primitives: confined paths, content hashes, atomic conflict-checked writes.

use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}: {1}")]
    Io(PathBuf, std::io::Error),
    #[error("refusing path outside the project: {0}")]
    UnsafePath(String),
    #[error("{0} changed on disk since it was loaded")]
    Conflict(String),
    #[error("{0}")]
    Invalid(String),
    #[error("project uses schema version {found}, but this build supports up to {supported}; opening would risk data loss")]
    NewerSchema { found: u32, supported: u32 },
}
pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn io(p: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |e| Error::Io(p.to_path_buf(), e)
}

pub const MAX_RECORD_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_TEXT_BYTES: u64 = 32 * 1024 * 1024;

pub fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hash_file(p: &Path) -> Option<String> {
    let mut f = fs::File::open(p).ok()?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h).ok()?;
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// UTC timestamp with a fixed width so that string order is chronological order.
/// A short description of how long ago an RFC 3339 time was, such as "3 days ago".
pub fn ago(t: &str) -> String {
    let Ok(then) = chrono::DateTime::parse_from_rfc3339(t) else { return String::new() };
    let secs = (chrono::Utc::now() - then.with_timezone(&chrono::Utc)).num_seconds().max(0);
    let (n, unit) = match secs {
        0..60 => return "just now".into(),
        60..3600 => (secs / 60, "minute"),
        3600..86400 => (secs / 3600, "hour"),
        86400..2_592_000 => (secs / 86400, "day"),
        2_592_000..31_536_000 => (secs / 2_592_000, "month"),
        _ => (secs / 31_536_000, "year"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

pub fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}
pub fn fmt_time(t: std::time::SystemTime) -> String {
    chrono::DateTime::<chrono::Utc>::from(t).format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Project-relative path with forward slashes.
pub fn rel(root: &Path, p: &Path) -> Option<String> {
    let r = p.strip_prefix(root).ok()?;
    Some(r.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
}

/// Join an untrusted relative path to `root`. Rejects absolute paths and `..`, and follows
/// symlinks/junctions in the existing part of the path to make sure the target stays inside.
pub fn resolve(root: &Path, rel: &str) -> Result<PathBuf> {
    let bad = || Error::UnsafePath(rel.to_string());
    // `:` would allow drive letters and NTFS alternate data streams.
    if rel.is_empty() || rel.contains('\0') || (cfg!(windows) && rel.contains(':')) {
        return Err(bad());
    }
    let mut out = root.to_path_buf();
    for c in Path::new(&rel.replace('\\', "/")).components() {
        match c {
            Component::Normal(s) => out.push(s),
            Component::CurDir => {}
            _ => return Err(bad()),
        }
    }
    confined(root, &out).then_some(out).ok_or_else(bad)
}

/// True if the deepest existing ancestor of `p` is really located under `root`.
pub fn confined(root: &Path, p: &Path) -> bool {
    let Ok(croot) = root.canonicalize() else { return false };
    let mut cur = p;
    loop {
        match cur.canonicalize() {
            Ok(c) => return c.starts_with(&croot),
            // A dangling symlink exists but cannot be canonicalized: never write through it.
            Err(_) if fs::symlink_metadata(cur).is_ok() => return false,
            Err(_) => match cur.parent() {
                Some(up) => cur = up,
                None => return false,
            },
        }
    }
}

/// What the caller believes is currently on disk.
#[derive(Clone, Debug, PartialEq)]
pub enum Expect {
    /// The file must not exist yet.
    New,
    /// The file must have this content hash.
    Hash(String),
    /// Overwrite whatever is there. Only for explicit conflict resolution and app-owned files.
    Any,
}

pub fn is_temp(name: &str) -> bool {
    name.starts_with(".tmp-")
        || name.ends_with('~')
        || name.ends_with(".tmp")
        || name.ends_with(".swp")
        || name.ends_with(".part")
        || name.starts_with(".#")
        || name.ends_with(".crdownload")
}

/// Write via temp file + fsync + rename. The previous content is copied to `backup_dir` first.
/// Returns the new content hash.
pub fn atomic_write(path: &Path, bytes: &[u8], expect: &Expect, backup_dir: Option<&Path>) -> Result<String> {
    let dir = path.parent().ok_or_else(|| Error::Invalid("path has no parent".into()))?;
    fs::create_dir_all(dir).map_err(io(dir))?;
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    let tmp = dir.join(format!(".tmp-{}-{name}", crate::ids::short()));
    let write = || -> std::io::Result<()> {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()
    };
    if let Err(e) = write() {
        let _ = fs::remove_file(&tmp);
        return Err(Error::Io(path.to_path_buf(), e));
    }
    // Check as late as possible to keep the race window minimal.
    let result = (|| {
        let current = match fs::read(path) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(Error::Io(path.to_path_buf(), e)),
        };
        let ok = match (expect, &current) {
            (Expect::Any, _) | (Expect::New, None) => true,
            (Expect::Hash(h), Some(b)) => *h == hash(b),
            _ => false,
        };
        if !ok {
            return Err(Error::Conflict(name.clone()));
        }
        if let (Some(old), Some(bdir)) = (&current, backup_dir) {
            if old != bytes {
                backup(bdir, &name, old)?;
            }
        }
        rename_retry(&tmp, path, *expect == Expect::New)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map(|_| hash(bytes))
}

/// Antivirus and indexers briefly hold files open on Windows, so retry sharing violations.
fn rename_retry(from: &Path, to: &Path, must_be_new: bool) -> Result<()> {
    if must_be_new {
        // hard_link fails if the target exists, closing the create/create race.
        match fs::hard_link(from, to) {
            Ok(()) => {
                let _ = fs::remove_file(from);
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(Error::Conflict(to.file_name().unwrap_or_default().to_string_lossy().into()))
            }
            Err(_) => {} // Filesystem without hard links (e.g. exFAT): fall through to rename.
        }
    }
    let mut tries = 0;
    loop {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if tries < 10 && e.kind() == std::io::ErrorKind::PermissionDenied => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(Error::Io(to.to_path_buf(), e)),
        }
    }
}

const BACKUPS_PER_FILE: usize = 10;

fn backup(dir: &Path, name: &str, old: &[u8]) -> Result<()> {
    let d = dir.join(name);
    fs::create_dir_all(&d).map_err(io(&d))?;
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%3f").to_string();
    let p = d.join(format!("{stamp}-{}", &hash(old)[..8]));
    fs::write(&p, old).map_err(io(&p))?;
    let mut all: Vec<_> = fs::read_dir(&d).map_err(io(&d))?.flatten().map(|e| e.path()).collect();
    all.sort();
    let excess = all.len().saturating_sub(BACKUPS_PER_FILE);
    for p in &all[..excess] {
        let _ = fs::remove_file(p);
    }
    Ok(())
}

pub fn read_text(p: &Path, max: u64) -> Result<String> {
    let len = fs::metadata(p).map_err(io(p))?.len();
    if len > max {
        return Err(Error::Invalid(format!("file is {len} bytes, larger than the {max} byte limit")));
    }
    let b = fs::read(p).map_err(io(p))?;
    String::from_utf8(b).map_err(|_| Error::Invalid("file is not valid UTF-8".into()))
}

/// Per-user configuration, outside any project: recent list, window layout, attestation key.
pub fn config_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("MATHRES_CONFIG_DIR") {
        return d.into();
    }
    if let Some(d) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(d).join("mathres");
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).unwrap_or_else(|| ".".into());
    PathBuf::from(home).join(".config").join("mathres")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn traversal_is_rejected() {
        let d = tempfile::tempdir().unwrap();
        for bad in ["../x", "a/../../x", "/etc/passwd", "..\\x", "", "a\0b"] {
            assert!(resolve(d.path(), bad).is_err(), "{bad:?}");
        }
        #[cfg(windows)]
        for bad in ["C:/x", "C:x", "\\\\srv\\share\\x", "f.json:stream"] {
            assert!(resolve(d.path(), bad).is_err(), "{bad:?}");
        }
        assert!(resolve(d.path(), "a/b.json").is_ok());
    }
    #[cfg(unix)]
    #[test]
    fn symlinks_out_of_the_project_are_rejected() {
        let (d, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::os::unix::fs::symlink(out.path(), d.path().join("link")).unwrap();
        assert!(resolve(d.path(), "link/x.json").is_err());
    }
    #[cfg(windows)]
    #[test]
    fn junctions_out_of_the_project_are_rejected() {
        let (d, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(d.path().join("link"))
            .arg(out.path())
            .output()
            .unwrap();
        assert!(ok.status.success());
        assert!(resolve(d.path(), "link/x.json").is_err());
    }
    #[test]
    fn atomic_write_detects_conflicts_and_keeps_backups() {
        let d = tempfile::tempdir().unwrap();
        let (p, b) = (d.path().join("a.json"), d.path().join("bak"));
        let h1 = atomic_write(&p, b"one", &Expect::New, Some(&b)).unwrap();
        assert!(matches!(atomic_write(&p, b"x", &Expect::New, Some(&b)), Err(Error::Conflict(_))));
        fs::write(&p, "external").unwrap();
        assert!(matches!(atomic_write(&p, b"two", &Expect::Hash(h1), Some(&b)), Err(Error::Conflict(_))));
        assert_eq!(fs::read(&p).unwrap(), b"external");
        atomic_write(&p, b"two", &Expect::Hash(hash(b"external")), Some(&b)).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two");
        assert_eq!(fs::read_dir(b.join("a.json")).unwrap().count(), 1);
        // No temp files left behind, including after failures.
        assert!(fs::read_dir(d.path()).unwrap().flatten().all(|e| !is_temp(&e.file_name().to_string_lossy())));
    }
    #[test]
    fn concurrent_creates_have_one_winner() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.json");
        let wins: usize = std::thread::scope(|s| {
            let hs: Vec<_> = (0..8)
                .map(|i| {
                    let p = p.clone();
                    s.spawn(move || atomic_write(&p, format!("{i}").as_bytes(), &Expect::New, None).is_ok() as usize)
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap()).sum()
        });
        assert_eq!(wins, 1);
    }
}
