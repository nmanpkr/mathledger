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
    assert!(h.state().session.as_ref().unwrap().unsaved().next().is_none(), "viewing must not modify anything");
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
