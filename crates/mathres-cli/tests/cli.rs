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
fn unlocks_summary_reports_new_routes_parked_work_and_connections() {
    use mathres_core::{application, Expect, Node, NodeType, Project, Record};
    let temp = tempfile::tempdir().unwrap();
    let d = temp.path();
    assert_eq!(run(d, &["init", "--title", "Unlocks"]).0, 0);
    let project = Project::open(d).unwrap();
    for (id, title, statement, dependencies) in [
        ("lem-bound", "Uniform radius bound", "Uniform radius for expanding collars.", vec![]),
        ("lem-goal", "Main route", "The main target.", vec!["lem-bound".into()]),
        ("lem-related", "Uniform radius estimate", "An estimate on other collars.", vec![]),
    ] {
        project.save_record(&Record::Node(Node {
            id: id.into(), title: title.into(), statement: statement.into(), kind: NodeType::Lemma, depends_on: dependencies, ..Default::default()
        }), None, &Expect::New).unwrap();
    }
    let edge = application::propose("edge-test".into(), "lem-bound", "lem-goal", "Compare normalization.").unwrap();
    project.save_record(&Record::Edge(edge), None, &Expect::New).unwrap();
    let started = json(d, &["run", "start", "--title", "Prove the bound"]).1;
    let id = started["id"].as_str().unwrap();
    assert_eq!(json(d, &["run", "log", id, "--title", "Park alternate route", "--blocked-by", "lem-bound"]).0, 0);
    assert_eq!(json(d, &["set", "lem-bound", "math_status=proved"]).0, 0);
    let result = json(d, &["summary", "--since-run", id, "--target", "lem-bound"]).1;
    let report = &result["report"];
    assert_eq!(report["ready"][0]["route"]["target"], "lem-goal");
    assert_eq!(report["ready"][0]["improved_prerequisites"][0], "lem-bound");
    assert_eq!(report["parked"][0]["title"], "Park alternate route");
    assert_eq!(report["possible_applications"][0]["rationale"], "Compare normalization.");
    assert_eq!(report["prerequisites"]["target"], "lem-bound");
    assert_eq!(report["established_results"][0]["suggested_connections"][0]["record"], "lem-related");
    assert_eq!(report["established_results"][0]["newly_established"], true);
    assert_eq!(json(d, &["unlocks", "--snapshot"]).1["support"]["lem-bound"], "unconditional");
}

#[test]
fn agent_task_queue_tracks_multiline_work_and_rejects_stale_completion() {
    let temp = tempfile::tempdir().unwrap();
    let d = temp.path();
    assert_eq!(run(d, &["init", "--title", "Queue test"]).0, 0);
    let p = mathres_core::Project::open(d).unwrap();
    let task = mathres_core::agent_tasks::publish(&p, mathres_core::agent_tasks::Brief {
        title: "Document the example".into(), objective: "Explain the main command.".into(),
        paths: vec!["docs/example.md".into()], constraints: "Keep the example offline.".into(),
        acceptance: "The example and its verification are recorded.".into(),
        context: "# Handoff\n\nRead the worked example.".into(),
    }).unwrap();
    let id = task.id.as_str();
    let listed = json(d, &["agent-task", "list", "--status", "ready"]).1;
    assert_eq!(listed[0]["id"], id);
    assert_eq!(json(d, &["agent-task", "show", id]).1["brief"]["paths"][0], "docs/example.md");
    assert_eq!(json(d, &["agent-task", "show", id]).1["brief"]["context"], "# Handoff\n\nRead the worked example.");
    assert!(run(d, &["agent-task", "show", id]).1.contains("Read the worked example."));
    assert_eq!(json(d, &["agent-task", "start", id, "--expect-revision", "0"]).1["status"], "in_progress");
    assert_eq!(json(d, &["agent-task", "complete", id, "--expect-revision", "0"]).0, 2);
    assert_eq!(json(d, &["agent-task", "complete", id, "--remaining", "Need proof"]).0, 2);
    let path = d.join("notes.md");
    let words = "First line\r\nSecond line → checked\r\n";
    let bytes = [0xff, 0xfe].into_iter().chain(words.encode_utf16().flat_map(u16::to_le_bytes)).collect::<Vec<_>>();
    std::fs::write(&path, bytes).unwrap();
    let blocked = json(d, &["agent-task", "block", id, "--remaining", "Need example output", "--notes-file", path.to_str().unwrap()]).1;
    assert_eq!(blocked["updates"][1]["notes"], "First line\nSecond line → checked\n");
    std::fs::create_dir_all(d.join("docs")).unwrap();
    std::fs::write(d.join("docs/example.md"), "# Example\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mathres"))
        .current_dir(d)
        .args(["agent-task", "complete", id, "--expect-revision", "2", "--work", "docs/example.md",
            "--verified", "Checked the example", "--follow-up", "Optional: add a second example", "--notes-file", "-", "--json"])
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    use std::io::Write;
    child.stdin.take().unwrap().write_all(b"Done\nReviewed\n").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let completed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(completed["status"], "complete");
    assert_eq!(completed["updates"][2]["notes"], "Done\nReviewed\n");
    assert_eq!(completed["updates"][2]["work"], "docs/example.md");
    assert!(std::fs::read_to_string(d.join("AGENTS.md")).unwrap().contains("mathres agent-task show ID"));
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
fn experiment_replay_previews_then_captures_and_compares_outputs() {
    let temp = tempfile::tempdir().unwrap();
    let d = temp.path();
    assert_eq!(run(d, &["init", "--title", "Replay test"]).0, 0);
    let project = mathres_core::Project::open(d).unwrap();
    let argv = if cfg!(windows) {
        vec!["cmd.exe", "/d", "/c", "echo result>out.txt"]
    } else {
        vec!["sh", "-c", "printf 'result\\n' > out.txt"]
    };
    let mut experiment = mathres_core::Experiment {
        id: "exp-replay".into(), title: "Replay".into(), outputs: vec!["out.txt".into()],
        seeds: vec![serde_json::json!(7)], ..Default::default()
    };
    mathres_core::reproduction::set_recipe(&mut experiment.extra, &mathres_core::reproduction::Recipe {
        argv: argv.into_iter().map(str::to_owned).collect(), ..Default::default()
    });
    project.save_record(&mathres_core::Record::Experiment(experiment), None, &mathres_core::Expect::New).unwrap();
    let (code, plan) = json(d, &["replay", "exp-replay"]);
    assert_eq!((code, plan["approval_required"].as_bool()), (3, Some(true)));
    assert!(!d.join("out.txt").exists());
    let (code, first) = json(d, &["replay", "exp-replay", "--yes"]);
    assert_eq!(code, 0, "{first}");
    assert_eq!(first["outputs"]["out.txt"]["text"].as_str().unwrap().trim(), "result");
    assert!(first["before"]["out.txt"].is_null());
    let (_, second) = json(d, &["replay", "exp-replay", "--yes"]);
    assert_eq!(second["before"]["out.txt"]["hash"], first["outputs"]["out.txt"]["hash"]);
    assert_eq!(second["seeds"], serde_json::json!([7]));
    assert_eq!(json(d, &["replay", "exp-replay", "--history"]).1.as_array().unwrap().len(), 2);
}

#[test]
fn research_run_workflow() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    assert_eq!(run(d, &["init", "--title", "Research"]).0, 0);
    // Existing projects may have no runs directory.
    std::fs::remove_dir(d.join(".mathres/runs")).unwrap();
    assert_eq!(json(d, &["run", "list"]).1, serde_json::json!([]));
    assert_eq!(json(d, &["run", "start", "--title", "  "]).0, 2);
    let (_, started) = json(d, &["run", "start", "--title", "Try a bound", "--description", "Compare two methods"]);
    let id = started["id"].as_str().unwrap();
    assert_eq!(json(d, &["run", "list"]).1[0]["status"], "running");
    let (_, event) = json(d, &["run", "log", id, "--title", "Start with the direct bound", "--actor", "Agent",
        "--record", "conj-target", "--changed-record", "lem-bound", "--changed-record", "lem-bound"]);
    assert_eq!(event["record"], "conj-target");
    assert_eq!(event["changed_records"], serde_json::json!(["lem-bound"]));
    assert_eq!(json(d, &["run", "log", id, "--title", "Invalid", "--parent", "elsewhere"]).0, 2);
    let parent = event["id"].as_str().unwrap();
    for branch in ["Use a comparison", "Try induction"] {
        assert_eq!(json(d, &["run", "log", id, "--title", branch, "--parent", parent]).1["parent"], parent);
    }
    assert_eq!(json(d, &["run", "edit", id, "--title", "Compare bounds"]).1["description"], "Compare two methods");
    let stopped = json(d, &["run", "stop", id, "--outcome", "Compared both methods", "--next", "Prove the bound"]).1;
    assert!(stopped["stopped_at"].is_string());
    assert_eq!(stopped["wrap_up"]["next"], "Prove the bound");
    assert_eq!(json(d, &["run", "log", id, "--title", "Too late"]).0, 2);
    assert_eq!(json(d, &["run", "show", id]).1["events"].as_array().unwrap().len(), 3);
    assert_eq!(json(d, &["run", "show", id]).1["events"][0]["changed_records"], serde_json::json!(["lem-bound"]));
    let day = mathres_core::runs::local_date(started["started_at"].as_str().unwrap());
    assert!(json(d, &["run", "day", &day]).1["activity"].as_array().unwrap().iter().any(|row| {
        row["run_id"] == id && row["title"] == "Run started"
    }));
    assert_eq!(json(d, &["run", "day", "2026-02-30"]).0, 2);
    assert!(std::fs::read_to_string(d.join("AGENTS.md")).unwrap().contains("mathres run log"));
}

#[test]
fn share_bundle_stages_only_selected_files_and_reports_credentials() {
    let temporary = tempfile::tempdir().unwrap();
    let project = temporary.path().join("project");
    let export = temporary.path().join("export");
    let zip = temporary.path().join("export.zip");
    std::fs::create_dir(&project).unwrap();
    assert_eq!(run(&project, &["init", "--title", "Bundle demo"]).0, 0);
    let scripts = project.join("scripts");
    std::fs::create_dir(&scripts).unwrap();
    std::fs::write(scripts.join("check.cpp"), "int main() { return 0; }\n").unwrap();
    let input = project.join("input.csv");
    std::fs::write(&input, "n\n1\n").unwrap();
    let p = mathres_core::Project::open(&project).unwrap();
    let mut assertion = mathres_core::Node {
        id: "lem-recipe".into(), title: "Check the assertion".into(), kind: mathres_core::NodeType::Lemma, ..Default::default()
    };
    mathres_core::reproduction::set_recipe(&mut assertion.extra, &mathres_core::reproduction::Recipe {
        command: "python check.py input.csv".into(), directory: ".".into(),
        expected: "One successful check".into(), inputs: vec!["input.csv".into()],
        ..Default::default()
    });
    p.save_record(&mathres_core::Record::Node(assertion), None, &mathres_core::Expect::New).unwrap();
    std::fs::write(project.join(".env"), "API_KEY=fake-local-token-value\n").unwrap();
    let output = export.to_str().unwrap();
    let (code, review) = json(&project, &["bundle", output, "--minimum", "--include", "scripts", "--include", ".env"]);
    assert_eq!(code, 1);
    assert!(!export.exists());
    assert!(review["review"]["findings"].as_array().unwrap().iter().any(|finding| finding["path"] == ".env"));
    assert!(!review.to_string().contains("fake-local-token-value"));
    assert_eq!(json(&project, &["bundle", output, "--minimum", "--include", "scripts"]).0, 0);
    assert!(export.join("AGENTS.md").is_file());
    assert!(export.join("scripts/check.cpp").is_file());
    assert!(export.join("input.csv").is_file());
    let guide = std::fs::read_to_string(export.join("MATHLEDGER-SHARE.md")).unwrap();
    assert!(guide.contains("python check.py input.csv"));
    assert!(guide.contains("One successful check"));
    assert!(!export.join(".env").exists());
    assert_eq!(json(&export, &["validate"]).1["ok"], true);
    assert_eq!(json(&project, &["bundle", zip.to_str().unwrap(), "--minimum"]).0, 0);
    let archive = std::fs::read(zip).unwrap();
    assert!(archive.starts_with(b"PK\x03\x04"));
    assert!(archive.windows(b"project.mathres".len()).any(|window| window == b"project.mathres"));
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
