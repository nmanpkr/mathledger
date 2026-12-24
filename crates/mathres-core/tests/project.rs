//! End-to-end tests of storage, indexing, analysis and synchronization on real temporary projects.

use mathres_core::context::{self, Detail, Options};
use mathres_core::fsx::{self, Expect};
use mathres_core::graph::Support;
use mathres_core::insight;
use mathres_core::project::AgentsFile;
use mathres_core::sync::{merge3, Watcher};
use mathres_core::validate::{validate, Diagnostic, Severity};
use mathres_core::*;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::sync::Once;
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// Keep tests away from the user's real configuration.
fn isolate() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let d = std::env::temp_dir().join(format!("mathres-test-config-{}", std::process::id()));
        std::env::set_var("MATHRES_CONFIG_DIR", d);
    });
}

struct Fx {
    d: TempDir,
    p: Project,
}
impl Fx {
    fn new() -> Fx {
        isolate();
        let d = tempfile::tempdir().unwrap();
        let (p, _) = Project::init(d.path(), "Test", "").unwrap();
        Fx { d, p }
    }
    fn raw(&self, rel: &str, text: &str) {
        let f = self.p.root.join(rel);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, text).unwrap();
    }
    /// Plain file write, as an external agent would do it.
    fn node(&self, v: Value) {
        self.raw(&format!(".mathres/nodes/{}.json", v["id"].as_str().unwrap()), &v.to_string());
    }
    fn n(&self, id: &str, status: &str, deps: &[&str]) {
        self.node(json!({"id": id, "type": "lemma", "title": id, "math_status": status, "depends_on": deps}));
    }
    fn edge(&self, id: &str, from: &str, kind: &str, to: &str) {
        self.raw(&format!(".mathres/edges/{id}.json"), &json!({"id": id, "from": from, "kind": kind, "to": to}).to_string());
    }
    fn load(&self) -> (Index, Analysis) {
        let ix = Index::load(&self.p);
        let an = Analysis::build(&ix);
        (ix, an)
    }
    fn diag(&self) -> Vec<Diagnostic> {
        let (ix, an) = self.load();
        validate(&self.p, &ix, &an)
    }
}
fn has(d: &[Diagnostic], code: &str, about: &str) -> bool {
    d.iter().any(|d| d.code == code && (d.record == about || d.file.contains(about)))
}

// --- Project initialization and serialization ----------------------------------------------------

#[test]
fn init_creates_structure_and_never_touches_existing_files() {
    isolate();
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("AGENTS.md"), "mine\n").unwrap();
    fs::write(d.path().join("lean-toolchain"), "leanprover/lean4:v4.0.0\n").unwrap();
    let (p, a) = Project::init(d.path(), "T", "desc").unwrap();
    assert_eq!(a, AgentsFile::LeftUntouched);
    assert_eq!(fs::read_to_string(d.path().join("AGENTS.md")).unwrap(), "mine\n");
    assert!(p.manifest.lean.is_some());
    for s in project::SUBDIRS {
        assert!(d.path().join(".mathres").join(s).is_dir());
    }
    assert!(Project::init(d.path(), "again", "").is_err());
    // Opening works through the directory and through the manifest file.
    assert_eq!(Project::open(&d.path().join("project.mathres")).unwrap().manifest, Project::open(d.path()).unwrap().manifest);

    p.install_agents_section().unwrap();
    p.install_agents_section().unwrap();
    let t = fs::read_to_string(d.path().join("AGENTS.md")).unwrap();
    assert!(t.starts_with("mine\n") && t.matches("mathres:begin").count() == 1);

    let agents = d.path().join("AGENTS.md");
    let prefix = "Custom instructions  \r\n\r\n";
    let suffix = "\r\n\r\n## Local checks\r\nUse the workspace scripts.  \r\n";
    fs::write(&agents, format!("{prefix}<!-- mathres:begin -->\r\nOld workflow\r\n<!-- mathres:end -->{suffix}")).unwrap();
    p.install_agents_section().unwrap();
    let refreshed = fs::read_to_string(&agents).unwrap();
    assert_eq!(refreshed, format!("{prefix}{}{suffix}", project::agents_section().trim_end()));
    for command in ["mathres run log", "mathres summary --target", "mathres agent-task show", "mathres replay ID", "mathres bundle TARGET"] {
        assert!(refreshed.contains(command));
    }
    fs::write(&agents, prefix).unwrap();
    p.install_agents_section().unwrap();
    assert_eq!(fs::read_to_string(&agents).unwrap(), format!("{prefix}{}", project::agents_section()));

    // The protocol is refreshed while unedited, kept once edited, and replaced (with a backup) if it predates the record.
    let protocol = d.path().join(".mathres/AGENT_PROTOCOL.md");
    assert_eq!(fs::read_to_string(&protocol).unwrap(), project::protocol_text());
    assert_eq!(p.install_agents_section().unwrap(), project::ProtocolRefresh::Unchanged);
    let current = project::protocol_text();
    let (first, body) = current.split_once('\n').unwrap();
    fs::write(&protocol, format!("{first}\n{}", body.replace("## Notation", "## Notation (old)"))).unwrap();
    fs::write(&protocol, fs::read_to_string(&protocol).unwrap().replacen(&first[first.len() - 70..], &format!("{} -->", mathres_core::fsx::hash(body.replace("## Notation", "## Notation (old)").as_bytes())), 1)).unwrap();
    assert_eq!(p.install_agents_section().unwrap(), project::ProtocolRefresh::Updated, "an older, unedited version is refreshed");
    fs::write(&protocol, project::protocol_text() + "\nMy own rule.\n").unwrap();
    assert_eq!(p.install_agents_section().unwrap(), project::ProtocolRefresh::KeptEdited);
    assert!(fs::read_to_string(&protocol).unwrap().ends_with("My own rule.\n"));
    fs::write(&protocol, "# Protocol from an earlier version\n").unwrap();
    assert_eq!(p.install_agents_section().unwrap(), project::ProtocolRefresh::Updated);
    assert_eq!(fs::read_to_string(&protocol).unwrap(), project::protocol_text());
}

#[test]
fn records_round_trip_and_preserve_unknown_fields() {
    let src = json!({"id": "thm-a", "type": "theorem", "title": "A", "statement": "$\\int f$", "math_status": "conditional",
        "strategies": [{"id": "s", "requires": ["x", {"any": ["y", {"all": ["z", "w"]}]}]}],
        "lean": ["A.b", {"decl": "C.d", "file": "C.lean", "correspondence": "faithful"}],
        "failure": {"target": "x"}, "x_custom": {"keep": [1, null]}, "future_field": ""});
    let r = Record::parse(RecordKind::Node, &src.to_string()).unwrap();
    let again = Record::parse(RecordKind::Node, &r.to_json()).unwrap();
    assert_eq!(r, again);
    let v = again.to_value();
    assert_eq!(v["x_custom"], src["x_custom"]);
    assert_eq!(v["future_field"], "");
    assert_eq!(v["strategies"], src["strategies"]);
    assert_eq!(v["lean"], src["lean"]);
    assert!(v.get("proof").is_none(), "empty fields are omitted");
}

#[test]
fn schema_validation_gives_actionable_messages() {
    let e = |k, v: Value| Record::from_value(k, v).unwrap_err();
    assert!(e(RecordKind::Node, json!({"id": "a", "title": "t"})).contains("`type`"));
    assert!(e(RecordKind::Node, json!({"id": "a", "type": "lemma", "title": "t", "math_status": "provd"})).contains("proved"));
    assert!(e(RecordKind::Node, json!({"id": "../a", "type": "lemma", "title": "t"})).contains("identifier"));
    assert!(e(RecordKind::Edge, json!({"id": "e", "from": "a", "to": "b"})).contains("`kind`"));
    assert!(Record::parse(RecordKind::Task, "{").unwrap_err().contains("invalid JSON"));
    for (name, s) in schema::all() {
        assert!(s["properties"].is_object(), "{name}");
    }
    assert_eq!(schema::for_kind(RecordKind::Node)["required"], json!(["id", "type", "title"]));
}

#[test]
fn protocol_examples_are_valid_records() {
    // Every complete JSON example in the agent guide must parse, so the guide cannot drift.
    let mut seen = 0;
    for block in AGENT_PROTOCOL.split("```json").skip(1) {
        let text = block.split("```").next().unwrap();
        let Ok(v) = serde_json::from_str::<Value>(text) else { continue };
        let kind = if v["id"].as_str().unwrap().starts_with("task-") { RecordKind::Task } else { RecordKind::Node };
        let r = Record::from_value(kind, v).unwrap();
        assert!(r.extra().is_empty(), "undocumented fields in example: {:?}", r.extra());
        seen += 1;
    }
    assert_eq!(seen, 3);
}

#[test]
fn migration_upgrades_old_projects_and_keeps_originals() {
    let f = Fx::new();
    let mut m: Value = serde_json::from_str(&fs::read_to_string(f.p.root.join("project.mathres")).unwrap()).unwrap();
    m["schema_version"] = json!(0);
    f.raw("project.mathres", &m.to_string());
    f.raw(".mathres/nodes/a.json", r#"{"id":"a","kind":"theorem","title":"A","status":"proved","dependencies":["b"],"x_n":1}"#);
    f.raw(".mathres/edges/e.json", r#"{"id":"e","type":"implies","source":"a","target":"b"}"#);
    f.raw(".mathres/nodes/bad.json", "{oops");
    let mut p = Project::open(f.d.path()).unwrap();
    assert!(p.needs_migration());
    assert_eq!(p.migrate().unwrap(), 2);
    assert_eq!(p.migrate().unwrap(), 0);
    let p = Project::open(f.d.path()).unwrap();
    assert!(!p.needs_migration());
    let ix = Index::load(&p);
    let a = ix.node("a").unwrap();
    assert_eq!((a.kind, a.math_status, a.depends_on.len()), (NodeType::Theorem, MathStatus::Proved, 1));
    assert_eq!(a.extra["x_n"], 1);
    assert!(p.meta().join("cache/migration-v0/nodes/a.json").is_file());
    assert_eq!(fs::read_to_string(p.meta().join("nodes/bad.json")).unwrap(), "{oops");

    m["schema_version"] = json!(99);
    f.raw("project.mathres", &m.to_string());
    assert!(matches!(Project::open(f.d.path()), Err(Error::NewerSchema { found: 99, .. })));
}

// --- Dependency analysis -------------------------------------------------------------------------

#[test]
fn support_propagates_only_through_established_records() {
    let f = Fx::new();
    f.node(json!({"id": "d", "type": "definition", "title": "d"}));
    f.node(json!({"id": "h", "type": "hypothesis", "title": "h"}));
    f.n("a", "proved", &["d"]);
    f.n("b", "open", &["a"]);
    f.n("c", "proved", &["a", "b"]);
    f.n("onhyp", "proved", &["a", "h"]);
    f.n("cond", "conditional", &["a"]);
    f.n("usescond", "proved", &["cond"]);
    f.n("ghost", "proved", &["nowhere"]);
    let (ix, an) = f.load();
    assert_eq!(an.support_of("a"), Support::Unconditional);
    assert_eq!(an.support_of("c"), Support::Unresolved);
    assert_eq!(an.support_of("onhyp"), Support::Conditional);
    assert_eq!(an.support_of("usescond"), Support::Conditional);
    assert_eq!(an.support_of("ghost"), Support::Unresolved);
    // "proved" resting on something open must not be shown green.
    assert_eq!(ix.node("c").unwrap().tone(an.unconditional("c")), Tone::Yellow);
    assert_eq!(ix.node("a").unwrap().tone(an.unconditional("a")), Tone::Green);
    let d = f.diag();
    assert!(has(&d, "proved_with_open_dependencies", "c"));
    assert!(has(&d, "missing_reference", "ghost"));
    assert_eq!(an.missing.len(), 1);
    assert_eq!(an.downstream[an.idx("a").unwrap()], 5);
    assert_eq!(an.bottlenecks(9).len(), 3, "h, cond and b each still hold something up");
}

#[test]
fn logical_cycles_are_errors_but_relationship_cycles_are_fine() {
    let f = Fx::new();
    f.n("a", "proved", &["b"]);
    f.n("b", "proved", &["c"]);
    f.n("c", "proved", &[]);
    f.edge("e1", "c", "requires", "a");
    f.n("x", "proved", &[]);
    f.n("y", "proved", &[]);
    f.edge("e2", "x", "implies", "y");
    f.edge("e3", "y", "implies", "x");
    let (_, an) = f.load();
    assert_eq!(an.cycles.len(), 1);
    assert_eq!(an.cycles[0].len(), 3);
    assert!(an.topological().is_none());
    // Members of a circular argument never support each other, whatever their status says.
    assert_eq!(an.support_of("a"), Support::Unresolved);
    assert_eq!(an.support_of("x"), Support::Unconditional);
    assert!(f.diag().iter().any(|d| d.code == "logical_cycle" && d.severity == Severity::Error));
    fs::remove_file(f.p.root.join(".mathres/edges/e1.json")).unwrap();
    let (_, an) = f.load();
    let order: Vec<&str> = an.topological().unwrap().into_iter().map(|i| an.id(i).to_string().leak() as &str).collect();
    let pos = |s| order.iter().position(|x| *x == s).unwrap();
    assert!(pos("c") < pos("b") && pos("b") < pos("a"));
}

#[test]
fn and_or_strategies_are_not_simultaneous_requirements() {
    let f = Fx::new();
    f.n("p1", "proved", &[]);
    f.n("p2", "open", &[]);
    f.n("p3", "open", &[]);
    f.n("base", "open", &[]);
    let t = |s1: &str| {
        json!({"id": "t", "type": "theorem", "title": "t", "math_status": "proved", "strategies": [
            {"id": "s1", "status": s1, "requires": ["p1"]},
            {"id": "s2", "requires": ["p2", {"any": ["p1", "p3"]}]},
            {"id": "s3", "status": "failed", "requires": ["p3"]}]})
    };
    f.node(t("open"));
    let (_, an) = f.load();
    assert_eq!(an.support_of("t"), Support::Unconditional, "one complete route is enough");

    f.node(t("abandoned"));
    let (_, an) = f.load();
    assert_eq!(an.support_of("t"), Support::Unresolved);
    let fr = an.frontier("t").unwrap();
    assert!(fr.mandatory.is_empty(), "alternatives must not be reported as mandatory");
    let routes = &fr.groups[0].routes;
    assert_eq!(routes.iter().map(|r| r.live).collect::<Vec<_>>(), [false, true, false]);
    let ids: Vec<_> = routes[1].items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["p2"], "the nested any-group is satisfied by p1");
    assert!(routes[1].nested.is_empty());

    // Mandatory dependencies apply on top of any strategy.
    let mut v = t("open");
    v["depends_on"] = json!(["base"]);
    f.node(v);
    let (_, an) = f.load();
    assert_eq!(an.support_of("t"), Support::Unresolved);
    assert_eq!(an.frontier("t").unwrap().mandatory[0].id, "base");
}

#[test]
fn attached_proofs_are_alternative_routes() {
    let f = Fx::new();
    f.node(json!({"id": "t", "type": "theorem", "title": "t", "math_status": "proved"}));
    f.node(json!({"id": "bad", "type": "proof", "title": "bad", "math_status": "failed_approach", "failure": {"target": "t"}}));
    f.node(json!({"id": "good", "type": "proof", "title": "good", "math_status": "proved"}));
    f.edge("e1", "bad", "proves", "t");
    assert_eq!(f.load().1.support_of("t"), Support::Unresolved);
    f.edge("e2", "good", "proves", "t");
    let (ix, an) = f.load();
    assert_eq!(an.support_of("t"), Support::Unconditional);
    assert_eq!(ix.node("t").unwrap().math_status, MathStatus::Proved, "a failed attempt leaves the target alone");
}

#[test]
fn cycles_through_alternatives_are_only_warnings() {
    let f = Fx::new();
    f.n("l", "open", &["t"]);
    f.node(json!({"id": "t", "type": "theorem", "title": "t", "strategies": [{"id": "s", "requires": ["l"]}]}));
    let (_, an) = f.load();
    assert!(an.cycles.is_empty());
    assert_eq!(an.soft_cycles.len(), 1);
    assert!(f.diag().iter().any(|d| d.code == "strategy_cycle" && d.severity == Severity::Warning));
}

#[test]
fn frontier_survives_long_chains() {
    let f = Fx::new();
    for i in 0..5000 {
        let d = format!("n{}", i + 1);
        f.n(&format!("n{i}"), "proved", if i < 4999 { std::slice::from_ref(&d).iter().map(|s| s.as_str()).collect::<Vec<_>>() } else { vec![] }.as_slice());
    }
    f.n("n4999", "open", &[]);
    let (_, an) = f.load();
    let fr = an.frontier("n0").unwrap();
    assert!(!fr.truncated);
    assert_eq!(fr.mandatory.len(), 1);
    assert!(fr.mandatory[0].ready && fr.mandatory[0].id == "n4999");
}

#[test]
fn evidence_never_counts_as_proof() {
    let f = Fx::new();
    f.node(json!({"id": "num", "type": "numerical_observation", "title": "n", "math_status": "proved"}));
    f.node(json!({"id": "cert", "type": "computational_certificate", "title": "c", "math_status": "proved"}));
    f.node(json!({"id": "icert", "type": "computational_certificate", "title": "c", "math_status": "proved", "rigor": "interval_certified"}));
    f.n("a", "proved", &["num"]);
    f.n("b", "proved", &["cert"]);
    f.n("c", "proved", &["icert"]);
    let (ix, an) = f.load();
    assert_eq!(an.support_of("a"), Support::Unresolved);
    assert_eq!(an.support_of("b"), Support::Unresolved);
    assert_eq!(an.support_of("c"), Support::Unconditional);
    assert_eq!(ix.node("num").unwrap().tone(true), Tone::Purple);
    let d = f.diag();
    assert!(has(&d, "observation_marked_proved", "num") && has(&d, "heuristic_marked_proved", "cert"));
}

#[test]
fn obligations_collect_attempts_obstructions_and_tasks() {
    let f = Fx::new();
    f.n("gap", "open", &[]);
    f.node(json!({"id": "goal", "type": "theorem", "title": "goal", "depends_on": ["gap"]}));
    f.node(json!({"id": "try", "type": "proof_strategy", "title": "try", "math_status": "failed_approach", "failure": {"target": "gap", "counterexample": "cex"}}));
    f.node(json!({"id": "cex", "type": "counterexample", "title": "cex", "math_status": "proved"}));
    f.node(json!({"id": "cex-candidate", "type": "counterexample", "title": "Candidate",
        "x_counterexample": {"targets": ["goal", "gap"], "specimen": "unit disk", "calculation": "boundary equality"}}));
    f.node(json!({"id": "obs", "type": "obstruction", "title": "obs"}));
    f.edge("e", "obs", "blocks", "gap");
    f.raw(".mathres/tasks/tk.json", r#"{"id":"tk","title":"tk","status":"active","records":["gap"]}"#);
    let mut m = f.p.manifest.clone();
    m.objectives = vec![Objective { title: "g".into(), record: "goal".into(), ..Default::default() }];
    let (ix, an) = f.load();
    let o = insight::obligations(&m, &ix, &an);
    let g = o.iter().find(|o| o.id == "gap").unwrap();
    assert_eq!((g.objectives.as_slice(), g.needed_by.as_slice()), (&["goal".to_string()][..], &["goal".to_string()][..]));
    assert_eq!((&g.attempts[0], &g.obstructions[0], &g.counterexamples[0], &g.tasks[0].0), (&"try".into(), &"obs".into(), &"cex".into(), &"tk".into()));
    assert!(g.ready && !o.iter().find(|o| o.id == "goal").unwrap().ready);
    assert!(g.counterexamples.iter().any(|id| id == "cex-candidate"));
    assert_eq!(ix.node("goal").unwrap().math_status, MathStatus::Open);
    let obstructions = insight::obstruction_map(&ix);
    let candidate = obstructions.iter().find(|row| row.id == "cex-candidate").unwrap();
    assert_eq!(candidate.target, "goal");
    assert_eq!(candidate.affects, [(EdgeKind::RelatedTo, "gap".into())]);
}

// --- Index integrity -----------------------------------------------------------------------------

/// After any sequence of incremental updates the index must equal one built from scratch.
fn assert_same_as_rebuild(p: &Project, ix: &Index) {
    let fresh = Index::load(p);
    let dump = |ix: &Index| {
        let mut b: Vec<_> = ix.all_targets().map(|(t, m)| format!("{t}: {m:?}")).collect();
        b.sort();
        (ix.records().map(|r| r.to_json()).collect::<Vec<_>>(), b, ix.docs.keys().cloned().collect::<Vec<_>>())
    };
    assert_eq!(dump(ix), dump(&fresh));
}
fn touch(p: &Project, ix: &mut Index, rels: &[&str]) -> index::Delta {
    ix.apply(rels.iter().filter_map(|r| index::parse_file(p, &lean::machine_key(), r)).collect())
}

#[test]
fn incremental_updates_match_a_full_rebuild() {
    let f = Fx::new();
    f.n("a", "open", &["b"]);
    f.n("b", "open", &[]);
    let (mut ix, _) = f.load();
    f.n("a", "proved", &["c"]);
    f.n("c", "open", &["a"]);
    f.raw(".mathres/proofs/a.md", "uses [[b]]");
    touch(&f.p, &mut ix, &[".mathres/nodes/a.json", ".mathres/nodes/c.json", ".mathres/proofs/a.md"]);
    assert_same_as_rebuild(&f.p, &ix);
    assert_eq!(ix.backlinks("b").count(), 1, "old dependency dropped, proof mention added");
    fs::remove_file(f.p.root.join(".mathres/nodes/c.json")).unwrap();
    f.raw(".mathres/proofs/a.md", "nothing");
    let d = touch(&f.p, &mut ix, &[".mathres/nodes/c.json", ".mathres/proofs/a.md"]);
    assert!(d.ids.contains("c"));
    assert_same_as_rebuild(&f.p, &ix);
    let rev = ix.revision;
    touch(&f.p, &mut ix, &[".mathres/nodes/a.json"]);
    assert_eq!(ix.revision, rev, "unchanged content is a no-op");
}

#[test]
fn malformed_records_keep_their_last_valid_version() {
    let f = Fx::new();
    f.n("a", "proved", &[]);
    let (mut ix, _) = f.load();
    f.raw(".mathres/nodes/a.json", "{\"id\": \"a\", \"type\": ");
    touch(&f.p, &mut ix, &[".mathres/nodes/a.json"]);
    assert_eq!(ix.node("a").unwrap().math_status, MathStatus::Proved);
    let e = ix.entry("a").unwrap();
    assert!(e.error.as_ref().unwrap().contains("invalid JSON"));
    let d = validate(&f.p, &ix, &Analysis::build(&ix));
    assert!(d.iter().any(|d| d.code == "invalid_file" && d.message.contains("last valid")));
    // Restoring the original bytes clears the error.
    f.n("a", "proved", &[]);
    touch(&f.p, &mut ix, &[".mathres/nodes/a.json"]);
    assert!(ix.entry("a").unwrap().error.is_none());
}

#[test]
fn duplicate_ids_are_reported_and_resolve_when_one_goes_away() {
    let f = Fx::new();
    f.n("a", "open", &[]);
    f.raw(".mathres/nodes/sub/copy.json", r#"{"id":"a","type":"theorem","title":"copy","depends_on":["z"]}"#);
    let (mut ix, _) = f.load();
    assert!(has(&f.diag(), "duplicate_id", "a"));
    assert_eq!(ix.node("a").unwrap().kind, NodeType::Lemma);
    fs::remove_file(f.p.root.join(".mathres/nodes/a.json")).unwrap();
    touch(&f.p, &mut ix, &[".mathres/nodes/a.json"]);
    assert_eq!(ix.node("a").unwrap().kind, NodeType::Theorem);
    assert_same_as_rebuild(&f.p, &ix);
}

#[test]
fn unknown_fields_and_formal_claims_are_flagged() {
    let f = Fx::new();
    f.node(json!({"id": "a", "type": "lemma", "title": "a", "dependson": ["b"], "formal_status": "verified", "x_ok": 1}));
    let d = f.diag();
    assert!(has(&d, "unknown_field", "a") && has(&d, "formal_status_ignored", "a"));
    assert!(!d.iter().any(|d| d.message.contains("x_ok")));
    assert_eq!(f.load().0.formal(f.load().0.node("a").unwrap()).status, FormalStatus::NotAttempted);
}

// --- Writing, conflicts, deletion ----------------------------------------------------------------

#[test]
fn stale_saves_are_rejected_and_merge_cleanly_when_possible() {
    let f = Fx::new();
    f.n("a", "open", &[]);
    let (ix, _) = f.load();
    let e = ix.entry("a").unwrap().clone();
    let base = e.record.clone().unwrap();
    // An agent changes the status while a person edits the title.
    f.n("a", "in_progress", &[]);
    let Record::Node(mut mine) = (*base).clone() else { panic!() };
    mine.title = "Better title".into();
    let mine = Record::Node(mine);
    let r = f.p.save_record(&mine, Some(&e.rel), &Expect::Hash(e.hash.clone()));
    assert!(matches!(r, Err(Error::Conflict(_))));
    assert!(fs::read_to_string(f.p.root.join(&e.rel)).unwrap().contains("in_progress"), "external edit intact");

    let theirs = f.load().0.get("a").unwrap().to_value();
    let m = merge3(&base.to_value(), &mine.to_value(), &theirs).unwrap();
    assert_eq!((m["title"].as_str(), m["math_status"].as_str()), (Some("Better title"), Some("in_progress")));
    let mut t2 = theirs.clone();
    t2["title"] = json!("Other");
    assert_eq!(merge3(&base.to_value(), &mine.to_value(), &t2).unwrap_err(), ["title"]);
}

#[test]
fn writes_stay_inside_the_project_and_deletes_go_to_trash() {
    let f = Fx::new();
    let rec = Record::Node(Node { id: "a".into(), title: "a".into(), ..Default::default() });
    for bad in ["../../x.json", ".mathres/nodes/../../../x.json", "src/a.json", ".mathres/tasks/a.json"] {
        assert!(f.p.save_record(&rec, Some(bad), &Expect::Any).is_err(), "{bad}");
    }
    assert!(f.p.save_text("../evil.md", "x", &Expect::Any).is_err());
    let (rel, h) = f.p.save_record(&rec, None, &Expect::New).unwrap();
    assert!(f.p.trash(&rel, &Expect::Hash("0".into())).is_err());
    let to = f.p.trash(&rel, &Expect::Hash(h)).unwrap();
    assert!(to.is_file() && !f.p.root.join(rel).exists());
    assert!(f.p.trash("project.mathres", &Expect::Any).is_err());
}

// --- Synchronization -----------------------------------------------------------------------------

fn wait(w: &Watcher, ix: &mut Index, what: &str, mut done: impl FnMut(&Index) -> bool) {
    let t = Instant::now();
    while !done(ix) {
        assert!(t.elapsed() < Duration::from_secs(15), "timed out: {what}");
        if let Ok(b) = w.updates.recv_timeout(Duration::from_millis(100)) {
            ix.apply(b);
        }
    }
}

#[test]
fn watcher_tracks_external_edits_renames_and_deletes() {
    let f = Fx::new();
    f.n("a", "open", &[]);
    let (mut ix, _) = f.load();
    let w = Watcher::start(&f.p, || {}).unwrap();
    f.n("b", "open", &["a"]);
    wait(&w, &mut ix, "create", |ix| ix.exists("b"));
    // Atomic replacement through a temporary file.
    f.raw(".mathres/nodes/.tmp-a.json", r#"{"id":"a","type":"lemma","title":"a","math_status":"proved"}"#);
    fs::rename(f.p.root.join(".mathres/nodes/.tmp-a.json"), f.p.root.join(".mathres/nodes/a.json")).unwrap();
    wait(&w, &mut ix, "atomic replace", |ix| ix.node("a").unwrap().math_status == MathStatus::Proved);
    // Renaming a file keeps the identity of the record.
    fs::rename(f.p.root.join(".mathres/nodes/b.json"), f.p.root.join(".mathres/nodes/renamed.json")).unwrap();
    wait(&w, &mut ix, "rename", |ix| ix.entry("b").is_some_and(|e| e.rel.ends_with("renamed.json")) && ix.duplicates().count() == 0);
    fs::remove_file(f.p.root.join(".mathres/nodes/renamed.json")).unwrap();
    wait(&w, &mut ix, "delete", |ix| !ix.exists("b"));
    // A malformed write is eventually reported without losing the record.
    f.raw(".mathres/nodes/a.json", "{");
    wait(&w, &mut ix, "malformed", |ix| ix.entry("a").is_some_and(|e| e.error.is_some()));
    assert_eq!(ix.node("a").unwrap().title, "a");
    f.raw(".mathres/nodes/sub/deep/c.json", r#"{"id":"c","type":"lemma","title":"c"}"#);
    wait(&w, &mut ix, "new directory", |ix| ix.exists("c"));
    f.n("a", "open", &[]);
    wait(&w, &mut ix, "repair", |ix| ix.entry("a").unwrap().error.is_none());
    assert_same_as_rebuild(&f.p, &ix);
}

#[test]
fn partial_writes_are_not_reported_as_errors() {
    let f = Fx::new();
    let (mut ix, _) = f.load();
    let w = Watcher::start(&f.p, || {}).unwrap();
    f.raw(".mathres/nodes/a.json", r#"{"id":"a","type":"lem"#);
    std::thread::sleep(Duration::from_millis(200));
    f.raw(".mathres/nodes/a.json", r#"{"id":"a","type":"lemma","title":"a"}"#);
    let t = Instant::now();
    while !ix.exists("a") && t.elapsed() < Duration::from_secs(15) {
        if let Ok(b) = w.updates.recv_timeout(Duration::from_millis(50)) {
            assert!(!b.iter().any(|f| matches!(f.body, index::Body::Invalid { .. })), "half-written file surfaced");
            ix.apply(b);
        }
    }
    assert!(ix.exists("a"));
}

// --- Verification evidence -----------------------------------------------------------------------

fn evidence(f: &Fx, outcome: Outcome, sign: bool) {
    let fp = lean::fingerprint(&f.p, "Main.lean").unwrap();
    assert!(fp.contains_key("Lib/Util.lean"), "local imports are part of the fingerprint");
    let mut e = Evidence {
        id: "ev-1".into(),
        declaration: "main_thm".into(),
        outcome,
        fingerprint: fp,
        finished: fsx::now(),
        ..Default::default()
    };
    if sign {
        lean::attest(&mut e, &lean::machine_key());
    }
    f.p.save_record(&Record::Evidence(e), None, &Expect::Any).unwrap();
}

#[test]
fn evidence_is_invalidated_by_source_import_and_toolchain_changes() {
    let f = Fx::new();
    f.raw("Main.lean", "import Lib.Util\ntheorem main_thm : True := trivial\n");
    f.raw("Lib/Util.lean", "def u := 1\n");
    f.raw("lean-toolchain", "leanprover/lean4:v4.27.0\n");
    f.node(json!({"id": "t", "type": "theorem", "title": "t", "lean": ["main_thm"]}));
    let status = || {
        let ix = f.load().0;
        ix.formal(ix.node("t").unwrap())
    };
    assert_eq!(status().status, FormalStatus::Unverified);
    // Evidence typed in by hand (here: without the machine's signature) is not accepted.
    evidence(&f, Outcome::Verified, false);
    assert_eq!(status().status, FormalStatus::Unverified);
    assert!(has(&f.diag(), "unattested_evidence", "ev-1"));
    evidence(&f, Outcome::Verified, true);
    assert_eq!(status().status, FormalStatus::Verified);
    for (file, text) in [("Main.lean", "-- edit"), ("Lib/Util.lean", "def u := 2\n"), ("lean-toolchain", "leanprover/lean4:v4.28.0\n")] {
        let old = fs::read_to_string(f.p.root.join(file)).unwrap();
        f.raw(file, text);
        let s = status();
        assert_eq!(s.status, FormalStatus::Stale, "{file}");
        assert!(s.why.contains(file), "{}", s.why);
        f.raw(file, &old);
        assert_eq!(status().status, FormalStatus::Verified, "restoring {file} restores validity");
    }
    f.raw("lakefile.toml", "name = \"x\"");
    assert_eq!(status().status, FormalStatus::Stale, "new build configuration");
    fs::remove_file(f.p.root.join("lakefile.toml")).unwrap();
    assert_eq!(status().status, FormalStatus::Verified);
    fs::remove_file(f.p.root.join("Lib/Util.lean")).unwrap();
    assert_eq!(status().status, FormalStatus::Stale);
    // Verification never changes what researchers recorded about the mathematics.
    assert_eq!(f.load().0.node("t").unwrap().math_status, MathStatus::Open);
}

#[test]
fn plans_reject_hostile_metadata() {
    let f = Fx::new();
    f.raw("Main.lean", "theorem ok : True := trivial\n");
    f.node(json!({"id": "bad", "type": "lemma", "title": "x", "lean": [{"decl": "ok\n#eval IO.println \"pwned\"", "file": "Main.lean"}]}));
    f.node(json!({"id": "out", "type": "lemma", "title": "x", "lean": [{"decl": "ok2", "file": "../../etc/x.lean"}]}));
    f.node(json!({"id": "good", "type": "lemma", "title": "x", "lean": ["ok"]}));
    let (ix, _) = f.load();
    let (plans, problems) = verify::plans(&f.p, &ix, &["bad".into(), "out".into()]);
    assert!(plans.is_empty());
    assert_eq!(problems.len(), 2);
    let (plans, problems) = verify::plans(&f.p, &ix, &["good".into()]);
    assert!(problems.is_empty() && plans[0].source_file == "Main.lean");
    assert!(has(&f.diag(), "bad_declaration_name", "bad"));
}

// --- Context, search, history --------------------------------------------------------------------

fn small(f: &Fx) {
    f.node(json!({"id": "def-d", "type": "definition", "title": "D", "statement": "def text"}));
    f.node(json!({"id": "lem-l", "type": "lemma", "title": "L", "statement": "lemma text", "math_status": "proved", "depends_on": ["def-d"]}));
    f.node(json!({"id": "thm-t", "type": "theorem", "title": "T", "statement": "main text", "math_status": "proved", "depends_on": ["lem-l", "lem-open"], "area": "top/sub"}));
    f.node(json!({"id": "lem-open", "type": "lemma", "title": "O", "statement": "open text", "tags": ["hard"]}));
    f.node(json!({"id": "strat-x", "type": "proof_strategy", "title": "X", "math_status": "failed_approach", "failure": {"target": "thm-t", "point_of_failure": "step two"}}));
    f.node(json!({"id": "lem-far", "type": "lemma", "title": "Unrelated", "statement": "unrelated text"}));
    f.raw(".mathres/proofs/thm-t.md", "PROOFBODY via [[lem-far]]");
}

#[test]
fn context_is_scoped_deterministic_and_honest() {
    let f = Fx::new();
    small(&f);
    let (ix, an) = f.load();
    let o = Options { focus: vec!["thm-t".into()], ..Default::default() };
    let g = |o: &Options, j| context::generate(&f.p, &ix, &an, o, j).unwrap();
    let h = g(&o, false);
    assert_eq!(h.text, g(&o, false).text);
    for s in ["main text", "lemma text", "open text", "step two", "not all established", ".mathres/proofs/thm-t.md"] {
        assert!(h.text.contains(s), "{s}\n{}", h.text);
    }
    assert!(!h.text.contains("PROOFBODY") && !h.text.contains("unrelated text") && !h.text.contains("def text"));
    assert_eq!(h.chars, h.text.chars().count());
    let full = g(&Options { detail: Detail::Proofs, paths_only: false, depth: 2, ..o.clone() }, false);
    assert!(full.text.contains("PROOFBODY") && full.text.contains("def text"));
    let meta = g(&Options { detail: Detail::Metadata, ..o.clone() }, false);
    assert!(!meta.text.contains("main text") && meta.chars < h.chars);
    let v: Value = serde_json::from_str(&g(&o, true).text).unwrap();
    assert_eq!(v["focus"][0]["id"], "thm-t");
    assert!(context::generate(&f.p, &ix, &an, &Options { focus: vec!["nope".into()], ..o }, false).is_err());
}

#[test]
fn context_respects_the_size_limit_without_cutting_statements() {
    let f = Fx::new();
    small(&f);
    let (ix, an) = f.load();
    for max in [700, 1000, 1500] {
        for j in [false, true] {
            let o = Options { focus: vec!["thm-t".into()], depth: 3, max_chars: max, ..Default::default() };
            let h = context::generate(&f.p, &ix, &an, &o, j).unwrap();
            assert!(h.chars <= max, "{} > {max} (json {j})", h.chars);
            assert!(max > 700 || !h.omitted.is_empty());
            for i in &h.omitted {
                assert!(!h.included.contains(i));
            }
        }
    }
}

#[test]
fn incremental_handoffs_contain_only_changes() {
    let f = Fx::new();
    small(&f);
    snapshot::save_checkpoint(&f.p, "c1", &f.load().0).unwrap();
    f.node(json!({"id": "lem-open", "type": "lemma", "title": "O", "statement": "open text", "math_status": "proved"}));
    f.raw(".mathres/proofs/lem-l.md", "new proof");
    fs::remove_file(f.p.root.join(".mathres/nodes/lem-far.json")).unwrap();
    let (ix, an) = f.load();
    let h = context::generate(&f.p, &ix, &an, &Options { since: Some("c1".into()), ..Default::default() }, false).unwrap();
    assert!(h.text.contains("`lem-open` status: open → proved"));
    assert!(h.text.contains("`lem-l` proof") && h.text.contains("`lem-far` removed"));
    assert!(!h.text.contains("main text"));
    assert!(snapshot::load_checkpoint(&f.p, "../x").is_err());
}

#[test]
fn events_are_recorded_once_and_survive_restarts() {
    let f = Fx::new();
    f.n("a", "open", &[]);
    assert!(snapshot::record_events(&f.p, &f.load().0).unwrap().is_empty(), "first run is a baseline");
    f.n("a", "proved", &["b"]);
    let e = snapshot::record_events(&f.p, &f.load().0).unwrap();
    assert_eq!(e.iter().map(|e| e.change.as_str()).collect::<Vec<_>>(), ["status", "dependencies"]);
    assert!(snapshot::record_events(&f.p, &f.load().0).unwrap().is_empty());
    let log = snapshot::read_events(&f.p, 10);
    assert_eq!(log.len(), 2);
    assert!(log.iter().any(|e| e.from == "open" && e.to == "proved"));
}

#[test]
fn search_filters_and_full_text() {
    let f = Fx::new();
    small(&f);
    let (ix, an) = f.load();
    let q = |s: &str| -> Vec<String> { search::search(&ix, &an, &search::Query::parse(s), 50).into_iter().map(|h| h.id).collect() };
    assert_eq!(q("type:theorem"), ["thm-t"]);
    assert_eq!(q("proofbody"), ["thm-t"], "proof documents are searched");
    assert_eq!(q("type:lemma status:proved"), ["lem-l"]);
    assert_eq!(q("area:top"), ["thm-t"]);
    assert_eq!(q("tag:hard \"open text\""), ["lem-open"]);
    assert_eq!(q("dep:def-d"), ["lem-l"]);
    assert_eq!(q("type:theorem type:definition").len(), 2, "same key is OR");
    assert_eq!(q("lem-l")[0], "lem-l", "exact id first");
    assert!(q("type:lemma before:2000-01-01").is_empty());
    let back: Vec<_> = ix.backlinks("lem-far").map(|(s, _)| s.clone()).collect();
    assert_eq!(back, [".mathres/proofs/thm-t.md"]);
}

#[test]
fn statistics_are_plain_counts() {
    let f = Fx::new();
    small(&f);
    f.node(json!({"id": "conj", "type": "conjecture", "title": "c"}));
    let (ix, an) = f.load();
    let s = insight::stats(&ix, &an);
    assert_eq!((s.records, s.paper_proved, s.proved_with_open_dependencies), (7, 2, 1));
    assert_eq!((s.open_conjectures, s.failed_approaches, s.formally_verified_declarations), (1, 1, 0));
    assert_eq!(s.unresolved_dependencies, 1);
}

// --- Real Lean toolchain -------------------------------------------------------------------------

#[test]
fn outside_lake_file_uses_the_workspace_and_tracks_local_imports() {
    let mut f = Fx::new();
    f.p.manifest.lean = Some(LeanConfig { workspace: "formal".into(), ..Default::default() });
    f.raw("formal/lakefile.toml", "name = \"demo\"\n");
    f.raw("formal/Demo.lean", "def exampleValue := 1\n");
    f.raw("experiments/Helper.lean", "import Demo\n");
    let source = "experiments/Check.lean";
    f.raw(source, "import experiments.Helper\ntheorem exampleProof : exampleValue = 1 := rfl\n");
    let check = lean::plan(&f.p, source, &["exampleProof".into()], Default::default()).unwrap();
    assert_eq!(check.workspace, "formal");
    assert!(check.lake && check.module.is_none());
    assert_eq!(check.commands(), ["lake env lean --json <copy of source with #print axioms appended>"]);
    let before = lean::fingerprint(&f.p, source).unwrap();
    assert!(before.contains_key("formal/Demo.lean"));
    f.raw("experiments/Helper.lean", "import Demo\n-- changed since verification\n");
    let after = lean::fingerprint(&f.p, source).unwrap();
    assert_ne!(before["experiments/Helper.lean"], after["experiments/Helper.lean"]);

    f.raw("formal/.lake/custom/lib/lean/experiments/.keep", "");
    f.p.manifest.lean.as_mut().unwrap().import_dirs = vec!["formal/.lake/custom/lib/lean".into()];
    let manifest = serde_json::to_string(&f.p.manifest).unwrap();
    f.raw("project.mathres", &manifest);
    let reopened = Project::open(&f.p.root).unwrap();
    let check = lean::plan(&reopened, source, &["exampleProof".into()], Default::default()).unwrap();
    assert!(check.commands()[0].contains("Additional LEAN_PATH directories"));
    assert!(check.commands()[0].contains("custom"));

    f.p.manifest.lean.as_mut().unwrap().import_dirs = vec!["../outside".into()];
    assert!(lean::plan(&f.p, source, &["exampleProof".into()], Default::default()).is_err());
}

/// Run with `cargo test -- --ignored`. Needs `lean` and `lake` on PATH.
#[test]
#[ignore = "requires an installed Lean toolchain"]
fn lean_end_to_end() {
    let f = Fx::new();
    let tc = std::env::var("MATHRES_TEST_TOOLCHAIN").unwrap_or_else(|_| "leanprover/lean4:v4.27.0".into());
    f.raw("lean-toolchain", &tc);
    let src = "namespace Demo\naxiom magic : 1 = 1\ntheorem good (n : Nat) : n + 0 = n := rfl\ntheorem classical (p : Prop) : p ∨ ¬p := Classical.em p\ntheorem hole : 1 = 2 := sorry\ntheorem custom : 1 = 1 := magic\nend Demo\n";
    f.raw("Demo/Basic.lean", src);
    f.raw("Demo.lean", "import Demo.Basic\n");
    let ids = ["good", "classical", "hole", "custom", "absent"];
    for i in ids {
        f.node(json!({"id": i, "type": "lemma", "title": i, "lean": [{"decl": format!("Demo.{i}"), "file": "Demo/Basic.lean"}]}));
    }
    let check = |p: &Project| {
        let ix = Index::load(p);
        let (plans, problems) = verify::plans(p, &ix, &[]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(plans.len(), 1);
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let ev = verify::execute(p, &plans[0], &cancel, &mut |l| eprintln!("{l}")).unwrap();
        let ix = Index::load(p);
        let st = |i: &str| ix.formal(ix.node(i).unwrap()).status;
        assert_eq!(st("good"), FormalStatus::Verified);
        assert_eq!(st("classical"), FormalStatus::Verified);
        assert_eq!(st("hole"), FormalStatus::Failed);
        assert_eq!(st("custom"), FormalStatus::VerifiedWithAssumptions);
        assert_eq!(st("absent"), FormalStatus::Failed);
        let e = ev.iter().find(|e| e.declaration == "Demo.custom").unwrap();
        assert_eq!(e.custom_axioms, ["Demo.magic"]);
        assert!(ev.iter().find(|e| e.declaration == "Demo.hole").unwrap().uses_sorry);
        assert!(e.lean_version.contains("Lean"));
    };
    // Standalone file without a Lake package.
    check(&f.p);
    for e in fs::read_dir(f.p.meta().join("verification")).unwrap().flatten() {
        fs::remove_file(e.path()).unwrap();
    }
    // Lake package.
    f.raw("lakefile.toml", "name = \"demo\"\ndefaultTargets = [\"Demo\"]\n\n[[lean_lib]]\nname = \"Demo\"\n");
    check(&f.p);
    assert!(Path::new(&f.p.root.join(".lake")).is_dir());
    f.raw("Demo/Basic.lean", &src.replace("rfl", "by rfl"));
    let ix = f.load().0;
    assert_eq!(ix.formal(ix.node("good").unwrap()).status, FormalStatus::Stale);
}

#[test]
fn tool_directories_are_not_sources() {
    let f = Fx::new();
    for d in ["src", ".cache/x", ".my-env/lib", "env/Lib/site-packages/a", "node_modules/b", ".mathres/notes"] {
        f.raw(&format!("{d}/a.py"), "x = 1");
    }
    let files = index::list_files(&f.p);
    let py: Vec<&String> = files.iter().filter(|x| x.ends_with(".py")).collect();
    assert_eq!(py, ["src/a.py"]);
    // The watcher applies the same rule to single events as the scan does to directories.
    assert!(index::classify(&f.p, ".cache/x/a.py").is_none() && index::classify(&f.p, "src/a.py").is_some());
}

#[test]
fn git_history_is_readable() {
    let f = Fx::new();
    let git = |a: &[&str]| std::process::Command::new("git").arg("-C").arg(&f.p.root).args(["-c", "user.name=T", "-c", "user.email=t@example.invalid"]).args(a).output();
    if git(&["init", "-q"]).map_or(true, |o| !o.status.success()) {
        eprintln!("git is not installed; skipped");
        return;
    }
    f.raw("a.md", "one\n");
    git(&["add", "a.md"]).unwrap();
    assert!(git(&["commit", "-q", "-m", "First step"]).unwrap().status.success());
    f.raw("a.md", "two\n");
    let log = mathres_core::git::log(&f.p.root, None, 10).unwrap();
    assert_eq!((log.len(), log[0].subject.as_str(), log[0].author.as_str()), (1, "First step", "T"));
    assert!(mathres_core::git::diff(&f.p.root, None, Some(&log[0].hash)).unwrap().contains("+one"));
    assert!(mathres_core::git::diff(&f.p.root, Some("a.md"), None).unwrap().contains("+two"));
    let (nested, _) = Project::init(&f.p.root.join("ledger"), "Nested", "").unwrap();
    let path = "ledger/.mathres/nodes/lem-commit.json";
    f.raw(path, r#"{"id":"lem-commit","type":"lemma","title":"A result","statement":"Before","proof_file":"proof.md"}"#);
    f.raw("ledger/proof.md", "Before proof");
    assert!(git(&["add", "ledger"]).unwrap().status.success());
    assert!(git(&["commit", "-q", "-m", "Record initial assertion"]).unwrap().status.success());
    f.raw(path, r#"{"id":"lem-commit","type":"lemma","title":"A result","statement":"After","proof_file":"proof.md","depends_on":["hyp-input"]}"#);
    f.raw("ledger/proof.md", "After proof");
    assert!(git(&["add", "ledger"]).unwrap().status.success());
    assert!(git(&["commit", "-q", "-m", "Revise assertion"]).unwrap().status.success());
    f.raw("ledger/proof.md", "Working tree proof");
    let commits = mathres_core::git::log(&nested.root, None, 2).unwrap();
    let review = mathres_core::git::compare_project(&nested, &commits[1].hash, &commits[0].hash).unwrap();
    let change = review.changes.iter().find(|change| change.id == "lem-commit").unwrap();
    assert!(change.proof_changed);
    assert!(change.fields.iter().any(|field| field.name == "statement" && field.incoming == Some(json!("After"))));
    assert!(change.fields.iter().any(|field| field.name == "depends_on" && field.incoming == Some(json!(["hyp-input"]))));
    assert_eq!(fs::read_to_string(nested.root.join("proof.md")).unwrap(), "Working tree proof");
}
