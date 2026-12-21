//! Read-only views of a local Git repository. Never commits, pushes, or rewrites anything.

use crate::fsx::{Error, Result};
use std::path::Path;
use std::process::{Command, Stdio};

fn git(root: &Path, args: &[&str]) -> Result<String> {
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
    let o = c.output().map_err(|e| Error::Invalid(format!("could not run git: {e}")))?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).into())
    } else {
        Err(Error::Invalid(String::from_utf8_lossy(&o.stderr).trim().into()))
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
