//! Lean 4 / Lake integration. Nothing in this module runs a process unless `run` is called
//! with a `Plan` that the user has seen and approved. Commands are fixed templates; project
//! metadata contributes only validated declaration and module names.

use crate::fsx::{self, Error, Result};
use crate::model::*;
use crate::project::Project;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Axioms every ordinary Lean/Mathlib development may use.
pub const STANDARD_AXIOMS: &[&str] = &["propext", "Classical.choice", "Quot.sound"];
/// Introduced by `native_decide`: trusts the compiler, so not treated as standard.
pub const COMPILER_AXIOMS: &[&str] = &["Lean.ofReduceBool", "Lean.ofReduceNat", "Lean.trustCompiler"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub kind: String,
    /// 1-based.
    pub line: usize,
}

/// Lightweight declaration scanner used for navigation and for locating a declaration's file.
/// It is a heuristic: only an actual Lean run says anything about a declaration.
pub fn scan(src: &str) -> Vec<Symbol> {
    let mut out = vec![];
    // (name, is_namespace)
    let mut scopes: Vec<(String, bool)> = vec![];
    let code = strip_comments(src);
    for (i, line) in code.lines().enumerate() {
        let mut t = line.trim_start();
        while let Some(r) = t.strip_prefix("@[") {
            match r.find(']') {
                Some(j) => t = r[j + 1..].trim_start(),
                None => break,
            }
        }
        let mut words = t.split_whitespace().peekable();
        let mut private = false;
        while let Some(w) = words.peek() {
            if matches!(*w, "private" | "protected" | "noncomputable" | "partial" | "unsafe" | "nonrec" | "public") {
                private |= *w == "private";
                words.next();
            } else {
                break;
            }
        }
        let Some(kw) = words.next() else { continue };
        let arg = words.next().unwrap_or("");
        match kw {
            "namespace" => scopes.push((arg.to_string(), true)),
            "section" => scopes.push((arg.to_string(), false)),
            "end" => {
                scopes.pop();
            }
            "theorem" | "lemma" | "def" | "abbrev" | "axiom" | "structure" | "inductive" | "class" | "opaque"
            | "instance" => {
                let name: String = arg
                    .split(['(', '{', '[', ':', '⦃'])
                    .next()
                    .unwrap_or("")
                    .split(".{")
                    .next()
                    .unwrap_or("")
                    .trim_end_matches('.')
                    .to_string();
                if private || check_name(&name).is_err() {
                    continue;
                }
                let full = match name.strip_prefix("_root_.") {
                    Some(n) => n.to_string(),
                    None => scopes
                        .iter()
                        .filter(|(n, ns)| *ns && !n.is_empty())
                        .map(|(n, _)| n.as_str())
                        .chain([name.as_str()])
                        .collect::<Vec<_>>()
                        .join("."),
                };
                out.push(Symbol { name: full, kind: kw.into(), line: i + 1 });
            }
            _ => {}
        }
    }
    out
}

/// Blank out comments and string literals, preserving line structure.
fn strip_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut it = src.chars().peekable();
    let (mut depth, mut line, mut string) = (0usize, false, false);
    while let Some(c) = it.next() {
        if c == '\n' {
            line = false;
            out.push('\n');
            continue;
        }
        let next = it.peek().copied();
        if string {
            match c {
                '\\' if next != Some('\n') => {
                    it.next();
                }
                '"' => string = false,
                _ => {}
            }
        } else if line {
        } else if c == '/' && next == Some('-') {
            it.next();
            depth += 1;
        } else if depth > 0 {
            if c == '-' && next == Some('/') {
                it.next();
                depth -= 1;
            }
        } else if c == '-' && next == Some('-') {
            line = true;
        } else if c == '"' {
            string = true;
        } else {
            out.push(c);
        }
    }
    out
}

/// Accept only plain dotted identifiers. This is a security boundary: the name is written into a
/// Lean file, so anything able to terminate the identifier could run arbitrary commands.
pub fn check_name(name: &str) -> std::result::Result<(), String> {
    let part = |p: &str| {
        let mut cs = p.chars();
        cs.next().is_some_and(|c| c.is_alphabetic() || c == '_')
            && cs.all(|c| {
                c.is_alphanumeric() || matches!(c, '_' | '\'' | '!' | '?') || ('\u{2080}'..='\u{209c}').contains(&c)
            })
    };
    if name.len() <= 400 && !name.is_empty() && name.split('.').all(part) {
        Ok(())
    } else {
        Err(format!("`{name}` is not a plain Lean declaration name"))
    }
}

/// Modules imported at the top of a Lean file.
pub fn imports(src: &str) -> Vec<String> {
    let mut out = vec![];
    for l in strip_comments(src).lines() {
        let mut w = l.split_whitespace().peekable();
        let Some(first) = w.peek().copied() else { continue };
        if matches!(first, "module" | "prelude") {
            continue;
        }
        while w.peek().is_some_and(|x| matches!(*x, "public" | "meta" | "private")) {
            w.next();
        }
        if w.next() != Some("import") {
            break;
        }
        out.extend(w.filter(|m| *m != "all").map(String::from));
    }
    out
}

pub fn workspace_rel(cfg: &LeanConfig) -> String {
    let w = cfg.workspace.replace('\\', "/");
    let w = w.trim_matches('/').trim_start_matches("./");
    if w == "." { String::new() } else { w.to_string() }
}

fn join(a: &str, b: &str) -> String {
    let b = b.trim_start_matches("./");
    if a.is_empty() || a == "." { b.to_string() } else { format!("{a}/{b}") }
}

fn src_root(cfg: &LeanConfig) -> String {
    let d = cfg.src_dir.replace('\\', "/");
    let d = d.trim_matches('/');
    let w = workspace_rel(cfg);
    if d.is_empty() || d == "." { w } else { join(&w, d) }
}

const CONFIG_FILES: &[&str] = &["lean-toolchain", "lakefile.toml", "lakefile.lean", "lake-manifest.json"];

/// Hash the source, everything it imports from this project, and toolchain/Lake configuration.
/// External packages are pinned by `lake-manifest.json`.
pub fn fingerprint(p: &Project, source: &str) -> Result<BTreeMap<String, String>> {
    let cfg = p.manifest.lean.clone().unwrap_or_default();
    let (ws, src) = (workspace_rel(&cfg), src_root(&cfg));
    let outside_source_root = !src.is_empty() && !source.starts_with(&format!("{src}/"));
    let mut out = BTreeMap::new();
    for f in CONFIG_FILES {
        let r = join(&ws, f);
        // An empty hash records absence, so adding the file later also invalidates the evidence.
        let h = fsx::resolve(&p.root, &r).ok().and_then(|x| fsx::hash_file(&x)).unwrap_or_default();
        out.insert(r, h);
    }
    let mut todo = vec![source.to_string()];
    let mut seen = BTreeSet::new();
    while let Some(f) = todo.pop() {
        if !seen.insert(f.clone()) {
            continue;
        }
        let text = fsx::read_text(&fsx::resolve(&p.root, &f)?, fsx::MAX_TEXT_BYTES)?;
        out.insert(f, fsx::hash(text.as_bytes()));
        for m in imports(&text) {
            let module_file = format!("{}.lean", m.replace('.', "/"));
            let r = join(&src, &module_file);
            if fsx::resolve(&p.root, &r).is_ok_and(|x| x.is_file()) {
                todo.push(r);
            }
            if outside_source_root && fsx::resolve(&p.root, &module_file).is_ok_and(|x| x.is_file()) {
                todo.push(module_file);
            }
        }
    }
    Ok(out)
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub decls: Vec<String>,
    pub source_file: String,
    /// None: check a temporary copy of the source directly.
    pub module: Option<String>,
    pub lake: bool,
    import_dirs: Vec<std::path::PathBuf>,
    /// Workspace relative to the project root ("" = root).
    pub workspace: String,
    pub toolchain: String,
    /// record ids by declaration, stored with the evidence.
    pub records: BTreeMap<String, Vec<String>>,
}

impl Plan {
    /// Exactly what will be executed, for the approval prompt.
    pub fn commands(&self) -> Vec<String> {
        let mut commands = match (&self.module, self.lake) {
            (Some(m), _) => vec![format!("lake build {m}"), "lake env lean --json <check file>".into()],
            (None, true) => vec!["lake env lean --json <copy of source with #print axioms appended>".into()],
            (None, false) => vec!["lean --json <copy of source with #print axioms appended>".into()],
        };
        if !self.import_dirs.is_empty() {
            let dirs = self.import_dirs.iter().map(|dir| dir.display().to_string()).collect::<Vec<_>>();
            commands.insert(0, format!("Additional LEAN_PATH directories: {}", dirs.join(", ")));
        }
        commands
    }
}

/// Build a verification plan for declarations living in one source file.
pub fn plan(p: &Project, source: &str, decls: &[String], records: BTreeMap<String, Vec<String>>) -> Result<Plan> {
    for d in decls {
        check_name(d).map_err(Error::Invalid)?;
    }
    if decls.is_empty() {
        return Err(Error::Invalid("no declarations to verify".into()));
    }
    let path = fsx::resolve(&p.root, source)?;
    if !path.is_file() || path.extension().is_none_or(|e| e != "lean") {
        return Err(Error::Invalid(format!("{source} is not a Lean source file in this project")));
    }
    let cfg = p.manifest.lean.clone().unwrap_or_default();
    let ws = workspace_rel(&cfg);
    let dir = if ws.is_empty() { p.root.clone() } else { fsx::resolve(&p.root, &ws)? };
    let toolchain = std::fs::read_to_string(dir.join("lean-toolchain")).unwrap_or_default().trim().to_string();
    let lake = dir.join("lakefile.toml").is_file() || dir.join("lakefile.lean").is_file();
    let module = if lake {
        let root = src_root(&cfg);
        let rel = if root.is_empty() { Some(source) } else { source.strip_prefix(&format!("{root}/")) };
        rel.and_then(|r| r.strip_suffix(".lean"))
            .map(|r| {
                let m = r.replace('/', ".");
                check_name(&m).map_err(|_| Error::Invalid(format!("`{m}` is not a plain module name")))?;
                Ok::<_, Error>(m)
            })
            .transpose()?
    } else {
        None
    };
    let mut import_dirs = Vec::new();
    if module.is_none() {
        for rel in cfg.import_dirs.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            let dir = fsx::resolve(&p.root, rel)?;
            if !dir.is_dir() {
                return Err(Error::Invalid(format!("Lean import directory `{rel}` is missing. Check Project settings → Lean.")));
            }
            import_dirs.push(dir);
        }
    }
    Ok(Plan { decls: decls.to_vec(), source_file: source.into(), module, lake, import_dirs, workspace: ws, toolchain, records })
}

fn import_path(plan: &Plan) -> Result<Option<OsString>> {
    if plan.import_dirs.is_empty() {
        return Ok(None);
    }
    let inherited = std::env::var_os("LEAN_PATH");
    let paths = plan.import_dirs.iter().cloned().chain(inherited.as_ref().into_iter().flat_map(std::env::split_paths));
    std::env::join_paths(paths).map(Some).map_err(|e| Error::Invalid(format!("Cannot set LEAN_PATH: {e}")))
}

struct Output {
    ok: bool,
    lines: Vec<String>,
}

fn command(prog: &str, cwd: &Path) -> Command {
    let mut c = Command::new(prog);
    c.current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    c
}

/// Terminate our own child and everything it spawned (lake starts many lean processes).
fn kill_tree(child: &mut std::process::Child) {
    let pid = child.id();
    #[cfg(windows)]
    let _ = command("taskkill", Path::new(".")).args(["/T", "/F", "/PID", &pid.to_string()]).output();
    #[cfg(unix)]
    let _ = command("kill", Path::new(".")).args(["-KILL", "--", &format!("-{pid}")]).output();
    let _ = child.kill();
    let _ = child.wait();
}

fn exec(mut cmd: Command, cancel: &AtomicBool, timeout: Duration, log: &mut dyn FnMut(&str)) -> Result<Output> {
    let name = cmd.get_program().to_string_lossy().to_string();
    let mut child = cmd
        .spawn()
        .map_err(|e| Error::Invalid(format!("could not start `{name}`: {e}. Is the Lean toolchain (elan) on PATH?")))?;
    let (tx, rx) = mpsc::channel::<String>();
    let pipes: [Option<Box<dyn std::io::Read + Send>>; 2] = [
        child.stdout.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
        child.stderr.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
    ];
    for pipe in pipes.into_iter().flatten() {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut r = BufReader::new(pipe);
            let mut buf = vec![];
            while r.read_until(b'\n', &mut buf).is_ok_and(|n| n > 0) {
                let l = String::from_utf8_lossy(&buf).trim_end().to_string();
                buf.clear();
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
    }
    drop(tx);
    let start = Instant::now();
    let mut lines = vec![];
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(l) => {
                log(&l);
                lines.push(l);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if cancel.load(Ordering::Relaxed) {
            kill_tree(&mut child);
            return Err(Error::Invalid("verification cancelled".into()));
        }
        if start.elapsed() > timeout {
            kill_tree(&mut child);
            return Err(Error::Invalid(format!("`{name}` exceeded the {} s time limit", timeout.as_secs())));
        }
    }
    let ok = child.wait().map(|s| s.success()).unwrap_or(false);
    Ok(Output { ok, lines })
}

pub const TIMEOUT: Duration = Duration::from_secs(3600);

/// Execute an approved plan. Returns one unattested evidence record per declaration.
/// `Err` means the check could not be carried out (no evidence either way).
pub fn run(p: &Project, plan: &Plan, cancel: &AtomicBool, log: &mut dyn FnMut(&str)) -> Result<Vec<Evidence>> {
    let dir = if plan.workspace.is_empty() { p.root.clone() } else { fsx::resolve(&p.root, &plan.workspace)? };
    let started = fsx::now();
    let before = fingerprint(p, &plan.source_file)?;
    let mut ver = command("lean", &dir);
    ver.arg("--version");
    let version = exec(ver, cancel, Duration::from_secs(600), log)?.lines.join(" ");

    let tmp = std::env::temp_dir().join(format!("mathres-check-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).map_err(fsx::io(&tmp))?;
    let result = check(p, plan, &dir, &tmp, cancel, log);
    let _ = std::fs::remove_dir_all(&tmp);
    let (mut findings, output) = result?;

    let after = fingerprint(p, &plan.source_file).unwrap_or_default();
    // Lake writes a missing lake-manifest.json during the first build; that is not an edit.
    let created = |f: &str, h: &str| h.is_empty() && f.ends_with("lake-manifest.json");
    let changed = before.len() != after.len()
        || before.iter().any(|(f, h)| after.get(f) != Some(h) && !(created(f, h) && after.contains_key(f)));
    let finished = fsx::now();
    let stamp = finished.replace([':', '-'], "");
    Ok(plan
        .decls
        .iter()
        .map(|d| {
            let mut f = findings.remove(d).unwrap_or_default();
            if changed {
                f.error = Some("sources changed while verification was running; run it again".into());
            }
            let custom: Vec<String> =
                f.axioms.iter().filter(|a| !STANDARD_AXIOMS.contains(&a.as_str()) && *a != "sorryAx").cloned().collect();
            let sorry = f.axioms.iter().any(|a| a == "sorryAx");
            let (outcome, detail) = match (&f.error, f.seen) {
                (Some(e), _) => (Outcome::Failed, e.clone()),
                (None, false) => (Outcome::Failed, "Lean did not report on this declaration".into()),
                _ if sorry => (Outcome::Failed, "the proof depends on sorryAx (incomplete proof)".into()),
                _ if !custom.is_empty() => (
                    Outcome::VerifiedWithAssumptions,
                    format!("relies on non-standard axioms: {}", custom.join(", ")),
                ),
                _ => (Outcome::Verified, "accepted by the Lean kernel using standard axioms only".into()),
            };
            Evidence {
                id: format!("ev-{stamp}-{}", crate::ids::short()),
                declaration: d.clone(),
                records: plan.records.get(d).cloned().unwrap_or_default(),
                outcome,
                detail,
                formal_statement: f.ty,
                axioms: f.axioms,
                custom_axioms: custom,
                uses_sorry: sorry,
                source_file: plan.source_file.clone(),
                toolchain: plan.toolchain.clone(),
                lean_version: version.clone(),
                fingerprint: after.clone(),
                commands: plan.commands(),
                output: clip(&output, 64 * 1024),
                started: started.clone(),
                finished: finished.clone(),
                ..Default::default()
            }
        })
        .collect())
}

fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.into();
    }
    let mut i = s.len() - max;
    while !s.is_char_boundary(i) {
        i += 1;
    }
    format!("… {i} bytes omitted …\n{}", &s[i..])
}

#[derive(Default, Debug, Clone)]
struct Finding {
    axioms: Vec<String>,
    ty: String,
    seen: bool,
    error: Option<String>,
}

fn check(
    p: &Project, plan: &Plan, dir: &Path, tmp: &Path, cancel: &AtomicBool, log: &mut dyn FnMut(&str),
) -> Result<(BTreeMap<String, Finding>, String)> {
    let mut output = String::new();
    let fail_all = |msg: &str| -> BTreeMap<String, Finding> {
        plan.decls.iter().map(|d| (d.clone(), Finding { error: Some(msg.into()), ..Default::default() })).collect()
    };
    let mut text = String::new();
    if let Some(m) = &plan.module {
        log(&format!("$ lake build {m}"));
        let mut c = command("lake", dir);
        c.args(["build", m]);
        let o = exec(c, cancel, TIMEOUT, log)?;
        output += &o.lines.join("\n");
        output.push('\n');
        if !o.ok {
            return Ok((fail_all(&format!("`lake build {m}` failed")), output));
        }
        text += &format!("import {m}\n");
    } else {
        text += &fsx::read_text(&fsx::resolve(&p.root, &plan.source_file)?, fsx::MAX_TEXT_BYTES)?;
        text.push('\n');
    }
    // Report commands sit on known lines, so results are matched by position, not by text that
    // the checked file itself could print.
    let mut at = BTreeMap::new();
    let mut line = text.matches('\n').count() + 1;
    for d in &plan.decls {
        text += &format!("#print axioms _root_.{d}\n#check @_root_.{d}\n");
        at.insert(line, (d.clone(), true));
        at.insert(line + 1, (d.clone(), false));
        line += 2;
    }
    let file = tmp.join("MathresCheck.lean");
    std::fs::write(&file, &text).map_err(fsx::io(&file))?;
    let mut c = if plan.lake {
        let mut c = command("lake", dir);
        c.args(["env", "lean"]);
        c
    } else {
        command("lean", dir)
    };
    if let Some(paths) = import_path(plan)? {
        c.env("LEAN_PATH", paths);
    }
    c.arg("--json").arg(&file);
    log(if plan.lake { "$ lake env lean --json <check file>" } else { "$ lean --json <check file>" });
    let o = exec(c, cancel, TIMEOUT, &mut |_| {})?;

    let mut found: BTreeMap<String, Finding> = BTreeMap::new();
    let mut source_error = None;
    for l in &o.lines {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(l) else {
            output += &format!("{l}\n");
            continue;
        };
        let data = v["data"].as_str().unwrap_or("").to_string();
        let sev = v["severity"].as_str().unwrap_or("");
        let ln = v["pos"]["line"].as_u64().unwrap_or(0) as usize;
        let msg = format!("{ln}: {sev}: {data}");
        log(&msg);
        output += &format!("{msg}\n");
        match at.get(&ln) {
            Some((d, axioms)) => {
                let f = found.entry(d.clone()).or_default();
                if sev == "error" {
                    f.error.get_or_insert(data);
                } else if *axioms {
                    if let Some(a) = parse_axioms(&data) {
                        f.axioms = a;
                        f.seen = true;
                    }
                } else {
                    f.ty = data.trim_start_matches('@').to_string();
                }
            }
            None if sev == "error" => {
                source_error.get_or_insert(format!("Lean reported an error at line {ln}: {data}"));
            }
            None => {}
        }
    }
    if let Some(e) = source_error {
        for d in &plan.decls {
            found.entry(d.clone()).or_default().error.get_or_insert(e.clone());
        }
    } else if !o.ok && found.values().all(|f| f.error.is_none()) {
        return Ok((fail_all("Lean exited with an error"), output));
    }
    Ok((found, output))
}

fn parse_axioms(msg: &str) -> Option<Vec<String>> {
    if msg.contains("does not depend on any axioms") {
        return Some(vec![]);
    }
    let i = msg.find("depends on axioms: [")? + "depends on axioms: [".len();
    let j = msg[i..].find(']')? + i;
    Some(msg[i..j].split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
}

// ---------------------------------------------------------------------------------------------
// Attestation: tells evidence produced by this tool on this machine from hand-written JSON.

/// Per-machine secret, created on first use outside any project.
pub fn machine_key() -> Vec<u8> {
    let path = fsx::config_dir().join("attestation.key");
    if let Ok(k) = std::fs::read(&path) {
        if k.len() >= 32 {
            return k;
        }
    }
    let k: Vec<u8> = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4(), uuid::Uuid::new_v4()]
        .iter()
        .flat_map(|u| u.as_bytes().to_vec())
        .collect();
    match fsx::atomic_write(&path, &k, &fsx::Expect::New, None) {
        Ok(_) => k,
        // Another process created it first, or the directory is read-only.
        Err(_) => std::fs::read(&path).unwrap_or(k),
    }
}

fn mac(e: &Evidence, key: &[u8]) -> String {
    use hmac::{Hmac, Mac};
    let mut e = e.clone();
    e.attestation.clear();
    let mut m = Hmac::<sha2::Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    m.update(serde_json::to_string(&serde_json::to_value(&e).unwrap_or_default()).unwrap_or_default().as_bytes());
    m.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect()
}
pub fn attest(e: &mut Evidence, key: &[u8]) {
    e.attestation = mac(e, key);
}
pub fn attested(e: &Evidence, key: &[u8]) -> bool {
    !e.attestation.is_empty() && e.attestation == mac(e, key)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scans_declarations_with_namespaces_and_comments() {
        let src = "import A.B\n/- theorem fake : x -/\nnamespace Foo\nsection\n@[simp] theorem bar (n : Nat) : n = n := rfl\nend\n-- lemma no\nprivate def hid := 1\nnoncomputable def baz.{u} := 1\nend Foo\ntheorem top: True := trivial\ndef s := \"theorem inner\"\n";
        let s = scan(src);
        let names: Vec<_> = s.iter().map(|s| (s.name.as_str(), s.line)).collect();
        assert_eq!(names, [("Foo.bar", 5), ("Foo.baz", 9), ("top", 11), ("s", 12)]);
    }
    #[test]
    fn rejects_injection_in_names() {
        for bad in ["a\n#eval 1", "a b", "", "a..b", "«x»", "a;b", "1a", "a-b"] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        for ok in ["Nat.add_comm", "foo'", "h₁", "αβ.x!"] {
            assert!(check_name(ok).is_ok(), "{ok}");
        }
    }
    #[test]
    fn parses_axiom_reports() {
        assert_eq!(parse_axioms("'X' does not depend on any axioms").unwrap().len(), 0);
        assert_eq!(parse_axioms("'X' depends on axioms: [propext,\n Quot.sound]").unwrap(), ["propext", "Quot.sound"]);
        assert!(parse_axioms("hello").is_none());
    }
    #[test]
    fn attestation_covers_every_field() {
        let mut e = Evidence { id: "ev-1".into(), declaration: "X".into(), outcome: Outcome::Failed, ..Default::default() };
        attest(&mut e, b"key");
        assert!(attested(&e, b"key") && !attested(&e, b"other"));
        e.outcome = Outcome::Verified;
        assert!(!attested(&e, b"key"));
    }
    #[test]
    fn finds_imports() {
        assert_eq!(imports("module\n-- c\npublic import A.B\nimport C\ndef import := 1"), ["A.B", "C"]);
    }
}
