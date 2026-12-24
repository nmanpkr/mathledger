//! Application shell: docking workspace, side panels, command palette, dialogs and shortcuts.

use crate::graph_view;
use crate::mathview::{Click, MathCache, Renderer};
use crate::session::Session;
use crate::{editor, theme, views};
use eframe::egui::{self, vec2, Align, Align2, Button, Color32, Key, KeyboardShortcut, Layout, Modifiers, RichText, ScrollArea, Sense, TextEdit, Ui};
use egui_dock::{DockArea, DockState, NodeIndex, NodePath, SurfaceIndex, TabPath};
use mathres_core::project::{self, AgentsFile};
use mathres_core::validate::Severity;
use mathres_core::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub type Res<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tab {
    Dashboard,
    Graph,
    Library,
    Documents,
    Diagrams,
    Proofs,
    Tasks,
    Obligations,
    Obstructions,
    Experiments,
    References,
    Journal,
    Runs,
    DailyActivity,
    ShareProject,
    Manuscript,
    Unlocks,
    Milestones,
    History,
    Checkpoints,
    Verification,
    Diagnostics,
    Handoff,
    Inspector,
    Console,
    Record(String),
    Doc(String),
    Source(String),
}

impl Tab {
    pub const MAIN: &'static [(Tab, &'static str, &'static str)] = &[
        (Tab::Dashboard, "◫", "Dashboard"),
        (Tab::Graph, "⚯", "Graph"),
        (Tab::Library, "∑", "Library"),
        (Tab::Documents, "▤", "Documents"),
        (Tab::Diagrams, "◰", "Diagrams"),
        (Tab::Proofs, "¶", "Proofs"),
        (Tab::Tasks, "☑", "Tasks"),
        (Tab::Obligations, "○", "Obligations"),
        (Tab::Obstructions, "⊘", "Failures"),
        (Tab::Experiments, "∿", "Experiments"),
        (Tab::References, "❝", "References"),
        (Tab::Journal, "✎", "Journal"),
        (Tab::Unlocks, "↗", "Unlocks"),
        (Tab::Milestones, "◆", "Milestones"),
        (Tab::Verification, "✔", "Verification"),
        (Tab::Diagnostics, "⚠", "Diagnostics"),
        (Tab::Handoff, "⇪", "Handoff"),
        (Tab::Runs, "▷", "Runs"),
        (Tab::DailyActivity, "◷", "Daily"),
    ];
    pub fn title(&self) -> String {
        match self {
            Tab::Graph => "Dependency Graph".into(),
            Tab::Library => "Mathematical Library".into(),
            Tab::Proofs => "Proof Editor".into(),
            Tab::Obstructions => "Failures & Obstructions".into(),
            Tab::Handoff => "AI Handoff".into(),
            Tab::History => "Git History".into(),
            Tab::Checkpoints => "Compare Checkpoints".into(),
            Tab::DailyActivity => "Daily Activity".into(),
            Tab::ShareProject => "Share Project".into(),
            Tab::Manuscript => "Manuscript".into(),
            Tab::Unlocks => "What This Unlocks".into(),
            Tab::Record(s) => s.clone(),
            Tab::Doc(s) | Tab::Source(s) => s.rsplit('/').next().unwrap_or(s).into(),
            t => format!("{t:?}"),
        }
    }
}

/// Deferred effects. Views push these instead of reaching into the shell.
pub enum Act {
    Open(Tab),
    Select(String),
    ShowInGraph(String),
    Frontier(String),
    Unlocks(String),
    NewNode(Option<NodeType>, Option<[f32; 2]>),
    NewCounterexample(String),
    New(RecordKind),
    NewMilestone,
    AskDelete(Vec<String>),
    Verify(Vec<String>),
    Handoff(Vec<String>),
    Source(String, Option<usize>),
    InspectLeanLine(String, usize),
    SearchPassage(String),
    CaptureProofGap(passage::Passage),
    Click(Click),
    CloseTab(Tab),
}

/// What every view gets to work with.
pub struct Cx<'a> {
    pub s: &'a mut Session,
    pub v: &'a mut views::Views,
    pub math: &'a mut MathCache,
    pub acts: &'a mut Vec<Act>,
}

impl Cx<'_> {
    /// Render mathematical Markdown and forward link clicks.
    pub fn math(&mut self, ui: &mut Ui, src: &str, size: f32) {
        // Everything rendered is laid out every frame, so very long text shows its beginning only.
        const LIMIT: usize = 256 * 1024;
        if src.len() > LIMIT {
            let mut cut = LIMIT;
            while !src.is_char_boundary(cut) {
                cut -= 1;
            }
            let cut = src[..cut].rfind("\n\n").filter(|&c| c > LIMIT / 2).unwrap_or(cut);
            self.math(ui, &src[..cut], size);
            ui.separator();
            ui.weak(format!(
                "Showing the first {} KB of {:.1} MB. Open the file to read all of it: long files stream, so they stay fast.",
                cut / 1024,
                src.len() as f64 / 1048576.0
            ));
            return;
        }
        let ix = self.s.ix.clone();
        let title = |id: &str| ix.get(id).map(|r| r.title());
        let mut r = Renderer { cache: self.math, size, click: None, title: &title, images: None };
        r.show(ui, src);
        if let Some(c) = r.click {
            self.acts.push(Act::Click(c));
        }
    }
    /// Render a project note: like `math`, with images resolved inside the project relative to `rel`.
    pub fn note(&mut self, ui: &mut Ui, rel: &str, src: &str, size: f32) {
        let ix = self.s.ix.clone();
        let title = |id: &str| ix.get(id).map(|r| r.title());
        let dir = rel.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
        let base = crate::mathview::ImageBase { root: self.s.p.root.clone(), dir };
        let mut r = Renderer { cache: self.math, size, click: None, title: &title, images: Some(&base) };
        r.show(ui, src);
        if let Some(c) = r.click {
            self.acts.push(Act::Click(c));
        }
    }
    /// Clickable record reference with title on hover.
    pub fn link(&mut self, ui: &mut Ui, id: &str) {
        let rec = self.s.ix.get(id).cloned();
        let (c, hover) = match &rec {
            Some(r) => (theme::ACCENT, r.title()),
            None => (theme::color(Tone::Red), "This record does not exist".into()),
        };
        let r = ui.add(egui::Label::new(RichText::new(id).color(c)).sense(Sense::click())).on_hover_text(hover).on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.clicked() && rec.is_some() {
            self.acts.push(Act::Select(id.into()));
        }
        if r.double_clicked() && rec.is_some() {
            self.acts.push(Act::Open(Tab::Record(id.into())));
        }
    }
    pub fn links(&mut self, ui: &mut Ui, ids: &[String]) {
        ui.horizontal_wrapped(|ui| ids.iter().for_each(|i| self.link(ui, i)));
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Explorer,
    Search,
}

pub(crate) enum Dialog {
    Notation(String),
    NewProject { dir: String, title: String, desc: String },
    Agents,
    Migrate(Box<Project>),
    New { kind: RecordKind, ty: NodeType, title: String, id: String, pos: Option<[f32; 2]>, from: String, to: String, edge: EdgeKind, milestone: bool },
    Delete(Vec<String>),
    Verify(Vec<lean::Plan>, Vec<String>),
    Settings(Box<Manifest>, String),
    Unsaved { quit: bool },
    Shortcuts,
    SaveLayout(String),
}

#[derive(Default)]
struct Palette {
    text: String,
    sel: usize,
    fresh: bool,
}

pub struct App {
    pub(crate) session: Option<Session>,
    dock: DockState<Tab>,
    /// Tabs in the order they were last viewed, most recent last; closing a tab returns to the previous one.
    tab_history: Vec<Tab>,
    pub(crate) v: views::Views,
    math: MathCache,
    acts: Vec<Act>,
    side: Side,
    side_open: bool,
    by_area: bool,
    search: String,
    related_search: bool,
    related_submit: bool,
    related_hits: Vec<search::RelatedHit>,
    related_worker: Option<std::sync::mpsc::Receiver<Vec<search::RelatedHit>>>,
    focus_search: bool,
    palette: Option<Palette>,
    pub(crate) dialog: Option<Dialog>,
    error: Option<String>,
    recent: Vec<PathBuf>,
    quitting: bool,
}

fn default_dock() -> DockState<Tab> {
    let mut d = DockState::new(vec![Tab::Dashboard, Tab::Graph, Tab::Library, Tab::Tasks, Tab::Obligations]);
    let [main, _] = d.main_surface_mut().split_right(NodeIndex::root(), 0.74, vec![Tab::Inspector]);
    d.main_surface_mut().split_below(main, 0.8, vec![Tab::Console, Tab::Diagnostics]);
    d
}

fn layouts_dir() -> PathBuf {
    fsx::config_dir().join("workspaces")
}
fn load_dock(name: &str) -> Option<DockState<Tab>> {
    let d: DockState<Tab> = serde_json::from_slice(&std::fs::read(layouts_dir().join(format!("{name}.json"))).ok()?).ok()?;
    let any = d.iter_all_tabs().next().is_some();
    any.then_some(d)
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, start: Option<PathBuf>) -> App {
        theme::install(&cc.egui_ctx);
        // Local images in rendered notes. Only project files are passed to the loaders; nothing is fetched from the network.
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let mut a = App {
            session: None,
            dock: default_dock(),
            tab_history: Vec::new(),
            v: Default::default(),
            math: Default::default(),
            acts: vec![],
            side: Side::Explorer,
            side_open: true,
            by_area: false,
            search: String::new(),
            related_search: false,
            related_submit: false,
            related_hits: vec![],
            related_worker: None,
            focus_search: false,
            palette: None,
            dialog: None,
            error: None,
            recent: project::recent(),
            quitting: false,
        };
        if let Some(p) = start {
            a.open(&p, &cc.egui_ctx);
        }
        a
    }

    fn open(&mut self, path: &Path, ctx: &egui::Context) {
        self.error = None;
        match Project::open(path) {
            Ok(p) if p.needs_migration() => self.dialog = Some(Dialog::Migrate(Box::new(p))),
            Ok(p) => self.start(p, ctx),
            Err(e) => self.error = Some(format!("{}: {e}", path.display())),
        }
    }
    fn start(&mut self, p: Project, ctx: &egui::Context) {
        self.store_dock();
        project::remember(&p.root);
        self.recent = project::recent();
        self.v = views::Views::default();
        self.related_worker = None;
        self.related_hits.clear();
        self.dock = load_dock(&p.manifest.project_id).unwrap_or_else(default_dock);
        if let Some((t, ..)) = Tab::MAIN.iter().find(|(_, _, n)| n.eq_ignore_ascii_case(&p.manifest.preferences.default_tab)) {
            self.show_tab(t.clone());
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{} — MathLedger", p.manifest.title)));
        self.session = Some(Session::open(p, ctx));
    }
    fn store_dock(&self) {
        if let Some(s) = &self.session {
            self.save_dock(&s.p.manifest.project_id);
        }
    }
    fn save_dock(&self, name: &str) {
        if ids::check(name).is_err() {
            return;
        }
        if let Ok(b) = serde_json::to_vec(&self.dock) {
            let _ = fsx::atomic_write(&layouts_dir().join(format!("{name}.json")), &b, &Expect::Any, None);
        }
    }

    /// Focus a tab, opening it next to the main documents if necessary.
    pub fn show_tab(&mut self, t: Tab) {
        if let Some(p) = self.dock.find_tab(&t) {
            let _ = self.dock.set_active_tab(p);
            self.dock.set_focused_node_and_surface(p.node_path());
            return;
        }
        let home = self
            .dock
            .iter_all_tabs()
            .find(|(p, t)| p.surface == SurfaceIndex::main() && !matches!(t, Tab::Inspector | Tab::Console | Tab::Diagnostics))
            .map(|(p, _)| p.node_path());
        match home {
            Some(n) => self.dock.set_focused_node_and_surface(n),
            None => {
                if self.dock.main_surface().is_empty() {
                    self.dock.main_surface_mut().push_to_first_leaf(t);
                } else {
                    self.dock.main_surface_mut().split_left(NodeIndex::root(), 0.7, vec![t]);
                }
                return;
            }
        }
        self.dock.push_to_focused_leaf(t);
        // New tabs go at the end of the bar: scroll it there so the tab and its close button are visible.
        if let Some(n) = self.dock.focused_leaf() {
            if let Ok(leaf) = self.dock.leaf_mut(n) {
                leaf.scroll = -1.0e7;
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn active_tab(&mut self) -> Option<Tab> {
        self.dock.find_active_focused().map(|(_, t)| t.clone())
    }

    /// Remember the viewed tab, and after a tab closes, return to the one viewed before it.
    fn track_tabs(&mut self) {
        let closed = self.tab_history.last().is_some_and(|t| self.dock.find_tab(t).is_none());
        self.tab_history.retain(|t| self.dock.find_tab(t).is_some());
        if closed {
            if let Some(prev) = self.tab_history.last().cloned() {
                self.show_tab(prev);
            }
        }
        if let Some((_, t)) = self.dock.find_active_focused() {
            let t = t.clone();
            if self.tab_history.last() != Some(&t) {
                self.tab_history.retain(|x| x != &t);
                self.tab_history.push(t);
                if self.tab_history.len() > 100 {
                    self.tab_history.remove(0);
                }
            }
        }
    }

    #[cfg(test)]
    pub fn push(&mut self, a: Act) {
        self.acts.push(a);
    }

    fn run_acts(&mut self) {
        for a in std::mem::take(&mut self.acts) {
            let Some(s) = &mut self.session else { return };
            match a {
                Act::Open(t) => {
                    match &t {
                        Tab::Record(id) => {
                            if !s.edit_record(id) {
                                s.toast(format!("{id} has no valid version to edit"), true);
                                continue;
                            }
                            s.select(&id.clone());
                            self.v.lean_line = None;
                        }
                        // The tab explains why and offers the streamed view instead of loading the file.
                        Tab::Doc(rel) if editor::too_large_to_edit(s, rel) => {}
                        Tab::Doc(rel) => {
                            if let Err(e) = s.edit_doc(rel) {
                                s.toast(format!("{rel}: {e}"), true);
                                continue;
                            }
                        }
                        _ => {}
                    }
                    self.show_tab(t);
                }
                Act::Select(id) => {
                    s.select(&id);
                    self.v.lean_line = None;
                    if self.dock.find_tab(&Tab::Inspector).is_none() {
                        self.dock.main_surface_mut().split_right(NodeIndex::root(), 0.74, vec![Tab::Inspector]);
                    }
                }
                Act::ShowInGraph(id) => {
                    s.select(&id);
                    self.v.lean_line = None;
                    self.v.graph.center_on = Some(id);
                    self.show_tab(Tab::Graph);
                }
                Act::Frontier(id) => {
                    self.v.target = Some(id);
                    self.show_tab(Tab::Obligations);
                }
                Act::NewNode(ty, pos) => self.new_dialog(RecordKind::Node, ty, pos),
                Act::New(k) => self.new_dialog(k, None, None),
                Act::NewMilestone => {
                    self.new_dialog(RecordKind::Journal, None, None);
                    if let Some(Dialog::New { milestone, .. }) = &mut self.dialog {
                        *milestone = true;
                    }
                }
                Act::AskDelete(v) => self.dialog = Some(Dialog::Delete(v)),
                Act::Verify(ids) => {
                    let (plans, problems) = verify::plans(&s.p, &s.ix, &ids);
                    if plans.is_empty() {
                        let why = if problems.is_empty() { "No Lean declarations are linked".into() } else { problems.join("; ") };
                        s.toast(why, true);
                    } else {
                        self.dialog = Some(Dialog::Verify(plans, problems));
                    }
                }
                Act::Handoff(ids) => {
                    self.v.handoff.opts.focus = ids;
                    self.v.handoff.result = None;
                    self.show_tab(Tab::Handoff);
                }
                Act::Source(rel, line) => {
                    self.v.goto_line = line.map(|l| (rel.clone(), l));
                    self.v.lean_line = None;
                    self.show_tab(Tab::Source(rel));
                }
                Act::InspectLeanLine(rel, line) => {
                    let source = self.dock.find_tab(&Tab::Source(rel.clone()));
                    self.v.lean_line = Some((rel, line));
                    match self.dock.find_tab(&Tab::Inspector) {
                        None => {
                            self.dock.main_surface_mut().split_right(NodeIndex::root(), 0.74, vec![Tab::Inspector]);
                        }
                        Some(path) if source.is_none_or(|source| source.node_path() != path.node_path()) => {
                            let _ = self.dock.set_active_tab(path);
                        }
                        _ => {}
                    }
                }
                Act::Click(Click::Record(id)) => {
                    s.select(&id);
                    self.v.lean_line = None;
                }
                Act::NewCounterexample(target) => {
                    let Some(claim) = s.ix.node(&target) else { continue };
                    let title = format!("Candidate counterexample to {}", claim.title);
                    let id = ids::generate("cex", &claim.id, |id| s.ix.exists(id));
                    let mut node = Node { id: id.clone(), title, kind: NodeType::Counterexample, created: fsx::now(), ..Default::default() };
                    counterexample::set(&mut node, &counterexample::Candidate { targets: vec![target], ..Default::default() });
                    if s.create(Record::Node(node)) {
                        self.acts.push(Act::Open(Tab::Record(id)));
                    }
                }
                Act::CaptureProofGap(anchor) => {
                    let title = "Resolve proof gap";
                    let id = ids::generate("task", title, |id| s.ix.exists(id));
                    let mut task = Task {
                        id: id.clone(), title: title.into(), description: anchor.excerpt.clone(),
                        tags: vec!["proof-gap".into()], created: fsx::now(), modified: fsx::now(), ..Default::default()
                    };
                    if let Some(owner) = anchor.path.strip_prefix(".mathres/proofs/").and_then(|path| path.strip_suffix(".md")) {
                        if s.ix.node(owner).is_some() {
                            task.records.push(owner.into());
                        }
                    }
                    anchor.attach(&mut task);
                    if s.create(Record::Task(task)) {
                        self.acts.push(Act::Open(Tab::Record(id)));
                    }
                }
                Act::Click(Click::Notation(text)) => {
                    self.dialog = Some(Dialog::Notation(text.chars().take(2400).collect()));
                }
                Act::SearchPassage(text) | Act::Click(Click::Search(text)) => {
                    self.search = text.chars().take(2400).collect();
                    self.side = Side::Search;
                    self.side_open = true;
                    self.related_search = true;
                    self.related_submit = true;
                }
                Act::Unlocks(id) => {
                    self.v.unlocks.subject = Some(id);
                    self.show_tab(Tab::Unlocks);
                }
                Act::Click(Click::Url(u)) => {
                    if let Some((reference, annotation)) = u.strip_prefix("mathledger-ref:").and_then(|link| link.split_once('#')) {
                        let found = s.ix.get(reference).is_some_and(|record| match record.as_ref() {
                            Record::Reference(reference) => literature::annotations(reference).iter().any(|note| note.id == annotation),
                            _ => false,
                        });
                        if found {
                            self.v.literature_target = Some((reference.into(), annotation.into()));
                            self.acts.push(Act::Open(Tab::Record(reference.into())));
                        } else {
                            s.toast(format!("Literature annotation is missing: {reference}#{annotation}"), true);
                        }
                        continue;
                    }
                    if u.contains(':') || u.starts_with("//") {
                        // External links in project files are untrusted: show the target before opening.
                        self.v.url = Some(u);
                        continue;
                    }
                    let path = u.split('#').next().unwrap_or_default().replace('\\', "/");
                    let rel = path.trim_start_matches("./");
                    if !mathres_core::fsx::resolve(&s.p.root, rel).is_ok_and(|path| path.is_file()) {
                        s.toast(format!("Cannot open project link: {u}"), true);
                        continue;
                    }
                    if rel.ends_with(".md") {
                        match s.edit_doc(rel) {
                            Ok(()) => self.show_tab(Tab::Doc(rel.into())),
                            Err(e) => s.toast(format!("{rel}: {e}"), true),
                        }
                    } else {
                        self.v.lean_line = None;
                        self.show_tab(Tab::Source(rel.into()));
                    }
                }
                Act::CloseTab(t) => {
                    if let Some(p) = self.dock.find_tab(&t) {
                        self.dock.remove_tab(p);
                    }
                }
            }
        }
    }

    fn new_dialog(&mut self, kind: RecordKind, ty: Option<NodeType>, pos: Option<[f32; 2]>) {
        self.dialog = Some(Dialog::New { kind, ty: ty.unwrap_or_default(), title: String::new(), id: String::new(), pos, from: String::new(), to: String::new(), edge: EdgeKind::RelatedTo, milestone: false });
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)));
        let c = Modifiers::COMMAND;
        if self.session.is_none() {
            return;
        }
        if hit(c | Modifiers::SHIFT, Key::P) || hit(c, Key::P) {
            self.palette = Some(Palette { fresh: true, ..Default::default() });
        }
        if hit(c, Key::N) {
            self.new_dialog(RecordKind::Node, None, None);
        }
        if hit(c, Key::B) {
            self.side_open = !self.side_open;
        }
        if hit(c | Modifiers::SHIFT, Key::F) {
            (self.side_open, self.side, self.focus_search) = (true, Side::Search, true);
        }
        if hit(c, Key::J) {
            self.toggle(Tab::Console);
        }
        const DIGITS: [Key; 9] = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        for (i, k) in DIGITS.iter().enumerate() {
            if hit(c, *k) {
                self.show_tab(Tab::MAIN[i].0.clone());
            }
        }
        let Some(s) = &mut self.session else { return };
        if hit(c, Key::S) && s.save_all() {
            s.note("saved all changes");
        }
        if hit(Modifiers::ALT, Key::ArrowLeft) {
            s.go(true);
        }
        if hit(Modifiers::ALT, Key::ArrowRight) {
            s.go(false);
        }
        if hit(Modifiers::NONE, Key::F5) {
            s.rescan();
        }
    }
    fn toggle(&mut self, t: Tab) {
        match self.dock.find_tab(&t) {
            Some(p) => {
                self.dock.remove_tab(p);
            }
            None if t == Tab::Console => {
                self.dock.main_surface_mut().split_below(NodeIndex::root(), 0.78, vec![t]);
            }
            None => self.show_tab(t),
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.math.begin_frame();
        // Ctrl + mouse wheel zooms the interface (Ctrl + plus/minus/0 are handled by egui).
        let (ctrl, delta) = ctx.input(|i| (i.modifiers.command, i.zoom_delta()));
        if ctrl && (delta - 1.0).abs() > 1e-4 && !zoom_claimed(&ctx) {
            set_zoom(&ctx, ctx.zoom_factor() * delta);
        }
        if let Some(s) = &mut self.session {
            s.poll();
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            let unsaved = self.session.as_mut().is_some_and(|s| !s.save_all() || s.unsaved().next().is_some());
            if unsaved {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.dialog = Some(Dialog::Unsaved { quit: true });
            }
        }
        self.shortcuts(&ctx);
        if self.session.is_none() {
            self.welcome(ui);
        } else {
            self.workspace(ui);
        }
        self.run_acts();
        self.palette(&ctx);
        self.dialogs(&ctx);
        self.toasts(&ctx);
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.store_dock();
    }
}

// --- Panels --------------------------------------------------------------------------------------

struct Viewer<'a> {
    cx: Cx<'a>,
    tabs: Vec<(TabPath, Tab)>,
}
impl egui_dock::TabViewer for Viewer<'_> {
    type Tab = Tab;
    fn id(&mut self, t: &mut Tab) -> egui::Id {
        egui::Id::unique(format!("{t:?}"))
    }
    fn title(&mut self, t: &mut Tab) -> egui::WidgetText {
        let dirty = match t {
            Tab::Record(id) => self.cx.s.records.get(id).is_some_and(|e| e.dirty()),
            Tab::Doc(r) => self.cx.s.docs.get(r).is_some_and(|e| e.draft != e.saved),
            _ => false,
        };
        let mut s = t.title();
        if s.chars().count() > 34 {
            s = s.chars().take(33).collect::<String>() + "…";
        }
        if dirty { format!("{s} •").into() } else { s.into() }
    }
    fn ui(&mut self, ui: &mut Ui, t: &mut Tab) {
        let cx = &mut self.cx;
        ui.push_id(format!("{t:?}"), |ui| match t {
            Tab::Graph => graph_view::ui(cx, ui),
            Tab::Library => padded(ui, |ui| views::library(cx, ui)),
            Tab::Documents => padded(ui, |ui| crate::docs_view::documents(cx, ui)),
            Tab::Diagrams => padded(ui, |ui| crate::docs_view::diagrams(cx, ui)),
            Tab::Tasks => padded(ui, |ui| views::tasks(cx, ui)),
            Tab::Diagnostics => padded(ui, |ui| views::diagnostics(cx, ui)),
            Tab::Console => padded(ui, |ui| views::console(cx, ui)),
            Tab::Record(id) => padded(ui, |ui| editor::record(cx, ui, id)),
            Tab::Doc(rel) => padded(ui, |ui| editor::document(cx, ui, rel)),
            Tab::Source(rel) => padded(ui, |ui| editor::source(cx, ui, rel)),
            Tab::Handoff => padded(ui, |ui| views::handoff(cx, ui)),
            t => {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    padded(ui, |ui| match t {
                        Tab::Dashboard => views::dashboard(cx, ui),
                        Tab::Proofs => views::proofs(cx, ui),
                        Tab::Obligations => views::obligations(cx, ui),
                        Tab::Obstructions => views::obstructions(cx, ui),
                        Tab::Experiments => views::experiments(cx, ui),
                        Tab::References => views::references(cx, ui),
                        Tab::Journal => views::journal(cx, ui),
                        Tab::Runs => crate::run_view::run_tab(cx, ui),
                        Tab::DailyActivity => crate::run_view::daily_tab(cx, ui),
                        Tab::ShareProject => crate::share_view::ui(cx, ui),
                        Tab::Manuscript => crate::manuscript_view::ui(cx, ui),
                        Tab::Unlocks => crate::unlock_view::ui(cx, ui),
                        Tab::Milestones => views::milestones(cx, ui),
                        Tab::History => views::history(cx, ui),
                        Tab::Checkpoints => crate::checkpoint_view::ui(cx, ui),
                        Tab::Verification => views::verification(cx, ui),
                        _ => editor::inspector(cx, ui),
                    })
                });
            }
        });
    }
    fn context_menu(&mut self, ui: &mut Ui, tab: &mut Tab, group: NodePath) {
        let tabs: Vec<_> = self.tabs.iter().filter(|(path, _)| path.surface == group.surface && path.node == group.node).map(|(_, tab)| tab).collect();
        let Some(index) = tabs.iter().position(|&candidate| candidate == tab) else { return };
        let (left, right) = (&tabs[..index], &tabs[index + 1..]);
        let mut closing = Vec::new();
        if ui.add_enabled(!right.is_empty(), Button::new("Close Tabs to the Right")).clicked() {
            closing.extend(right.iter().copied().cloned());
        }
        if ui.add_enabled(!left.is_empty(), Button::new("Close Tabs to the Left")).clicked() {
            closing.extend(left.iter().copied().cloned());
        }
        if ui.add_enabled(tabs.len() > 1, Button::new("Close Other Tabs")).clicked() {
            closing.extend(left.iter().chain(right).copied().cloned());
        }
        if !closing.is_empty() {
            ui.close();
            for mut candidate in closing {
                if matches!(self.on_close(&mut candidate), egui_dock::tab_viewer::OnCloseResponse::Close) {
                    self.cx.acts.push(Act::CloseTab(candidate));
                }
            }
        }
    }
    fn on_close(&mut self, t: &mut Tab) -> egui_dock::tab_viewer::OnCloseResponse {
        if let Tab::Source(file) = t {
            self.cx.v.lean_line.take_if(|(selected, _)| selected == file);
        }
        // Closing a tab must never drop edits: keep the buffer (and the tab) if saving fails.
        let ok = match t {
            Tab::Record(id) => match self.cx.s.records.get(id) {
                Some(e) if e.rel.is_none() => {
                    self.cx.s.records.remove(id);
                    true
                }
                _ => self.cx.s.save_record(id) && self.cx.s.records.remove(id).is_some(),
            },
            Tab::Doc(r) => {
                let clean = self.cx.s.docs.get(r).is_none_or(|e| e.draft == e.saved);
                (clean || self.cx.s.save_doc(r)) && (self.cx.s.docs.remove(r).is_some() || clean)
            }
            _ => true,
        };
        if ok || !matches!(t, Tab::Record(id) if self.cx.s.records.contains_key(id)) && !matches!(t, Tab::Doc(_)) {
            egui_dock::tab_viewer::OnCloseResponse::Close
        } else {
            self.cx.s.toast("This tab has changes that could not be saved", true);
            egui_dock::tab_viewer::OnCloseResponse::Focus
        }
    }
    fn scroll_bars(&self, _: &Tab) -> [bool; 2] {
        [false, false]
    }
}

/// Called by views that zoom their own content (images, the graph) while the pointer is over them,
/// so Ctrl + wheel zooms that content instead of the whole interface.
pub fn claim_zoom(ctx: &egui::Context) {
    let n = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("zoom-claimed"), n));
}

fn zoom_claimed(ctx: &egui::Context) -> bool {
    let n = ctx.cumulative_frame_nr();
    ctx.data(|d| d.get_temp::<u64>(egui::Id::unique("zoom-claimed"))).is_some_and(|f| f + 1 >= n)
}

/// Interface zoom, kept within a usable range.
fn set_zoom(ctx: &egui::Context, z: f32) {
    let z = (z * 100.0).round() / 100.0;
    ctx.set_zoom_factor(z.clamp(0.5, 3.0));
}

pub fn padded<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 8)).show(ui, f).inner
}

impl App {
    fn workspace(&mut self, ui: &mut Ui) {
        let bar = egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(8, 3));
        egui::Panel::top("menu").frame(bar).show(ui, |ui| self.menu(ui));
        egui::Panel::bottom("status").frame(bar).show(ui, |ui| self.status(ui));
        egui::Panel::left("activity").exact_size(82.0).resizable(false).frame(egui::Frame::new().fill(theme::BG).inner_margin(4)).show(ui, |ui| self.activity(ui));
        if self.side_open {
            let f = egui::Frame::new().fill(theme::PANEL).inner_margin(8);
            egui::Panel::left("side").default_size(250.0).min_size(170.0).frame(f).show(ui, |ui| self.side(ui));
        }
        let Some(s) = &mut self.session else { return };
        let style = theme::dock_style(ui.style());
        let tabs = self.dock.iter_all_tabs().map(|(path, tab)| (path, tab.clone())).collect();
        let mut v = Viewer { cx: Cx { s, v: &mut self.v, math: &mut self.math, acts: &mut self.acts }, tabs };
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG)).show(ui, |ui| {
            DockArea::new(&mut self.dock).style(style).show_leaf_collapse_buttons(false).show_leaf_close_all_buttons(false).show_inside(ui, &mut v);
        });
        self.track_tabs();
    }

    fn menu(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.menu_button("Project", |ui| {
                if ui.button("New project…").clicked() {
                    self.dialog = Some(Dialog::NewProject { dir: String::new(), title: String::new(), desc: String::new() });
                }
                if ui.button("Open…").clicked() {
                    self.pick(ui.ctx());
                }
                ui.menu_button("Recent", |ui| {
                    for p in self.recent.clone() {
                        if ui.button(p.display().to_string()).clicked() && self.leave() {
                            self.open(&p, ui.ctx());
                        }
                    }
                });
                ui.separator();
                if ui.button("Project settings…").clicked() {
                    self.settings();
                }
                if ui.button("Share Project…").clicked() && self.session.is_some() {
                    self.show_tab(Tab::ShareProject);
                }
                if ui.button("Manuscript").clicked() && self.session.is_some() {
                    self.show_tab(Tab::Manuscript);
                }
                if ui.button("AGENTS.md integration…").clicked() {
                    self.dialog = Some(Dialog::Agents);
                }
                if ui.button("Rescan files  (F5)").clicked() {
                    self.session.iter_mut().for_each(|s| s.rescan());
                }
                ui.separator();
                if ui.button("Close project").clicked() && self.leave() {
                    self.store_dock();
                    self.session = None;
                }
            });
            ui.menu_button("Edit", |ui| {
                if ui.button("Save all  (Ctrl+S)").clicked() {
                    self.session.iter_mut().for_each(|s| {
                        s.save_all();
                    });
                }
                ui.separator();
                for k in [RecordKind::Node, RecordKind::Edge, RecordKind::Task, RecordKind::Experiment, RecordKind::Reference, RecordKind::Journal] {
                    if ui.button(format!("New {}…", k.label().to_lowercase())).clicked() {
                        self.new_dialog(k, None, None);
                    }
                }
            });
            ui.menu_button("View", |ui| {
                ui.horizontal(|ui| {
                    ui.label("Zoom");
                    let z = ui.ctx().zoom_factor();
                    if ui.button("−").on_hover_text("Zoom out (Ctrl + minus, or Ctrl + wheel)").clicked() {
                        set_zoom(ui.ctx(), z / 1.1);
                    }
                    if ui.button(format!("{:.0}%", z * 100.0)).on_hover_text("Reset to 100% (Ctrl + 0)").clicked() {
                        set_zoom(ui.ctx(), 1.0);
                    }
                    if ui.button("+").on_hover_text("Zoom in (Ctrl + plus, or Ctrl + wheel)").clicked() {
                        set_zoom(ui.ctx(), z * 1.1);
                    }
                });
                ui.separator();
                for (t, i, _) in Tab::MAIN {
                    if ui.button(format!("{i}  {}", t.title())).clicked() {
                        self.show_tab(t.clone());
                    }
                }
                for t in [Tab::Inspector, Tab::Console, Tab::History, Tab::Checkpoints] {
                    if ui.button(format!("▫  {}", t.title())).clicked() {
                        self.show_tab(t);
                    }
                }
                ui.separator();
                ui.menu_button("Workspace layout", |ui| {
                    if ui.button("Reset to default").clicked() {
                        self.dock = default_dock();
                    }
                    if ui.button("Save current as…").clicked() {
                        self.dialog = Some(Dialog::SaveLayout(String::new()));
                    }
                    let names: Vec<String> = std::fs::read_dir(layouts_dir())
                        .into_iter()
                        .flatten()
                        .flatten()
                        .filter_map(|e| e.file_name().to_string_lossy().strip_prefix("named-")?.strip_suffix(".json").map(String::from))
                        .collect();
                    for n in names {
                        if ui.button(&n).clicked() {
                            if let Some(d) = load_dock(&format!("named-{n}")) {
                                self.dock = d;
                            }
                        }
                    }
                });
            });
            if ui.button("Command palette").on_hover_text("Ctrl+P").clicked() {
                self.palette = Some(Palette { fresh: true, ..Default::default() });
            }
            if ui.button("Help").clicked() {
                self.dialog = Some(Dialog::Shortcuts);
            }
            ui.separator();
            if let Some(s) = &mut self.session {
                if ui.add_enabled(s.can_go(true), Button::new("◀")).on_hover_text("Previous record (Alt+Left)").clicked() {
                    s.go(true);
                }
                if ui.add_enabled(s.can_go(false), Button::new("▶")).on_hover_text("Next record (Alt+Right)").clicked() {
                    s.go(false);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(&s.p.manifest.title).color(theme::DIM)).on_hover_text(s.p.root.display().to_string());
                });
            }
        });
    }

    fn status(&mut self, ui: &mut Ui) {
        let Some(s) = &mut self.session else { return };
        let mut open = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let small = |t: String| RichText::new(t).size(12.0);
            if s.loading {
                ui.spinner();
                ui.label(small("Indexing project…".into()));
                return;
            }
            let count = |v| s.d.diagnostics.iter().filter(|d| d.severity == v).count();
            let (e, w) = (count(Severity::Error), count(Severity::Warning));
            let c = if e > 0 { theme::color(Tone::Red) } else if w > 0 { theme::color(Tone::Yellow) } else { theme::DIM };
            let r = ui.add(egui::Label::new(small(format!("✖ {e} errors  ⚠ {w} warnings")).color(c)).selectable(false).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
            if r.clicked() {
                open = Some(Tab::Diagnostics);
            }
            ui.label(small(format!("{} records · {} edges · {} tasks", s.d.stats.records, s.d.stats.edges, s.d.stats.tasks.values().sum::<usize>())).color(theme::DIM));
            if let Some(p) = &s.verify.running {
                ui.spinner();
                let r = ui.add(egui::Label::new(small(format!("Verifying {} ({} queued)", p.source_file, s.verify.queue.len()))).selectable(false).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.clicked() {
                    open = Some(Tab::Verification);
                }
            }
            let n = s.unsaved().count();
            if n > 0 {
                ui.label(small(format!("{n} unsaved")).color(theme::color(Tone::Yellow)));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                match &s.watch_error {
                    None => ui.label(small("● Watching files".into()).color(theme::DIM)),
                    Some(e) => ui.label(small("○ Not watching files".into()).color(theme::color(Tone::Red))).on_hover_text(e),
                };
                if let Some(f) = &s.focus {
                    ui.label(small(f.clone()).color(theme::DIM));
                }
            });
        });
        if let Some(t) = open {
            self.show_tab(t);
        }
    }

    fn activity(&mut self, ui: &mut Ui) {
        ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let item = |ui: &mut Ui, icon: Option<&str>, name: &str, on: bool| {
                let (r, resp) = ui.allocate_exact_size(vec2(74.0, 42.0), Sense::click());
                if on || resp.hovered() {
                    ui.painter().rect_filled(r, 3.0, if on { theme::RAISED } else { theme::PANEL });
                }
                if on {
                    ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(2.0, r.height())), 0.0, theme::ACCENT);
                }
                let c = if on { Color32::WHITE } else { theme::DIM };
                let center = r.center_top() + vec2(0.0, 14.0);
                if let Some(icon) = icon {
                    ui.painter().text(center, Align2::CENTER_CENTER, icon, egui::FontId::proportional(17.0), c);
                } else {
                    let lens = center - vec2(1.5, 1.5);
                    let stroke = egui::Stroke::new(1.5, c);
                    ui.painter().circle_stroke(lens, 4.5, stroke);
                    ui.painter().line_segment([lens + vec2(3.2, 3.2), lens + vec2(7.0, 7.0)], stroke);
                }
                ui.painter().text(r.center_bottom() - vec2(0.0, 10.0), Align2::CENTER_CENTER, name, egui::FontId::proportional(11.0), c);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                resp.clicked()
            };
            for (s, i, n) in [(Side::Explorer, Some("☰"), "Explorer"), (Side::Search, None, "Search")] {
                let on = self.side_open && self.side == s;
                if item(ui, i, n, on) {
                    self.side_open = !on;
                    self.side = s;
                    self.focus_search = s == Side::Search;
                }
            }
            ui.separator();
            let active: Vec<Tab> = self.dock.iter_leaves().filter_map(|(_, l)| l.tabs().get(l.active.0).cloned()).collect();
            for (t, i, n) in Tab::MAIN {
                if item(ui, Some(i), n, active.contains(t)) {
                    self.show_tab(t.clone());
                }
            }
        });
    }

    fn side(&mut self, ui: &mut Ui) {
        match self.side {
            Side::Search => self.search_panel(ui),
            Side::Explorer => self.explorer(ui),
        }
    }

    fn search_panel(&mut self, ui: &mut Ui) {
        let Some(s) = &mut self.session else { return };
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.related_search, false, "Search");
            ui.selectable_value(&mut self.related_search, true, "Related passage");
        });
        if self.related_search {
            let field = ui.add(TextEdit::multiline(&mut self.search).hint_text("Paste a passage or equation").desired_width(f32::INFINITY).desired_rows(3));
            if std::mem::take(&mut self.focus_search) {
                field.request_focus();
            }
            let submit = std::mem::take(&mut self.related_submit);
            if (ui.button("Find related").clicked() || submit) && !self.search.trim().is_empty() {
                let (out, input) = std::sync::mpsc::channel();
                let project = s.p.clone();
                let ix = s.ix.clone();
                let query: String = self.search.chars().take(2400).collect();
                let ctx = ui.ctx().clone();
                self.related_hits.clear();
                self.related_worker = Some(input);
                std::thread::spawn(move || {
                    let hits = search::related(&project, &ix, &query, 100);
                    let _ = out.send(hits);
                    ctx.request_repaint();
                });
            }
            if let Some(worker) = &self.related_worker {
                match worker.try_recv() {
                    Ok(hits) => {
                        self.related_hits = hits;
                        self.related_worker = None;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        ui.spinner();
                        return;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => self.related_worker = None,
                }
            }
            if !self.related_hits.is_empty() {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    for hit in &self.related_hits {
                        if ui.link(&hit.title).clicked() {
                            if let Some(id) = &hit.record {
                                self.acts.push(Act::Select(id.clone()));
                            } else if let Some(path) = &hit.path {
                                self.acts.push(Act::Source(path.clone(), None));
                            }
                        }
                        ui.weak(format!("Matched {}", hit.terms.join(", ")));
                        ui.separator();
                    }
                });
            } else {
                ui.weak("Matches use shared words, symbols, and saved notation.");
            }
            return;
        }
        let r = ui.add(TextEdit::singleline(&mut self.search).hint_text("Search records and proofs").desired_width(f32::INFINITY));
        if std::mem::take(&mut self.focus_search) {
            r.request_focus();
        }
        let q = search::Query::parse(&self.search);
        if q.is_empty() {
            ui.add_space(6.0);
            ui.weak("Filters can be combined with text:");
            egui::Grid::new("keys").num_columns(2).show(ui, |ui| {
                for (k, d) in search::KEYS {
                    ui.monospace(format!("{k}:"));
                    ui.weak(*d).on_hover_text(*d);
                    ui.end_row();
                }
            });
            return;
        }
        let hits = search::search(&s.ix, s.an(), &q, 300);
        ui.weak(if hits.len() == 300 { "300+ results".into() } else { format!("{} results", hits.len()) });
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, 34.0, hits.len(), |ui, range| {
            for h in &hits[range] {
                let on = s.focus.as_deref() == Some(&h.id);
                let text = RichText::new(format!("{}\n{} · {}", h.title, h.kind.label(), h.id)).size(12.0);
                let r = ui.with_layout(Layout::top_down_justified(Align::LEFT), |ui| ui.add(Button::selectable(on, text).wrap_mode(egui::TextWrapMode::Extend))).inner;
                if r.clicked() {
                    self.acts.push(Act::Select(h.id.clone()));
                }
                if r.double_clicked() {
                    self.acts.push(Act::Open(Tab::Record(h.id.clone())));
                }
            }
        });
    }

    fn explorer(&mut self, ui: &mut Ui) {
        let Some(s) = &mut self.session else { return };
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.by_area, false, "By type");
            ui.selectable_value(&mut self.by_area, true, "By area");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("+ New").on_hover_text("New record (Ctrl+N)").clicked() {
                    self.acts.push(Act::NewNode(None, None));
                }
            });
        });
        ui.separator();
        let (ix, d) = (s.ix.clone(), s.d.clone());
        let focus = s.focus.clone();
        let acts = std::cell::RefCell::new(&mut self.acts);
        let row = |ui: &mut Ui, id: &str, label: String, c: Color32, tip: String| {
            let on = focus.as_deref() == Some(id);
            let r = ui.add(egui::Button::selectable(on, RichText::new(label).color(if on { Color32::WHITE } else { c })).truncate()).on_hover_text(tip);
            if r.clicked() {
                acts.borrow_mut().push(Act::Select(id.into()));
            }
            if r.double_clicked() {
                acts.borrow_mut().push(Act::Open(Tab::Record(id.into())));
            }
        };
        let node = |ui: &mut Ui, n: &Node| {
            let unconditional = d.an.unconditional(&n.id);
            let (t, i, _) = theme::node_label(n, unconditional);
            row(ui, &n.id, format!("{i} {}", n.title), theme::blend(theme::color(t), theme::TEXT, 0.45), format!("{}\n{}", theme::node_status_help(n, unconditional), n.id));
        };
        const CAP: usize = 400;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let mut list = |ui: &mut Ui, v: &[&Node]| {
                v.iter().take(CAP).for_each(|n| node(ui, n));
                if v.len() > CAP {
                    ui.weak(format!("and {} more; use the Library", v.len() - CAP));
                }
            };
            if self.by_area {
                let mut m: BTreeMap<&str, Vec<&Node>> = BTreeMap::new();
                ix.nodes().for_each(|n| m.entry(&n.area).or_default().push(n));
                fn level(ui: &mut Ui, prefix: &str, areas: &[String], m: &BTreeMap<&str, Vec<&Node>>, list: &mut dyn FnMut(&mut Ui, &[&Node])) {
                    for a in areas.iter().filter(|a| a.rsplit_once('/').map_or("", |x| x.0) == prefix) {
                        let name = a.rsplit('/').next().unwrap_or(a);
                        egui::CollapsingHeader::new(name).id_salt(a).default_open(prefix.is_empty()).show(ui, |ui| {
                            level(ui, a, areas, m, list);
                            if let Some(v) = m.get(a.as_str()) {
                                list(ui, v);
                            }
                        });
                    }
                }
                let areas: Vec<String> = ix.areas().into_iter().collect();
                level(ui, "", &areas, &m, &mut list);
                if let Some(v) = m.get("") {
                    egui::CollapsingHeader::new("No area").show(ui, |ui| list(ui, v));
                }
            } else {
                for &k in NodeType::ALL {
                    let v: Vec<&Node> = ix.nodes().filter(|n| n.kind == k).collect();
                    if !v.is_empty() {
                        egui::CollapsingHeader::new(format!("{} ({})", k.label(), v.len())).id_salt(k.key()).default_open(v.len() < 12).show(ui, |ui| list(ui, &v));
                    }
                }
            }
            ui.separator();
            egui::CollapsingHeader::new(format!("Source files ({})", ix.sources.len())).show(ui, |ui| {
                for f in ix.sources.keys().take(CAP) {
                    if ui.add(egui::Button::selectable(false, RichText::new(f).size(12.0)).truncate()).clicked() {
                        acts.borrow_mut().push(if f.ends_with(".md") { Act::Open(Tab::Doc(f.clone())) } else { Act::Source(f.clone(), None) });
                    }
                }
            });
        });
    }

    fn welcome(&mut self, ui: &mut Ui) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG)).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.set_max_width(620.0f32.max(ui.available_width().min(1180.0)));
                ui.add_space(ui.available_height() * 0.12);
                ui.label(RichText::new("MathLedger").family(theme::serif()).size(38.0).color(Color32::WHITE));
                ui.weak("Records, proofs, dependencies and verification for mathematical research. Local files only.");
                ui.add_space(24.0);
                ui.horizontal(|ui| {
                    ui.add_space(((ui.available_width() - 308.0) / 2.0).max(0.0));
                    if ui.add_sized([150.0, 32.0], Button::new("New project…")).clicked() {
                        self.dialog = Some(Dialog::NewProject { dir: String::new(), title: String::new(), desc: String::new() });
                    }
                    if ui.add_sized([150.0, 32.0], Button::new("Open project…")).clicked() {
                        self.pick(ui.ctx());
                    }
                });
                if let Some(e) = &self.error {
                    ui.add_space(10.0);
                    ui.colored_label(theme::color(Tone::Red), e);
                }
                ui.add_space(26.0);
                if !self.recent.is_empty() {
                    self.recent_cards(ui);
                }
            });
        });
    }

    /// The most recent projects as cards, the rest as links.
    fn recent_cards(&mut self, ui: &mut Ui) {
        const CARDS: usize = 6;
        const ICONS: [&str; 32] = [
            "∑", "∫", "∂", "∇", "∞", "π", "ℂ", "ℝ", "ℕ", "ℤ", "ℚ", "ℵ", "λ", "ζ", "Δ", "Ω", "φ", "∮", "⊕", "⊗", "√", "∀", "∃", "⊢", "≅",
            "∈", "◇", "△", "□", "○", "✶", "⋈",
        ];
        let info = project::recent_info();
        ui.label(RichText::new("Recent projects").strong());
        ui.add_space(6.0);
        let mut open = None;
        let mut forget = None;
        let mut icon_for = None;
        let shown = self.recent.len().min(CARDS);
        // Cards are 194 px wide with 10 px gaps; centre as many as fit on a row.
        let per_row = (((ui.available_width() + 10.0) / 204.0).floor() as usize).clamp(1, shown.max(1));
        let row_width = per_row as f32 * 204.0 - 10.0;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
            let indent = ((ui.available_width() - row_width) / 2.0).max(0.0);
            ui.add_space(indent);
            for (n, p) in self.recent.iter().take(CARDS).enumerate() {
                if n > 0 && n % per_row == 0 {
                    ui.end_row();
                    ui.add_space(indent);
                }
                let meta = info.get(&p.to_string_lossy().into_owned()).cloned().unwrap_or_default();
                let found = project::find_manifest(p).is_some();
                let title = project::peek_title(p).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| p.file_name().unwrap_or_default().to_string_lossy().into_owned());
                let glyph = if meta.icon.is_empty() {
                    let h = title.bytes().fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
                    ICONS[h % ICONS.len()].to_string()
                } else {
                    meta.icon.clone()
                };
                let frame = egui::Frame::new().fill(theme::PANEL).stroke(egui::Stroke::new(1.0, Color32::from_gray(60))).corner_radius(6).inner_margin(12);
                let r = frame
                    .show(ui, |ui| {
                        ui.set_width(170.0);
                        ui.set_height(118.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&glyph).family(theme::serif()).size(30.0).color(if found { theme::ACCENT } else { theme::DIM }));
                            ui.add(egui::Label::new(RichText::new(&title).strong().color(if found { Color32::WHITE } else { theme::DIM })).truncate());
                            ui.add(egui::Label::new(RichText::new(p.display().to_string()).size(11.0).color(theme::DIM)).truncate());
                            let when = if !found { "not found".to_string() } else if meta.opened.is_empty() { String::new() } else { format!("opened {}", fsx::ago(&meta.opened)) };
                            ui.label(RichText::new(when).size(11.0).color(theme::DIM));
                        });
                    })
                    .response
                    .interact(egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!("{}\nRight-click to change the icon or remove it from this list.", p.display()));
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Open {title}")));
                if r.clicked() && found {
                    open = Some(p.clone());
                }
                r.context_menu(|ui| {
                    ui.label("Icon");
                    egui::Grid::new(("icons", p)).spacing([2.0, 2.0]).show(ui, |ui| {
                        for (i, g) in ICONS.iter().enumerate() {
                            if ui.selectable_label(glyph == *g, RichText::new(*g).size(18.0).family(theme::serif())).clicked() {
                                icon_for = Some((p.clone(), g.to_string()));
                                ui.close();
                            }
                            if i % 8 == 7 {
                                ui.end_row();
                            }
                        }
                    });
                    if !meta.icon.is_empty() && ui.button("Default icon").clicked() {
                        icon_for = Some((p.clone(), String::new()));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Remove from recent").on_hover_text("The project files are not touched.").clicked() {
                        forget = Some(p.clone());
                        ui.close();
                    }
                });
            }
        });
        if self.recent.len() > CARDS {
            ui.add_space(8.0);
            for p in self.recent.iter().skip(CARDS) {
                if ui.add(Button::new(p.display().to_string()).frame(false)).clicked() {
                    open = Some(p.clone());
                }
            }
        }
        if let Some((p, g)) = icon_for {
            project::set_recent_icon(&p, &g);
        }
        if let Some(p) = forget {
            project::forget(&p);
            self.recent = project::recent();
        }
        if let Some(p) = open {
            self.open(&p, ui.ctx());
        }
    }

    fn pick(&mut self, ctx: &egui::Context) {
        if let Some(d) = rfd::FileDialog::new().set_title("Open a project directory").pick_folder() {
            if self.leave() {
                if project::find_manifest(&d).is_some() {
                    self.open(&d, ctx);
                } else {
                    let title = d.file_name().unwrap_or_default().to_string_lossy().to_string();
                    self.dialog = Some(Dialog::NewProject { dir: d.display().to_string(), title, desc: String::new() });
                }
            }
        }
    }

    /// Save before leaving the current project. False if something could not be saved.
    fn leave(&mut self) -> bool {
        let ok = self.session.as_mut().is_none_or(|s| s.save_all());
        if !ok {
            self.dialog = Some(Dialog::Unsaved { quit: false });
        }
        ok
    }

    fn settings(&mut self) {
        if let Some(s) = &self.session {
            self.dialog = Some(Dialog::Settings(Box::new(s.p.manifest.clone()), String::new()));
        }
    }

    // --- Command palette ------------------------------------------------------------------------

    fn palette(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.palette.take() else { return };
        let Some(s) = &mut self.session else { return };
        enum Pick {
            Tab(Tab),
            New(RecordKind, Option<NodeType>),
            Record(String),
            Verify,
            VerifyAll,
            Settings,
            Rescan,
            Save,
            Layout,
            Agents,
        }
        let mut all: Vec<(String, Pick)> = vec![];
        for (t, ..) in Tab::MAIN {
            all.push((format!("Go to {}", t.title()), Pick::Tab(t.clone())));
        }
        for t in [Tab::Inspector, Tab::Console, Tab::History] {
            all.push((format!("Go to {}", t.title()), Pick::Tab(t)));
        }
        for &t in NodeType::ALL {
            all.push((format!("New {}", t.label().to_lowercase()), Pick::New(RecordKind::Node, Some(t))));
        }
        for k in [RecordKind::Edge, RecordKind::Task, RecordKind::Experiment, RecordKind::Reference, RecordKind::Journal] {
            all.push((format!("New {}", k.label().to_lowercase()), Pick::New(k, None)));
        }
        all.push(("Verify selected records".into(), Pick::Verify));
        all.push(("Verify all linked declarations".into(), Pick::VerifyAll));
        all.push(("Project settings".into(), Pick::Settings));
        all.push(("Rescan project files".into(), Pick::Rescan));
        all.push(("Save all".into(), Pick::Save));
        all.push(("Reset workspace layout".into(), Pick::Layout));
        all.push(("AGENTS.md integration".into(), Pick::Agents));
        let words: Vec<String> = p.text.to_lowercase().split_whitespace().map(String::from).collect();
        all.retain(|(n, _)| words.iter().all(|w| n.to_lowercase().contains(w)));
        if !words.is_empty() {
            let q = search::Query::parse(&p.text);
            let hits = search::search(&s.ix, s.an(), &q, 30);
            let recs = hits.into_iter().map(|h| (format!("{}   {}", h.title, h.id), Pick::Record(h.id)));
            all = recs.chain(all).collect();
        }
        let mut chosen = None;
        let mut keep = true;
        let r = egui::Modal::new(egui::Id::unique("palette")).show(ctx, |ui| {
            ui.set_width(560.0);
            // Arrow keys move the selection instead of the text cursor.
            let (up, down, enter) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::Enter)));
            let r = ui.add(TextEdit::singleline(&mut p.text).hint_text("Type a command, title, id or filter").desired_width(f32::INFINITY).font(egui::TextStyle::Heading));
            if std::mem::take(&mut p.fresh) {
                r.request_focus();
            }
            if r.changed() {
                p.sel = 0;
            }
            if down {
                p.sel += 1;
            }
            if up {
                p.sel = p.sel.saturating_sub(1);
            }
            p.sel = p.sel.min(all.len().saturating_sub(1));
            ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show(ui, |ui| {
                for (i, (n, _)) in all.iter().enumerate() {
                    let r = ui.with_layout(Layout::top_down_justified(Align::LEFT), |ui| ui.add(Button::selectable(i == p.sel, n.as_str()).truncate())).inner;
                    if i == p.sel && (up || down) {
                        r.scroll_to_me(None);
                    }
                    if r.clicked() || (enter && i == p.sel) {
                        chosen = Some(i);
                    }
                }
                if all.is_empty() {
                    ui.weak("Nothing matches");
                }
            });
        });
        if r.should_close() {
            keep = false;
        }
        let Some(i) = chosen else {
            if keep {
                self.palette = Some(p);
            }
            return;
        };
        match all.swap_remove(i).1 {
            Pick::Tab(t) => self.show_tab(t),
            Pick::New(k, t) => self.new_dialog(k, t, None),
            Pick::Record(id) => self.acts.push(Act::Open(Tab::Record(id))),
            Pick::Verify => self.acts.push(Act::Verify(s.selected.iter().cloned().collect())),
            Pick::VerifyAll => self.acts.push(Act::Verify(vec![])),
            Pick::Settings => self.settings(),
            Pick::Rescan => s.rescan(),
            Pick::Save => {
                s.save_all();
            }
            Pick::Layout => self.dock = default_dock(),
            Pick::Agents => self.dialog = Some(Dialog::Agents),
        }
    }

    // --- Dialogs --------------------------------------------------------------------------------

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(u) = self.v.url.clone() {
            let r = egui::Modal::new(egui::Id::unique("url")).show(ctx, |ui| {
                ui.set_width(460.0);
                ui.heading("External link");
                ui.label("This link comes from a project file and opens outside the application:");
                ui.add(egui::Label::new(RichText::new(&u).monospace()).wrap());
                ui.horizontal(|ui| {
                    let web = crate::browser::is_web(&u);
                    if ui.add_enabled(web, Button::new("Open in browser")).clicked() {
                        match crate::browser::open(&u) {
                            Ok(()) => self.v.url = None,
                            Err(error) => self.v.url_error = Some((u.clone(), error.to_string())),
                        }
                    }
                    if ui.button("Copy").clicked() {
                        ui.ctx().copy_text(u.clone());
                        self.v.url = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.v.url = None;
                    }
                });
                if let Some((target, error)) = &self.v.url_error {
                    if target == &u {
                        ui.colored_label(theme::color(Tone::Red), format!("Could not open the browser: {error}"));
                    }
                }
            });
            if r.should_close() {
                self.v.url = None;
            }
            if self.v.url.is_none() {
                self.v.url_error = None;
            }
        }
        let Some(mut d) = self.dialog.take() else { return };
        let mut keep = true;
        let r = egui::Modal::new(egui::Id::unique("dialog")).show(ctx, |ui| {
            ui.set_width(540.0);
            keep = self.dialog_ui(ui, &mut d);
        });
        if keep && !r.should_close() && self.dialog.is_none() {
            self.dialog = Some(d);
        }
    }

    /// Returns false when the dialog is finished.
    fn dialog_ui(&mut self, ui: &mut Ui, d: &mut Dialog) -> bool {
        let ctx = ui.ctx().clone();
        let buttons = |ui: &mut Ui, ok: &str, enabled: bool| -> Option<bool> {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let a = ui.add_enabled(enabled, Button::new(RichText::new(ok).strong()).fill(Color32::from_rgb(0x2e, 0x4d, 0x78))).clicked();
                let b = ui.button("Cancel").clicked();
                a.then_some(true).or(b.then_some(false))
            })
            .inner
        };
        match d {
            Dialog::Notation(query) => {
                ui.heading("Project notation");
                let label = ui.label("Symbol, name, or passage");
                ui.add(TextEdit::singleline(query).desired_width(f32::INFINITY)).labelled_by(label.id);
                let Some(session) = self.session.as_ref() else { return false };
                let items = notation::lookup(&session.p.manifest, query);
                let mut wanted = None;
                ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    if items.is_empty() {
                        ui.weak("No saved notation matches.");
                    }
                    for item in &items {
                        ui.separator();
                        ui.strong(&item.name);
                        let mut renderer = Renderer { cache: &mut self.math, size: 16.0, click: None, title: &|_| None, images: None };
                        renderer.show(ui, &format!("$$\n{}\n$$", item.tex));
                        ui.monospace(&item.tex);
                        if session.ix.exists(&item.record) && ui.link(format!("Open definition · {}", item.record)).clicked() {
                            wanted = Some(item.record.clone());
                        }
                    }
                });
                if let Some(id) = wanted {
                    self.acts.push(Act::Open(Tab::Record(id)));
                    return false;
                }
                !ui.button("Close").clicked()
            }
            Dialog::NewProject { dir, title, desc } => {
                ui.heading("New research project");
                ui.weak("Adds a manifest and a .mathres directory. Existing files are never modified, so this also works inside a Lean, Rust or Python repository.");
                ui.horizontal(|ui| {
                    ui.label("Directory");
                    if ui.button("Browse…").clicked() {
                        if let Some(p) = rfd::FileDialog::new().pick_folder() {
                            *dir = p.display().to_string();
                            if title.is_empty() {
                                *title = p.file_name().unwrap_or_default().to_string_lossy().into();
                            }
                        }
                    }
                    ui.add(TextEdit::singleline(dir).desired_width(f32::INFINITY));
                });
                ui.label("Title");
                ui.add(TextEdit::singleline(title).desired_width(f32::INFINITY));
                ui.label("Description");
                ui.add(TextEdit::multiline(desc).desired_rows(2).desired_width(f32::INFINITY));
                if let Some(e) = &self.error {
                    ui.colored_label(theme::color(Tone::Red), e);
                }
                let ready = Path::new(dir.trim()).is_absolute() && !title.trim().is_empty();
                match buttons(ui, "Create", ready) {
                    Some(true) => match Project::init(Path::new(dir.trim()), title, desc) {
                        Ok((p, a)) => {
                            self.error = None;
                            self.start(p, &ctx);
                            if a == AgentsFile::LeftUntouched {
                                self.dialog = Some(Dialog::Agents);
                            }
                            false
                        }
                        Err(e) => {
                            self.error = Some(e.to_string());
                            true
                        }
                    },
                    Some(false) => false,
                    None => true,
                }
            }
            Dialog::Agents => {
                let Some(s) = &mut self.session else { return false };
                ui.heading("AGENTS.md integration");
                ui.label("Adds or refreshes a delimited section in AGENTS.md that tells external agents how to use this project. Text outside the section is kept and the old file is backed up.");
                ScrollArea::vertical().max_height(260.0).show(ui, |ui| ui.add(egui::Label::new(RichText::new(project::agents_section()).monospace().size(11.5)).wrap()));
                match buttons(ui, "Update AGENTS.md", true) {
                    Some(true) => {
                        match s.p.install_agents_section() {
                            Ok(r) => s.toast(if r == project::ProtocolRefresh::KeptEdited { "AGENTS.md updated. .mathres/AGENT_PROTOCOL.md was edited, so it was kept." } else { "AGENTS.md and the agent protocol updated" }, false),
                            Err(e) => s.toast(e.to_string(), true),
                        }
                        false
                    }
                    Some(false) => false,
                    None => true,
                }
            }
            Dialog::Migrate(p) => {
                ui.heading("Project uses an older format");
                ui.label(format!("{} uses schema version {}. Opening it upgrades the records to version {SCHEMA_VERSION}. Originals are kept in .mathres/cache/.", p.manifest.title, p.manifest.schema_version));
                match buttons(ui, "Upgrade and open", true) {
                    Some(true) => {
                        match p.migrate() {
                            Ok(_) => self.start((**p).clone(), &ctx),
                            Err(e) => self.error = Some(e.to_string()),
                        }
                        false
                    }
                    Some(false) => false,
                    None => true,
                }
            }
            Dialog::New { kind, ty, title, id, pos, from, to, edge, milestone } => {
                let Some(s) = &mut self.session else { return false };
                ui.heading(if *milestone { "New milestone".into() } else { format!("New {}", kind.label().to_lowercase()) });
                if *kind == RecordKind::Edge {
                    ui.label("From (record id)");
                    ui.text_edit_singleline(from);
                    editor::enum_combo(ui, "edge-kind", edge, EdgeKind::ALL, EdgeKind::label);
                    ui.label("To (record id)");
                    ui.text_edit_singleline(to);
                } else {
                    if *kind == RecordKind::Node {
                        editor::enum_combo(ui, "node-type", ty, NodeType::ALL, NodeType::label);
                    }
                    ui.label("Title");
                    let r = ui.add(TextEdit::singleline(title).desired_width(f32::INFINITY));
                    if title.is_empty() && id.is_empty() && ui.memory(|m| m.focused().is_none()) {
                        r.request_focus();
                    }
                }
                let prefix = match kind {
                    RecordKind::Node => ty.prefix(),
                    RecordKind::Task => "task",
                    RecordKind::Experiment => "exp",
                    RecordKind::Reference => "ref",
                    RecordKind::Journal => "note",
                    _ => "e",
                };
                let name = if *kind == RecordKind::Edge { format!("{from} {} {to}", edge.key()) } else { title.clone() };
                let auto = ids::slug(&name);
                let shown = if auto.is_empty() { String::new() } else if auto.starts_with(&format!("{prefix}-")) { auto } else { format!("{prefix}-{auto}") };
                ui.label("Identifier (permanent)");
                ui.add(TextEdit::singleline(id).hint_text(&shown).desired_width(f32::INFINITY));
                let exists = |i: &str| s.ix.exists(i) || s.records.contains_key(i);
                let problem = if !id.is_empty() {
                    ids::check(id).err().or_else(|| exists(id).then(|| "this identifier is already used".into()))
                } else {
                    None
                };
                if let Some(p) = &problem {
                    ui.colored_label(theme::color(Tone::Red), p);
                }
                let filled = if *kind == RecordKind::Edge { exists(from) && exists(to) } else { !title.trim().is_empty() };
                let enter = filled && ui.input(|i| i.key_pressed(Key::Enter));
                match buttons(ui, "Create", filled && problem.is_none()).or((enter && problem.is_none()).then_some(true)) {
                    Some(true) => {
                        let id = if id.is_empty() { ids::generate(prefix, &name, exists) } else { id.clone() };
                        let (title, created) = (title.trim().to_string(), fsx::now());
                        let r = match kind {
                            RecordKind::Node => Record::Node(Node { id: id.clone(), kind: *ty, title, created, ..Default::default() }),
                            RecordKind::Task => Record::Task(Task { id: id.clone(), title, created, ..Default::default() }),
                            RecordKind::Experiment => Record::Experiment(Experiment { id: id.clone(), title, created, ..Default::default() }),
                            RecordKind::Reference => Record::Reference(Reference { id: id.clone(), title, created, ..Default::default() }),
                            RecordKind::Journal => {
                                let tags = if *milestone { vec![views::MILESTONE_TAG.into()] } else { Vec::new() };
                                Record::Journal(JournalEntry { id: id.clone(), title, at: created, tags, ..Default::default() })
                            }
                            _ => Record::Edge(Edge { id: id.clone(), from: from.clone(), kind: *edge, to: to.clone(), created, ..Default::default() }),
                        };
                        if s.create(r) {
                            if let Some(p) = pos {
                                self.v.graph.view.positions.insert(id.clone(), *p);
                                self.v.graph.dirty = true;
                            }
                            self.acts.push(Act::Open(Tab::Record(id)));
                        }
                        false
                    }
                    Some(false) => false,
                    None => true,
                }
            }
            Dialog::Delete(v) => {
                let Some(s) = &mut self.session else { return false };
                ui.heading(if v.len() == 1 { "Delete this record?".into() } else { format!("Delete {} records?", v.len()) });
                ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                    for id in v.iter() {
                        let n = s.ix.backlinks(id).count();
                        ui.label(if n > 0 { format!("{id}  (referenced by {n} records, which will report a missing reference)") } else { id.clone() });
                    }
                });
                ui.weak("Files move to .mathres/trash and can be restored from there. To keep a failed or outdated result visible, change its status instead.");
                match buttons(ui, "Move to trash", true) {
                    Some(true) => {
                        v.iter().for_each(|id| {
                            s.delete(id);
                            self.acts.push(Act::CloseTab(Tab::Record(id.clone())));
                        });
                        false
                    }
                    Some(false) => false,
                    None => true,
                }
            }
            Dialog::Verify(plans, problems) => {
                let Some(s) = &mut self.session else { return false };
                ui.heading("Run Lean verification?");
                ui.label("These commands run locally. Building a Lean project executes code from that project (lakefile, macros, tactics), so continue only if you trust it.");
                ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    for p in plans.iter() {
                        theme::section(ui, &p.source_file);
                        ui.weak(format!("in {}", s.p.root.join(&p.workspace).display()));
                        p.commands().iter().for_each(|c| {
                            ui.monospace(format!("$ {c}"));
                        });
                        ui.label(p.decls.join(", "));
                    }
                    for p in problems.iter() {
                        ui.colored_label(theme::color(Tone::Yellow), format!("⚠ {p}"));
                    }
                });
                match buttons(ui, "Run these commands", true) {
                    Some(true) => {
                        s.enqueue(std::mem::take(plans));
                        self.show_tab(Tab::Verification);
                        false
                    }
                    Some(false) => false,
                    None => true,
                }
            }
            Dialog::Settings(m, err) => {
                ui.heading("Project settings");
                ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
                    ui.label("Title");
                    ui.add(TextEdit::singleline(&mut m.title).desired_width(f32::INFINITY));
                    ui.label("Description");
                    ui.add(TextEdit::multiline(&mut m.description).desired_rows(2).desired_width(f32::INFINITY));
                    theme::section(ui, "Project notation");
                    crate::math_input::notation_settings(ui, m);
                    theme::section(ui, "Objectives (the first is the primary objective)");
                    let mut remove = None;
                    for (i, o) in m.objectives.iter_mut().enumerate() {
                        ui.push_id(i, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(TextEdit::singleline(&mut o.title).hint_text("Objective").desired_width(270.0));
                                ui.add(TextEdit::singleline(&mut o.record).hint_text("record id").desired_width(150.0));
                                if ui.button("✖").clicked() {
                                    remove = Some(i);
                                }
                            });
                        });
                    }
                    if let Some(i) = remove {
                        m.objectives.remove(i);
                    }
                    if ui.button("+ Objective").clicked() {
                        m.objectives.push(Objective::default());
                    }
                    theme::section(ui, "Source directories");
                    editor::string_list(ui, "dirs", &mut m.source_dirs, "relative directory");
                    theme::section(ui, "Lean");
                    let mut on = m.lean.is_some();
                    if ui.checkbox(&mut on, "This project contains a Lean workspace").changed() {
                        m.lean = on.then(|| LeanConfig { workspace: ".".into(), ..Default::default() });
                    }
                    if let Some(l) = &mut m.lean {
                        ui.horizontal(|ui| {
                            ui.label("Workspace directory");
                            ui.add(TextEdit::singleline(&mut l.workspace).desired_width(140.0));
                            ui.label("srcDir");
                            ui.add(TextEdit::singleline(&mut l.src_dir).desired_width(90.0));
                        });
                        ui.label("Additional Lean import directories");
                        ui.weak("Project-relative folders containing compiled .olean modules for verification in place.");
                        editor::string_list(ui, "lean-import-dirs", &mut l.import_dirs, "e.g. formal/.lake/checks/lib/lean");
                    }
                    theme::section(ui, "Preferences");
                    let p = &mut m.preferences;
                    ui.horizontal(|ui| {
                        ui.label("Autosave after");
                        ui.add(egui::DragValue::new(&mut p.autosave_seconds).range(0..=600).suffix(" s"));
                        ui.weak("0 turns autosave off");
                    });
                    ui.checkbox(&mut p.record_events, "Log observed file changes in the journal");
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_label("Large files").selected_text(p.large_files.label()).show_ui(ui, |ui| {
                            for m in mathres_core::big_file::StreamMode::ALL {
                                ui.selectable_value(&mut p.large_files, m, m.label());
                            }
                        });
                        ui.add_enabled(
                            p.large_files == mathres_core::big_file::StreamMode::Auto,
                            egui::DragValue::new(&mut p.large_file_mb).range(1..=4096).prefix("over ").suffix(" MB"),
                        );
                    });
                    ui.weak(match p.large_files {
                        mathres_core::big_file::StreamMode::Auto => "Larger files are streamed read-only: only the visible lines are read from disk. Each file tab can switch with Stream or Load whole.",
                        mathres_core::big_file::StreamMode::Always => "Every source file is streamed when viewed. Files above the size limit open read-only.",
                        mathres_core::big_file::StreamMode::Off => "Files up to 32 MB are loaded whole. Larger files are still streamed, because they cannot be loaded.",
                    });
                    egui::ComboBox::from_label("Tab shown on opening").selected_text(&p.default_tab).show_ui(ui, |ui| {
                        for (_, _, n) in Tab::MAIN {
                            ui.selectable_value(&mut p.default_tab, n.to_lowercase(), *n);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Default graph view");
                        ui.add(TextEdit::singleline(&mut p.default_graph_view).desired_width(140.0));
                    });
                    ui.label("Dashboard sections");
                    ui.horizontal_wrapped(|ui| {
                        for (k, n) in views::DASH {
                            let mut on = !p.dashboard_hidden.iter().any(|h| h == k);
                            if ui.checkbox(&mut on, *n).changed() {
                                p.dashboard_hidden.retain(|h| h != k);
                                if !on {
                                    p.dashboard_hidden.push(k.to_string());
                                }
                            }
                        }
                    });
                });
                if !err.is_empty() {
                    ui.colored_label(theme::color(Tone::Red), &*err);
                }
                match buttons(ui, "Save", !m.title.trim().is_empty()) {
                    Some(true) => {
                        m.objectives.retain(|o| !o.title.trim().is_empty() || !o.record.is_empty());
                        let Some(s) = &mut self.session else { return false };
                        match s.save_manifest((**m).clone()) {
                            Ok(()) => false,
                            Err(e) => {
                                *err = format!("{e}. Reopen this dialog to load the current version.");
                                true
                            }
                        }
                    }
                    Some(false) => false,
                    None => true,
                }
            }
            Dialog::Unsaved { quit } => {
                ui.heading("Some changes are not saved");
                if let Some(s) = &self.session {
                    s.unsaved().for_each(|u| {
                        ui.label(u);
                    });
                }
                ui.weak("They conflict with newer versions on disk or could not be written. Return to the editor to resolve them.");
                ui.horizontal(|ui| {
                    if ui.button("Return to the editor").clicked() {
                        return false;
                    }
                    if ui.button(if *quit { "Discard and quit" } else { "Discard and close project" }).clicked() {
                        if *quit {
                            self.quitting = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        } else {
                            self.session = None;
                        }
                        return false;
                    }
                    true
                })
                .inner
            }
            Dialog::SaveLayout(n) => {
                ui.heading("Save workspace layout");
                ui.text_edit_singleline(n);
                match buttons(ui, "Save", ids::check(n).is_ok()) {
                    Some(true) => {
                        self.save_dock(&format!("named-{n}"));
                        false
                    }
                    Some(false) => false,
                    None => true,
                }
            }
            Dialog::Shortcuts => {
                ui.heading("Keyboard shortcuts");
                egui::Grid::new("keys").num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                    for (k, v) in [
                        ("Ctrl+P", "Command palette and quick open"),
                        ("Ctrl+N", "New mathematical record"),
                        ("Ctrl+S", "Save all"),
                        ("Ctrl+Shift+F", "Search"),
                        ("Ctrl+B / Ctrl+J", "Toggle side panel / console"),
                        ("Ctrl+1 … Ctrl+9", "Main tabs"),
                        ("Alt+Left / Alt+Right", "Previous / next record"),
                        ("F5", "Rescan project files"),
                        ("Delete (in graph)", "Delete selected records"),
                    ] {
                        ui.monospace(k);
                        ui.label(v);
                        ui.end_row();
                    }
                });
                ui.add_space(6.0);
                ui.weak(format!("MathLedger {} · works offline, sends nothing anywhere", env!("CARGO_PKG_VERSION")));
                !ui.button("Close").clicked()
            }
        }
    }

    fn toasts(&mut self, ctx: &egui::Context) {
        let Some(s) = &mut self.session else { return };
        s.toasts.retain(|(_, e, t)| t.elapsed().as_secs() < if *e { 9 } else { 4 });
        if s.toasts.is_empty() {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(400));
        let mut gone = None;
        egui::Area::new(egui::Id::unique("toasts")).anchor(Align2::RIGHT_BOTTOM, vec2(-16.0, -40.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            for (i, (t, err, _)) in s.toasts.iter().enumerate() {
                let c = theme::color(if *err { Tone::Red } else { Tone::Green });
                let r = egui::Frame::new().fill(theme::RAISED).stroke(egui::Stroke::new(1.0, c)).corner_radius(4).inner_margin(9).show(ui, |ui| {
                    ui.set_max_width(420.0);
                    ui.label(t);
                });
                if r.response.interact(Sense::click()).clicked() {
                    gone = Some(i);
                }
            }
        });
        if let Some(i) = gone {
            s.toasts.remove(i);
        }
    }
}
