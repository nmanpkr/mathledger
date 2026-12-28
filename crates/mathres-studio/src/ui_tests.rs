//! Drives the real application headlessly through its accessibility tree.
//!
//! Set `MATHRES_SHOTS=<dir>` to also write a picture of every main view (needs a GPU or software adapter).

use crate::app::{Act, App, Dialog, Tab};
use eframe::egui::{vec2, Key, Modifiers};
use egui_kittest::{kittest::Queryable, Harness};
use mathres_core::*;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::{Duration, Instant};

type H = Harness<'static, App>;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let n = e.file_name();
        if n == ".lake" || n == "cache" {
            continue;
        }
        if e.path().is_dir() {
            copy(&e.path(), &to.join(n));
        } else {
            std::fs::copy(e.path(), to.join(n)).unwrap();
        }
    }
}
fn isolate() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let d = std::env::temp_dir().join(format!("mathres-ui-test-{}", std::process::id()));
        // SAFETY: runs once, before any test of this module starts threads that read the variable.
        unsafe { std::env::set_var("MATHRES_CONFIG_DIR", d) };
    });
}
fn demo() -> (tempfile::TempDir, H) {
    isolate();
    let t = tempfile::tempdir().unwrap();
    copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/collatz-demo"), t.path());
    let h = start(Some(t.path().to_path_buf()));
    (t, h)
}
fn start(p: Option<PathBuf>) -> H {
    // The docking library does not name its splitters for accessibility, so that check cannot pass.
    let mut b = Harness::builder().with_size([1500.0, 940.0]).with_max_steps(60).with_accessibility_check(false);
    if std::env::var_os("MATHRES_SHOTS").is_some() {
        b = b.wgpu();
    }
    let mut h = b.build_eframe(move |cc| App::new(cc, p));
    if h.state().session.is_some() {
        until(&mut h, "project loads", |a| a.session.as_ref().is_some_and(|s| !s.loading && s.d.stats.records > 0));
    }
    h.run_steps(4);
    h
}
fn until(h: &mut H, what: &str, f: impl Fn(&App) -> bool) {
    let t = Instant::now();
    while !f(h.state()) {
        assert!(t.elapsed() < Duration::from_secs(20), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(15));
        h.step();
    }
    h.run_steps(3);
}
fn act(h: &mut H, a: Act) {
    h.state_mut().push(a);
    h.run_steps(5);
}
fn shot(h: &mut H, name: &str) {
    if let Some(d) = std::env::var_os("MATHRES_SHOTS") {
        std::fs::create_dir_all(&d).unwrap();
        h.render().unwrap().save(Path::new(&d).join(format!("{name}.png"))).unwrap();
    }
}

#[test]
fn manuscript_exports_project_records_equations_citations_and_figures() {
    use crate::manuscript::{Item, Outline};

    let (temp, mut h) = demo();
    let project = Project::open(temp.path()).unwrap();
    act(&mut h, Act::Open(Tab::Manuscript));
    assert!(h.query_by_label("Add section").is_some());
    std::fs::write(temp.path().join("drawing.png"), b"figure contents").unwrap();
    let (_, revision) = Outline::load(&project).unwrap();
    let outline = Outline {
        title: "A & B".into(),
        author: "Research team".into(),
        items: vec![
            Item::Section {
                title: "Introduction".into(),
                body: "See [[lem-trivial-cycle]] and [[ref-lagarias-1985]].\n\n$$x=1\\label{one}$$\n\nSee \\eqref{one}.".into(),
            },
            Item::Record { id: "lem-trivial-cycle".into(), proof: false },
            Item::Figure { file: "drawing.png".into(), caption: "Cycle".into() },
        ],
    };
    outline.save(&project, &revision).unwrap();
    assert_eq!(Outline::load(&project).unwrap().0, outline);
    assert!(outline.save(&project, &revision).is_err());
    let plan = bundle::plan(&project, &Index::load(&project)).unwrap();
    assert!(!plan.files["drawing.png"].required_by.is_empty());
    let destination = temp.path().join("paper");
    outline.export(&project, &Index::load(&project), &destination).unwrap();
    let tex = std::fs::read_to_string(destination.join("manuscript.tex")).unwrap();
    for pattern in [r"A \& B", r"\hyperref[record:lem-trivial-cycle]", r"\label{section-0:one}", r"\eqref{section-0:one}", r"\cite{", "figures/figure-3.png"] {
        assert!(tex.contains(pattern), "{pattern} is missing from {tex}");
    }
    assert!(std::fs::read_to_string(destination.join("references.bib")).unwrap().contains("Lagarias"));
    assert_eq!(std::fs::read(destination.join("figures/figure-3.png")).unwrap(), b"figure contents");
}

#[test]
fn context_handoff_prefills_a_task_without_publishing_it() {
    let (dir, mut h) = demo();
    let project = Project::open(dir.path()).unwrap();
    act(&mut h, Act::Open(Tab::Handoff));
    let context = h.state().v.handoff.result.as_ref().unwrap().as_ref().unwrap().text.clone();
    h.get_by_label("Create task from handoff").click();
    h.run_steps(5);
    assert!(h.query_by_label("Attached context handoff").is_some());
    assert!(agent_tasks::list(&project).unwrap().0.is_empty());
    for (label, value) in [("Objective", "Check the selected result"), ("Acceptance criteria", "Record the check")] {
        h.get_by_label(label).focus();
        h.run_steps(2);
        h.event(eframe::egui::Event::Text(value.into()));
        h.run_steps(2);
    }
    h.get_by_label("Publish task").click();
    h.run_steps(5);
    let (tasks, errors) = agent_tasks::list(&project).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].status, agent_tasks::Status::Ready);
    assert_eq!(tasks[0].brief.context, context);
    assert_eq!(tasks[0].brief.objective, "Check the selected result");
}

#[test]
fn handoff_queue_round_trips_between_app_and_external_writer() {
    let (t, mut h) = demo();
    let project = Project::open(t.path()).unwrap();
    let cli = std::env::var_os("MATHLEDGER_QUEUE_TEST_CLI").map(PathBuf::from);
    let command = |args: &[&str]| {
        let output = std::process::Command::new(cli.as_ref().unwrap()).current_dir(t.path()).args(args).arg("--json").output().unwrap();
        assert!(output.status.success(), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    act(&mut h, Act::Open(Tab::Handoff));
    h.get_by_label("Task queue").click();
    h.run_steps(3);
    let publish = |h: &mut H, title: &str| {
        h.get_by_label("New agent task").click();
        h.run_steps(3);
        for (label, value) in [("Task title", title), ("Objective", "Add a worked example"), ("Relevant paths (one per line)", "worked.md"),
            ("Constraints", "Use the local project"), ("Acceptance criteria", "The worked example is present")] {
            h.get_by_label(label).focus();
            h.run_steps(2);
            h.event(eframe::egui::Event::Text(value.into()));
            h.run_steps(2);
        }
        h.get_by_label("Publish task").click();
        h.run_steps(5);
        agent_tasks::list(&project).unwrap().0.into_iter().find(|task| task.brief.title == title).unwrap()
    };
    let task = publish(&mut h, "Write the worked example");
    assert!(h.query_by_label("Copy agent prompt").is_some());
    std::fs::write(t.path().join("worked.md"), "# Worked example\n").unwrap();
    if cli.is_some() {
        assert_eq!(command(&["agent-task", "list", "--status", "ready"])[0]["id"], task.id);
        assert_eq!(command(&["agent-task", "show", &task.id])["brief"]["acceptance"], "The worked example is present");
        command(&["agent-task", "start", &task.id, "--expect-revision", "0"]);
        command(&["agent-task", "complete", &task.id, "--expect-revision", "1", "--work", "worked.md", "--verified", "Verified worked example"]);
    } else {
        agent_tasks::update(&project, &task.id, agent_tasks::Update {
            status: agent_tasks::Status::Complete, work: "worked.md".into(), verified: "Verified worked example".into(), ..Default::default()
        }, Some(0)).unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while h.query_by_label("Verified worked example").is_none() {
        assert!(Instant::now() < deadline, "the app must display the external completion details");
        std::thread::sleep(Duration::from_millis(30));
        h.step();
    }
    assert!(h.query_by_label("Complete · Write the worked example").is_some());
    let second = publish(&mut h, "Check an existing example");
    h.get_by_label("Mark complete").click();
    h.run_steps(3);
    h.get_by_label("Acceptance criteria are met").click_accesskit();
    h.run_steps(3);
    h.get_by_label("Save queue update").click_accesskit();
    h.run_steps(5);
    assert_eq!(agent_tasks::get(&project, &second.id).unwrap().status, agent_tasks::Status::Complete);
    if cli.is_some() {
        assert_eq!(command(&["agent-task", "show", &second.id])["status"], "complete");
    }
}

#[test]
fn every_view_renders() {
    let (_t, mut h) = demo();
    for (t, _, n) in Tab::MAIN {
        act(&mut h, Act::Open(t.clone()));
        shot(&mut h, n);
    }
    let ids: Vec<String> = h.state().session.as_ref().unwrap().ix.records().map(|r| r.id().to_string()).collect();
    assert!(ids.len() > 40);
    for id in &ids {
        // Every record of every kind opens in the form editor and in the inspector.
        act(&mut h, Act::Open(Tab::Record(id.clone())));
        act(&mut h, Act::CloseTab(Tab::Record(id.clone())));
    }
    act(&mut h, Act::Open(Tab::Record("conj-collatz".into())));
    shot(&mut h, "Record");
    let exp = h.state().session.as_ref().unwrap().ix.records().find(|r| matches!(&***r, Record::Experiment(e) if e.outputs.iter().any(|o| o.ends_with(".csv")))).unwrap().id().to_string();
    h.state_mut().v.experiment = Some(exp);
    act(&mut h, Act::Open(Tab::Experiments));
    shot(&mut h, "Plot");
    act(&mut h, Act::Select("conj-collatz".into()));
    act(&mut h, Act::Frontier("conj-collatz".into()));
    shot(&mut h, "Frontier");
    let proof = h.state().session.as_ref().unwrap().ix.docs.keys().find(|d| d.contains("proofs/")).unwrap().clone();
    act(&mut h, Act::Open(Tab::Doc(proof)));
    shot(&mut h, "Document");
    let lean = h.state().session.as_ref().unwrap().ix.sources.keys().find(|d| d.ends_with(".lean")).unwrap().clone();
    act(&mut h, Act::Source(lean, Some(5)));
    shot(&mut h, "Source");
    act(&mut h, Act::Open(Tab::History));
    act(&mut h, Act::Open(Tab::Checkpoints));
    act(&mut h, Act::Open(Tab::ShareProject));
    assert!(h.state().session.as_ref().unwrap().unsaved().next().is_none(), "viewing must not modify anything");
}

#[test]
fn runs_pick_up_external_updates_and_show_them_in_daily_activity() {
    let (t, mut h) = demo();
    let project = Project::open(t.path()).unwrap();
    act(&mut h, Act::Open(Tab::Runs));
    h.get_by_label("New run").click();
    h.run_steps(3);
    h.get_by_label("Title").focus();
    h.run_steps(2);
    h.event(eframe::egui::Event::Text("Compare bounds".into()));
    h.run_steps(2);
    h.get_by_label("Start run").click();
    h.run_steps(3);
    let run = runs::list(&project).unwrap().0.pop().unwrap();
    assert_eq!(run.title, "Compare bounds");

    let event = runs::log(&project, &run.id, "Main approach", "", None, Some("Agent"), None).unwrap();
    runs::log(&project, &run.id, "Try another estimate", "", Some(&event.id), Some("Agent"), None).unwrap();
    let start = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(20));
        h.step();
        if h.query_by_label("Try another estimate").is_some() {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "external run update should appear without reopening the tab");
    }
    h.get_by_label("Stop run").click();
    h.run_steps(4);
    assert!(runs::get(&project, &run.id).unwrap().stopped_at.is_some());
    act(&mut h, Act::Open(Tab::DailyActivity));
    h.get_by_label("Try another estimate");
    h.get_by_label("Run stopped");
}

#[test]
fn lean_notation_can_be_previewed_and_inserted_into_a_proof() {
    let (_t, mut h) = demo();
    let session = h.state().session.as_ref().unwrap();
    let path = session.ix.docs.keys().find(|path| path.starts_with(".mathres/proofs/")).unwrap().clone();
    act(&mut h, Act::Open(Tab::Doc(path.clone())));
    h.get_by_label("Paste Lean notation").click();
    h.run_steps(3);
    h.event(eframe::egui::Event::Text("∀ x : ℝ, x ≥ 0".into()));
    h.run_steps(3);
    h.get_by_label("Insert notation").click();
    h.run_steps(4);
    assert!(h.state().session.as_ref().unwrap().docs[&path].draft.contains(r"\mathbb{R}"));
}

#[test]
fn math_picker_inserts_saved_project_notation() {
    let (_t, mut h) = demo();
    let session = h.state_mut().session.as_mut().unwrap();
    let mut manifest = session.p.manifest.clone();
    notation::set(&mut manifest, &[notation::Notation {
        name: "Mandelbrot set notation".into(),
        tex: r"\mathcal{M}".into(),
        aliases: "mandelbrot".into(),
        record: "def-shortcut-map".into(),
    }]);
    session.save_manifest(manifest).unwrap();
    let path = session.ix.docs.keys().find(|path| path.starts_with(".mathres/proofs/")).unwrap().clone();
    act(&mut h, Act::Click(crate::mathview::Click::Notation(r"\mathcal{M} \subset \mathbb{C}".into())));
    h.get_by_label("Open definition · def-shortcut-map").click();
    h.run_steps(4);
    assert!(h.state().session.as_ref().unwrap().records.contains_key("def-shortcut-map"));
    act(&mut h, Act::Open(Tab::Doc(path.clone())));
    h.get_by_label("Insert Math").click();
    h.run_steps(4);
    h.get_by_label("Mandelbrot set notation").click();
    h.run_steps(4);
    assert!(h.state().session.as_ref().unwrap().docs[&path].draft.contains(r"$\mathcal{M}$"));
}

#[test]
fn math_picker_inserts_a_formula_from_an_existing_definition() {
    let (_dir, mut h) = demo();
    let path = h.state().session.as_ref().unwrap().ix.docs.keys()
        .find(|path| path.starts_with(".mathres/proofs/")).unwrap().clone();
    act(&mut h, Act::Open(Tab::Doc(path.clone())));
    h.get_by_label("Insert Math").click();
    h.run_steps(4);
    h.event(eframe::egui::Event::Text("Shortcut Collatz map".into()));
    h.run_steps(4);
    assert!(h.query_by_label("Shortcut Collatz map").is_some());
    h.get_by_label("Insert formula").click();
    h.run_steps(4);
    let draft = &h.state().session.as_ref().unwrap().docs[&path].draft;
    assert!(draft.contains(r"$T(n) = \begin{cases}"), "{draft}");
}

#[test]
fn a_proof_gap_task_keeps_its_source_anchor_after_lines_move() {
    let (dir, mut h) = demo();
    let path = "gap-test.md";
    std::fs::write(dir.path().join(path), "Lead-in\nUniform bound still needed.\n").unwrap();
    act(&mut h, Act::CaptureProofGap(passage::Passage {
        path: path.into(), line: 2, excerpt: "Uniform bound still needed.".into(),
    }));
    let session = h.state().session.as_ref().unwrap();
    let task = session.ix.tasks().find(|task| task.tags.iter().any(|tag| tag == "proof-gap")).unwrap();
    let anchor = passage::Passage::from_task(task).unwrap();
    assert_eq!(anchor.locate(&session.p).unwrap(), 2);
    std::fs::write(dir.path().join(path), "New heading\nLead-in\nUniform bound still needed.\n").unwrap();
    assert_eq!(anchor.locate(&session.p).unwrap(), 3);
    assert!(h.query_by_label("Proof passage · gap-test.md:2").is_some());
}

#[test]
fn a_passage_search_finds_records_and_explains_the_overlap() {
    let (_t, mut h) = demo();
    act(&mut h, Act::SearchPassage("Collatz trajectories and stopping time".into()));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if h.query_by_label("Collatz conjecture").is_some() {
            break;
        }
        assert!(Instant::now() < deadline, "related passage results should include the conjecture");
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
}

#[test]
fn viewing_never_changes_files() {
    let (t, mut h) = demo();
    let snap = |p: &Path| {
        let mut v = vec![];
        fn walk(p: &Path, v: &mut Vec<(PathBuf, Vec<u8>)>) {
            for e in std::fs::read_dir(p).unwrap().flatten() {
                let q = e.path();
                // Events and caches are the only things the application writes on its own.
                if q.ends_with("cache") || q.ends_with("events") {
                    continue;
                }
                if q.is_dir() { walk(&q, v) } else { v.push((q.clone(), std::fs::read(&q).unwrap())) }
            }
        }
        walk(p, &mut v);
        v.sort();
        v
    };
    let before = snap(t.path());
    for (tab, ..) in Tab::MAIN {
        act(&mut h, Act::Open(tab.clone()));
    }
    assert!(before == snap(t.path()));
}

#[test]
fn created_records_reach_the_disk_and_can_be_edited_and_deleted() {
    let (t, mut h) = demo();
    h.key_press_modifiers(Modifiers::COMMAND, Key::N);
    h.run_steps(3);
    let Some(Dialog::New { title, .. }) = &mut h.state_mut().dialog else { panic!("Ctrl+N opens the dialog") };
    *title = "A bound from the interface".into();
    h.run_steps(2);
    h.get_by_label("Create").click();
    h.run_steps(5);
    let find = |h: &H| h.state().session.as_ref().unwrap().ix.nodes().find(|n| n.title == "A bound from the interface").map(|n| n.id.clone());
    until(&mut h, "record indexed", |a| a.session.as_ref().unwrap().ix.nodes().any(|n| n.title == "A bound from the interface"));
    let id = find(&h).unwrap();
    let file = t.path().join(Project::record_rel(RecordKind::Node, &id));
    assert!(file.is_file());
    // Edit through the same buffer the form uses, then save with the shortcut.
    let s = h.state_mut().session.as_mut().unwrap();
    let Record::Node(n) = &mut s.records.get_mut(&id).unwrap().draft else { panic!() };
    n.statement = "$x \\le 1$".into();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run_steps(3);
    assert!(std::fs::read_to_string(&file).unwrap().contains("x \\\\le 1"));
    act(&mut h, Act::AskDelete(vec![id.clone()]));
    h.get_by_label("Move to trash").click();
    h.run_steps(4);
    assert!(!file.exists());
    assert!(t.path().join(".mathres/trash").read_dir().unwrap().next().is_some());
}

#[test]
fn external_edits_appear_and_conflicts_are_not_overwritten() {
    let (t, mut h) = demo();
    let (id, rel, json) = {
        let s = h.state().session.as_ref().unwrap();
        let n = s.ix.nodes().next().unwrap();
        (n.id.clone(), s.ix.entry(&n.id).unwrap().rel.clone(), s.ix.get(&n.id).unwrap().to_value())
    };
    let file = t.path().join(&rel);
    let write = |title: &str| {
        let mut v = json.clone();
        v["title"] = title.into();
        std::fs::write(&file, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    };
    write("Changed by an agent");
    let i = id.clone();
    until(&mut h, "external edit shows", move |a| a.session.as_ref().unwrap().ix.node(&i).unwrap().title == "Changed by an agent");
    let entry = h.state().session.as_ref().unwrap().log.last().unwrap();
    assert!(entry.text.ends_with("updated Changed by an agent"));
    h.get_by_label(&entry.text).click();
    h.run_steps(5);
    let Record::Node(n) = &mut h.state_mut().session.as_mut().unwrap().records.get_mut(&id).unwrap().draft else { panic!() };
    n.title = "My title".into();
    h.run_steps(2);
    write("Agent again");
    let i = id.clone();
    until(&mut h, "conflict detected", move |a| a.session.as_ref().unwrap().records[&i].conflict.is_some());
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run_steps(3);
    assert!(std::fs::read_to_string(&file).unwrap().contains("Agent again"));
    assert!(h.query_by_label("Keep my version").is_some() && h.query_by_label("Merge both").is_some());
    shot(&mut h, "Conflict");
    h.get_by_label("Keep my version").click();
    h.run_steps(3);
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run_steps(3);
    assert!(std::fs::read_to_string(&file).unwrap().contains("My title"));
}

#[test]
fn lean_check_result_links_open_record_tabs() {
    let temp = tempfile::tempdir().unwrap();
    copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/collatz-demo"), temp.path());
    let project = Project::open(temp.path()).unwrap();
    let index = Index::load(&project);
    let mut second = index.node("lem-even-step").unwrap().clone();
    second.id = "lem-even-step-alternate".into();
    second.title = "Alternate even step".into();
    second.lean = vec![LeanLink::Name("CollatzDemo.T_even".into())];
    project.save_record(&Record::Node(second), None, &Expect::New).unwrap();
    let historical = index.node("def-shortcut-map").unwrap();
    let historical_label = format!("{} (linked when checked)", historical.title);
    let result = Evidence {
        id: "ev-even-step".into(),
        declaration: "CollatzDemo.T_even".into(),
        source_file: "lean/CollatzDemo/Basic.lean".into(),
        records: vec!["lem-even-step".into(), historical.id.clone(), "removed-record".into()],
        ..Default::default()
    };
    project.save_record(&Record::Evidence(result), None, &Expect::New).unwrap();

    isolate();
    let mut h = start(Some(temp.path().to_path_buf()));
    act(&mut h, Act::Open(Tab::Record("ev-even-step".into())));
    assert!(h.query_all_by_label("Records using this theorem (3)").next().is_some());
    assert!(h.query_all_by_label("Even step").next().is_some());
    assert!(h.query_all_by_label(&historical_label).next().is_some());
    h.query_all_by_label("Alternate even step").next().unwrap().click();
    h.run_steps(5);
    assert!(h.state().session.as_ref().unwrap().records.contains_key("lem-even-step-alternate"));
}

#[test]
fn verification_asks_first() {
    let (_t, mut h) = demo();
    act(&mut h, Act::Verify(vec![]));
    assert!(h.query_by_label_contains("Run Lean verification?").is_some());
    shot(&mut h, "Approve");
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    let s = h.state().session.as_ref().unwrap();
    assert!(s.verify.running.is_none() && s.verify.queue.is_empty());
}

#[test]
fn project_markdown_links_open_inside_the_app() {
    let (t, mut h) = demo();
    let folder = t.path().join("notes");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("linked.md"), "# Linked research note").unwrap();
    act(&mut h, Act::Click(crate::mathview::Click::Url("notes/linked.md".into())));
    let s = h.state().session.as_ref().unwrap();
    assert_eq!(s.docs["notes/linked.md"].draft, "# Linked research note");
    assert!(h.query_by_label("External link").is_none());

    act(&mut h, Act::Click(crate::mathview::Click::Url("../outside.md".into())));
    assert!(!h.state().session.as_ref().unwrap().docs.contains_key("../outside.md"));
    act(&mut h, Act::Click(crate::mathview::Click::Url("https://example.com".into())));
    assert!(h.query_by_label("External link").is_some());
    assert!(h.query_by_label("Open in browser").is_some());
}

#[test]
fn a_literature_link_opens_the_saved_annotation_inside_the_project() {
    let (dir, mut h) = demo();
    let project = Project::open(dir.path()).unwrap();
    let reference = "ref-lagarias-1985";
    let rel = Project::record_rel(RecordKind::Reference, reference);
    let path = dir.path().join(&rel);
    let bytes = std::fs::read(&path).unwrap();
    let mut record: Reference = serde_json::from_slice(&bytes).unwrap();
    literature::set_annotations(&mut record, &[literature::Annotation {
        id: "note-page-3".into(), locator: "Theorem 2, page 3".into(),
        note: "Check the original assumptions.".into(), ..Default::default()
    }]);
    project.save_record(&Record::Reference(record), Some(&rel), &Expect::Hash(fsx::hash(&bytes))).unwrap();
    h.state_mut().session.as_mut().unwrap().refresh(&[rel]);
    until(&mut h, "saved annotation is indexed", |app| {
        app.session.as_ref().and_then(|session| session.ix.get(reference)).is_some_and(|record| {
            matches!(record.as_ref(), Record::Reference(reference) if literature::annotations(reference).iter().any(|note| note.id == "note-page-3"))
        })
    });
    act(&mut h, Act::Click(crate::mathview::Click::Url(format!("mathledger-ref:{reference}#note-page-3"))));
    until(&mut h, "linked reference opens", |app| {
        app.session.as_ref().is_some_and(|session| session.records.contains_key(reference))
    });
    assert!(h.query_by_label("Copy annotation link").is_some());
    assert!(h.query_by_label("External link").is_none());
}

#[test]
fn milestones_toolbar_creates_a_tagged_journal_entry() {
    let (t, mut h) = demo();
    h.get_by_label("Milestones").click();
    h.run_steps(4);
    assert!(h.query_by_label("No milestones yet.").is_some());
    h.get_by_label("+ New milestone").click();
    h.run_steps(4);
    let Some(Dialog::New { title, milestone: true, .. }) = &mut h.state_mut().dialog else { panic!("New milestone opens its creation dialog") };
    *title = "A research milestone".into();
    h.run_steps(2);
    h.get_by_label("Create").click();
    h.run_steps(5);

    let file = t.path().join(".mathres/journal/note-a-research-milestone.json");
    let entry: JournalEntry = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(entry.tags, [crate::views::MILESTONE_TAG]);
    act(&mut h, Act::Open(Tab::Milestones));
    assert!(h.query_by_label(&format!("{}  {}", &entry.at[..10], entry.title)).is_some());
}

#[test]
fn clicking_a_lean_line_shows_its_declaration_in_the_inspector() {
    let (_t, mut h) = demo();
    let file = "lean/CollatzDemo/Basic.lean";
    act(&mut h, Act::Source(file.into(), None));
    h.get_by_label("Line 11").click();
    h.run_steps(5);
    assert!(h.query_by_label("Lean declaration").is_some());
    assert!(h.query_by_label("theorem CollatzDemo.T_even").is_some());
    assert!(h.query_by_label("no verification evidence").is_some());
    assert!(!h.state().session.as_ref().unwrap().docs.contains_key(file));
}

#[test]
fn tab_menu_closes_tabs_in_the_clicked_group() {
    for (action, dashboard, library) in [
        ("Close Tabs to the Right", true, false),
        ("Close Tabs to the Left", false, true),
        ("Close Other Tabs", false, false),
    ] {
        let (_t, mut h) = demo();
        h.get_by_label("Dependency Graph").click_secondary();
        h.run_steps(3);
        h.get_by_label(action).click();
        h.run_steps(5);
        assert!(h.query_by_label("Dependency Graph").is_some(), "{action}");
        assert_eq!(h.query_all_by_label("Dashboard").count(), 1 + usize::from(dashboard), "{action}");
        assert_eq!(h.query_by_label("Mathematical Library").is_some(), library, "{action}");
        assert!(h.query_by_label("Console").is_some(), "{action}");
    }
}

#[test]
fn palette_finds_and_opens_records() {
    let (_t, mut h) = demo();
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    h.run_steps(3);
    h.event(eframe::egui::Event::Text("go to journal".into()));
    h.run_steps(3);
    shot(&mut h, "Palette");
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert!(h.query_by_label("Research journal").is_some());
}

#[test]
fn start_screen_and_bad_projects() {
    isolate();
    let mut h = start(None);
    assert!(h.query_by_label("New project…").is_some());
    shot(&mut h, "Welcome");
    let t = tempfile::tempdir().unwrap();
    std::fs::write(t.path().join("project.mathres"), "{ not json").unwrap();
    let h = start(Some(t.path().into()));
    assert!(h.state().session.is_none());
    assert!(h.query_by_label("Open project…").is_some());
}

#[test]
fn graph_nodes_can_be_selected_and_dragged() {
    let (_t, mut h) = demo();
    act(&mut h, Act::ShowInGraph("conj-collatz".into()));
    h.run_steps(6);
    let pos = |h: &H| h.state().v.graph.view.positions.get("conj-collatz").copied().unwrap();
    let before = pos(&h);
    let c = h.state().v.graph.canvas.center();
    act(&mut h, Act::Select("def-shortcut-map".into()));
    h.drag_at(c);
    h.step();
    h.hover_at(c + vec2(60.0, 30.0));
    h.step();
    h.hover_at(c + vec2(120.0, 60.0));
    h.step();
    h.drop_at(c + vec2(120.0, 60.0));
    h.run_steps(4);
    let (after, z) = (pos(&h), h.state().v.graph.view.zoom);
    assert!(((after[0] - before[0]) * z - 120.0).abs() < 2.0 && ((after[1] - before[1]) * z - 60.0).abs() < 2.0, "{before:?} {after:?} {z}");
    assert_eq!(h.state().session.as_ref().unwrap().focus.as_deref(), Some("conj-collatz"));
    shot(&mut h, "Dragged");
}

#[test]
#[ignore = "requires an installed Lean toolchain"]
fn approved_verification_runs_and_updates_statuses() {
    let (_t, mut h) = demo();
    act(&mut h, Act::Verify(vec![]));
    h.get_by_label("Run these commands").click();
    h.run_steps(3);
    assert!(h.state().session.as_ref().unwrap().verify.running.is_some());
    let t = Instant::now();
    while h.state().session.as_ref().unwrap().verify.running.is_some() || h.state().session.as_ref().unwrap().d.stats.formally_verified_declarations < 4 {
        assert!(t.elapsed() < Duration::from_secs(300), "{:#?}", h.state().session.as_ref().unwrap().verify.log);
        std::thread::sleep(Duration::from_millis(50));
        h.step();
    }
    act(&mut h, Act::Select("lem-trivial-cycle".into()));
    shot(&mut h, "Verified");
}

/// Frame times on a large project: `MATHRES_BIG=<project> cargo test --release -p mathres-studio large -- --ignored --nocapture`
#[test]
#[ignore = "needs a generated project in MATHRES_BIG"]
fn large_project_frame_times() {
    isolate();
    let t = Instant::now();
    let mut h = start(Some(std::env::var_os("MATHRES_BIG").expect("MATHRES_BIG").into()));
    println!("load to first usable frame: {:?}", t.elapsed());
    for tab in [Tab::Dashboard, Tab::Library, Tab::Obligations, Tab::Diagnostics, Tab::Graph] {
        let t = Instant::now();
        act(&mut h, Act::Open(tab.clone()));
        let first = t.elapsed() / 5;
        let mut v: Vec<Duration> = (0..60)
            .map(|_| {
                let t = Instant::now();
                h.step();
                t.elapsed()
            })
            .collect();
        v.sort();
        println!("{tab:?}: opening {first:?}/frame, then median {:?}, worst {:?}", v[30], v[59]);
    }
    shot(&mut h, "Large");
}

#[test]
fn large_files_are_streamed_read_only_and_can_be_searched() {
    let (t, mut h) = demo();
    // About 11 MB, above the default 8 MB threshold.
    let mut text = String::with_capacity(12 << 20);
    for i in 0..300_000 {
        text += &format!("theorem big_{i} : True := trivial\n");
    }
    std::fs::create_dir_all(t.path().join("big")).unwrap();
    std::fs::write(t.path().join("big/Huge.lean"), &text).unwrap();
    let rel = "big/Huge.lean".to_string();
    act(&mut h, Act::Source(rel.clone(), None));
    let t0 = Instant::now();
    while h.query_by_label_contains("streaming (auto)").is_none() || h.query_by_label("Line 1").is_none() {
        assert!(t0.elapsed() < Duration::from_secs(20), "streamed view did not appear");
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    assert!(h.query_by_label("Load whole").is_some());
    // Find streams through the file in the background and moves to the match.
    h.get_by_label("Find").focus();
    h.event(eframe::egui::Event::Text("big_250000 ".into()));
    h.run_steps(2);
    h.get_by_label("Next").click();
    let t0 = Instant::now();
    while h.query_by_label("Line 250001").is_none() {
        assert!(t0.elapsed() < Duration::from_secs(20), "search did not reach the match");
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    // Edit two lines in place and save: the rest is streamed, and the old version is kept.
    h.get_by_label("Edit lines").click();
    h.run_steps(3);
    let editor = h.get_by_role(eframe::egui::accesskit::Role::MultilineTextInput);
    editor.focus();
    h.run_steps(1);
    h.key_press_modifiers(eframe::egui::Modifiers::COMMAND, eframe::egui::Key::A);
    h.event(eframe::egui::Event::Text("theorem edited : True := trivial\ntheorem inserted : True := trivial".into()));
    h.run_steps(2);
    h.get_by_label("Apply").click();
    h.run_steps(2);
    assert!(h.query_by_label_contains("1 line changed").is_some());
    h.get_by_label("Save").click();
    h.run_steps(3);
    let saved = std::fs::read_to_string(t.path().join(&rel)).unwrap();
    let want = text.replacen("theorem big_250000 : True := trivial\n", "theorem edited : True := trivial\ntheorem inserted : True := trivial\n", 1);
    assert!(saved == want, "only the edited line changed");
    assert!(!t.path().join(".mathres/cache/backups/Huge.lean").exists(), "no backup copy");
    let text = saved;
    // The text editor does not load it, and nothing was written.
    act(&mut h, Act::Open(Tab::Doc(rel.clone())));
    assert!(h.query_by_label("View streamed").is_some());
    assert!(!h.state().session.as_ref().unwrap().docs.contains_key(&rel));
    assert_eq!(std::fs::read_to_string(t.path().join(&rel)).unwrap(), text);
}

#[test]
fn documents_and_diagrams_can_be_marked_listed_and_rendered() {
    let (t, mut h) = demo();
    std::fs::create_dir_all(t.path().join("docs/img")).unwrap();
    std::fs::write(t.path().join("docs/survey.md"), "# Survey of the corridor\n\nThe bound $|x| \\le t^2$ holds.\n\n![Figure](img/fig.png)\n").unwrap();
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/graph.png"), t.path().join("docs/img/fig.png")).unwrap();
    {
        let s = h.state_mut().session.as_mut().unwrap();
        mathres_core::documents::mark(&mut s.p, &["docs/survey.md".into()], mathres_core::model::DocKind::Document, "", "read first", &[]).unwrap();
        mathres_core::documents::mark(&mut s.p, &["docs/img/fig.png".into()], mathres_core::model::DocKind::Diagram, "Corridor figure", "", &["corridor".into()]).unwrap();
    }
    act(&mut h, Act::Open(Tab::Documents));
    wait_for(&mut h, |h| h.query_by_label("Survey of the corridor").is_some());
    shot(&mut h, "documents");
    act(&mut h, Act::Open(Tab::Diagrams));
    wait_for(&mut h, |h| h.query_by_label_contains("Corridor figure").is_some());
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(25));
        h.step();
    }
    shot(&mut h, "diagrams");
    // The note opens rendered: its text has no raw dollar signs or image syntax.
    act(&mut h, Act::Source("docs/survey.md".into(), None));
    h.run_steps(8);
    assert!(h.query_by_label("Rendered").is_some());
    assert!(h.query_by_label_contains("![Figure]").is_none());
    shot(&mut h, "rendered-note");
    let m = std::fs::read_to_string(t.path().join("project.mathres")).unwrap();
    assert!(m.contains("\"kind\": \"diagram\"") && m.contains("read first"));
    assert_eq!(std::fs::read_to_string(t.path().join("docs/survey.md")).unwrap().lines().next(), Some("# Survey of the corridor"));
}

#[test]
fn launch_screen_shows_recent_projects_as_cards() {
    let (t, h) = demo();
    drop(h);
    mathres_core::project::remember(t.path());
    let mut h = start(None);
    h.run_steps(4);
    let title = mathres_core::project::peek_title(t.path()).unwrap();
    assert!(h.query_all_by_label(&format!("Open {title}")).next().is_some());
    shot(&mut h, "launch-cards");
}


#[test]
fn image_uris_suit_the_file_loader() {
    use crate::mathview::file_uri;
    if cfg!(windows) {
        assert_eq!(file_uri(Path::new(r"\\?\E:\p\a b.png")), "file:///E:/p/a b.png");
        assert_eq!(file_uri(Path::new(r"C:\p\f.svg")), "file:///C:/p/f.svg");
        assert_eq!(file_uri(Path::new(r"\\?\UNC\srv\share\f.png")), "file://srv/share/f.png");
        assert_eq!(file_uri(Path::new(r"\\srv\share\f.png")), "file://srv/share/f.png");
    } else {
        assert_eq!(file_uri(Path::new("/home/u/f.png")), "file:///home/u/f.png");
    }
}

#[test]
fn a_very_long_proof_shows_its_beginning_in_the_inspector() {
    let (t, mut h) = demo();
    let id = h.state().session.as_ref().unwrap().ix.nodes().next().unwrap().id.clone();
    let rel = format!(".mathres/proofs/{id}.md");
    let para = "We bound the term $\\sum_{k} a_k$ by the previous step. ".repeat(20) + "\n\n";
    std::fs::write(t.path().join(&rel), para.repeat(3 * 1024 * 1024 / para.len())).unwrap();
    let t0 = Instant::now();
    while h.state().session.as_ref().unwrap().ix.docs.get(&rel).is_none_or(|d| d.text.len() < 1 << 20) {
        assert!(t0.elapsed() < Duration::from_secs(20), "proof was not indexed");
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    act(&mut h, Act::Select(id));
    h.get_by_label("Proof").click();
    h.run_steps(4);
    let start = Instant::now();
    h.run_steps(10);
    assert!(h.query_by_label_contains("Showing the first").is_some());
    assert!(start.elapsed() < Duration::from_secs(10), "ten frames took {:?}", start.elapsed());
}

fn wait_for(h: &mut Harness<'static, App>, ok: impl Fn(&Harness<'static, App>) -> bool) {
    let t0 = Instant::now();
    while !ok(h) {
        assert!(t0.elapsed() < Duration::from_secs(20), "timed out");
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
}

#[test]
fn closing_a_tab_returns_to_the_previously_viewed_one() {
    let (_t, mut h) = demo();
    act(&mut h, Act::Open(Tab::Documents));
    act(&mut h, Act::Open(Tab::Diagrams));
    act(&mut h, Act::Open(Tab::Documents));
    h.run_steps(2);
    act(&mut h, Act::Open(Tab::Tasks));
    h.run_steps(2);
    act(&mut h, Act::CloseTab(Tab::Tasks));
    h.run_steps(3);
    assert_eq!(h.state_mut().active_tab(), Some(Tab::Documents));
}

#[test]
fn svg_text_and_embedded_document_graphics_render() {
    use eframe::egui::{epaint::Primitive, load::ImagePoll, Color32};

    let (temp, mut h) = demo();
    let assets = temp.path().join("docs/assets");
    std::fs::create_dir_all(&assets).unwrap();
    image::RgbaImage::from_pixel(16, 16, image::Rgba([0, 255, 0, 255])).save(assets.join("figure.png")).unwrap();
    std::fs::write(assets.join("labels.svg"), r#"<svg xmlns="http://www.w3.org/2000/svg" width="220" height="60">
        <text x="5" y="35" font-family="Arial, DejaVu Sans, sans-serif" font-size="24" fill="red">Diagram labels</text>
    </svg>"#).unwrap();
    std::fs::write(temp.path().join("docs/graphics.md"),
        "# Embedded graphics\n\n![Raster](assets/figure.png)\n\n![SVG labels](assets/labels.svg)\n").unwrap();
    let raster_uri = crate::mathview::file_uri(&assets.join("figure.png"));
    let svg_uri = crate::mathview::file_uri(&assets.join("labels.svg"));
    let draws_image = |h: &H, uri: &str| {
        let textures = h.ctx.tex_manager();
        let textures = textures.read();
        h.ctx.tessellate(h.output().shapes.clone(), h.output().pixels_per_point)
            .iter().any(|primitive| match &primitive.primitive {
                Primitive::Mesh(mesh) => textures.meta(mesh.texture_id).is_some_and(|meta| meta.name == uri),
                _ => false,
            })
    };

    act(&mut h, Act::Source("docs/graphics.md".into(), None));
    wait_for(&mut h, |h| draws_image(h, &raster_uri) && draws_image(h, &svg_uri));
    assert!(h.query_by_label("Rendered").is_some());
    // A successfully loaded texture can still be blank when SVG text support is disabled.
    let ImagePoll::Ready { image } = h.ctx.try_load_image(&svg_uri, Default::default()).unwrap() else {
        panic!("The embedded SVG must already be loaded");
    };
    assert!(image.pixels().iter().filter(|pixel| **pixel == Color32::RED).count() > 20,
        "SVG text must produce visible red pixels");

    act(&mut h, Act::Source("docs/assets/labels.svg".into(), None));
    wait_for(&mut h, |h| draws_image(h, &svg_uri));
}
