//! Drives the real binary the way an external agent would.

use serde_json::Value;
use std::path::Path;
use std::process::Command;

fn run(dir: &Path, args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_mathres"))
        .args(args)
        .current_dir(dir)
        .env("MATHRES_CONFIG_DIR", dir.join("../config"))
        .output()
        .unwrap();
    (o.status.code().unwrap(), String::from_utf8(o.stdout).unwrap())
}
fn json(dir: &Path, args: &[&str]) -> (i32, Value) {
    let mut a = args.to_vec();
    a.push("--json");
    let (c, s) = run(dir, &a);
    (c, serde_json::from_str(&s).unwrap_or_else(|e| panic!("{args:?}: {e}: {s}")))
}

#[test]
fn agent_workflow() {
    let t = tempfile::tempdir().unwrap();
    let d = &t.path().join("proj");
    std::fs::create_dir(d).unwrap();
    assert_eq!(json(d, &["status"]).0, 2, "outside a project");
    assert_eq!(json(d, &["init", "--title", "P"]).1["agents_md"], "created");
    let (c, v) = json(d, &["add", "lemma", "--title", "Tail bound", "--statement", "$x<1$", "--depends-on", "def-a,hyp-b"]);
    assert_eq!((c, v["id"].as_str()), (0, Some("lem-tail-bound")));
    assert_eq!(json(d, &["validate"]).0, 1, "missing dependencies are errors");
    for (k, i) in [("definition", "def-a"), ("hypothesis", "hyp-b")] {
        assert_eq!(json(d, &["add", k, "--title", i, "--id", i]).0, 0);
    }
    assert_eq!(json(d, &["validate"]).1["ok"], true);
    assert_eq!(json(d, &["add", "lemma", "--title", "dup", "--id", "def-a"]).0, 2);
    assert_eq!(json(d, &["add", "lemma", "--title", "x", "--field", "nonsense=1"]).0, 2);

    assert_eq!(json(d, &["set", "lem-tail-bound", "math_status=proved", "tags=[\"t\"]"]).0, 0);
    assert_eq!(json(d, &["set", "lem-tail-bound", "math_status=verified"]).0, 2);
    assert_eq!(json(d, &["set", "lem-tail-bound", "id=other"]).0, 2);
    let s = json(d, &["status", "lem-tail-bound"]).1;
    assert_eq!((s["math_status"].as_str(), s["support"].as_str(), s["formal_status"].as_str()), (Some("proved"), Some("conditional"), Some("not_attempted")));

    let (_, v) = json(d, &["task", "add", "Do it", "--records", "lem-tail-bound", "--assignee", "agent"]);
    let id = v["id"].as_str().unwrap();
    assert_eq!(json(d, &["task", "update", id, "--status", "completed", "--note", "done", "--results", "lem-tail-bound"]).0, 0);
    let l = json(d, &["task", "list", "--status", "completed"]).1;
    assert_eq!(l[0]["id"], id);

    run(d, &["checkpoint", "c"]);
    json(d, &["set", "lem-tail-bound", "title=Better"]);
    let h = json(d, &["context", "--since", "c"]).1;
    assert_eq!(h["changes"][0]["id"], "lem-tail-bound");
    assert!(run(d, &["context", id, "--depth", "2"]).1.contains("def-a"));
    assert_eq!(json(d, &["graph"]).1["nodes"].as_array().unwrap().len(), 3);
    assert!(run(d, &["graph", "--format", "dot"]).1.starts_with("digraph"));
    assert_eq!(json(d, &["search", "type:lemma"]).1[0]["id"], "lem-tail-bound");
    assert!(json(d, &["schema", "task"]).1["properties"]["acceptance"].is_object());
    let events = std::fs::read_dir(d.join(".mathres/journal/events")).unwrap().count();
    assert_eq!(events, 1, "changes were journaled");
}

#[test]
fn verification_needs_explicit_approval() {
    let t = tempfile::tempdir().unwrap();
    let d = &t.path().join("proj");
    std::fs::create_dir(d).unwrap();
    run(d, &["init"]);
    std::fs::write(d.join("A.lean"), "theorem a : True := trivial\n").unwrap();
    json(d, &["add", "lemma", "--title", "a", "--field", "lean=[\"a\"]"]);
    let (c, v) = json(d, &["verify"]);
    assert_eq!((c, v["approval_required"].as_bool()), (3, Some(true)));
    assert_eq!(v["plans"][0]["declarations"][0], "a");
    assert_eq!(std::fs::read_dir(d.join(".mathres/verification")).unwrap().count(), 0);
}

#[test]
fn bundled_demo_project_is_clean() {
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/collatz-demo");
    let t = tempfile::tempdir().unwrap();
    let d = t.path().join("x");
    std::fs::create_dir(&d).unwrap();
    let (c, v) = json(&d, &["-p", demo.to_str().unwrap(), "validate"]);
    assert_eq!((c, v["errors"].as_u64(), v["warnings"].as_u64()), (0, Some(0), Some(0)), "{v}");
    let s = json(&d, &["-p", demo.to_str().unwrap(), "status"]).1;
    assert!(s["title"].as_str().unwrap().contains("synthetic"));
}
