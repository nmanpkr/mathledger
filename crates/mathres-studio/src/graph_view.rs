//! Interactive dependency graph: pan/zoom, selection, editing, collapsible areas, minimap,
//! focus mode, saved views. Only what intersects the viewport is drawn.

use crate::app::{Act, Cx, Tab};
use crate::theme;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use mathres_core::graph::{Analysis, Support};
use mathres_core::search::{search, Query};
use mathres_core::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

const W: f32 = 190.0;
const H: f32 = 48.0;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LayoutKind {
    /// Layered by longest dependency chain: a topological view.
    #[default]
    Layered,
    ByArea,
}

/// Persisted as `.mathres/layouts/<name>.json`.
#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SavedView {
    pub name: String,
    pub filter: String,
    pub layout: LayoutKind,
    pub collapsed: BTreeSet<String>,
    pub hide_relations: bool,
    pub show_areas: bool,
    pub pan: [f32; 2],
    pub zoom: f32,
    /// Only written for manually moved nodes plus the current automatic layout.
    pub positions: BTreeMap<String, [f32; 2]>,
}

#[derive(Clone, PartialEq)]
enum Link {
    /// Listed in the source record's `depends_on`.
    Inline,
    Strategy(String),
    Edge(String),
}
struct GEdge {
    /// Arrow runs from `a` to `b`; for logical edges from prerequisite to dependent.
    a: usize,
    b: usize,
    kind: EdgeKind,
    link: Link,
}

/// Geometry-independent content, rebuilt when the index, filter or collapsed set changes.
#[derive(Default)]
struct Model {
    key: (u64, u64, String, Vec<String>, Option<(String, usize)>),
    /// Record id, or `area:<path>` for a collapsed area.
    ids: Vec<String>,
    at: HashMap<String, usize>,
    nodes: Vec<NodeVis>,
    edges: Vec<GEdge>,
    hidden: usize,
}
struct NodeVis {
    title: String,
    sub: String,
    tone: Tone,
    area: String,
    foundational: bool,
    group: usize,
}

pub struct GraphState {
    pub view: SavedView,
    /// Where the graph was last drawn.
    pub canvas: Rect,
    model: Model,
    pub focus_on: bool,
    pub focus_depth: usize,
    highlight: bool,
    box_from: Option<Pos2>,
    edge_from: Option<String>,
    pending_edge: Option<(String, String, Pos2)>,
    picked_edge: Option<(usize, Pos2)>,
    /// Record to bring into view on the next frame.
    pub center_on: Option<String>,
    fit: bool,
    pub dirty: bool,
    save_as: String,
    seen: (u64, u64),
}

impl Default for GraphState {
    fn default() -> Self {
        GraphState {
            view: SavedView { name: "main".into(), zoom: 1.0, show_areas: false, ..Default::default() },
            canvas: Rect::ZERO,
            model: Model::default(),
            focus_on: false,
            focus_depth: 2,
            highlight: true,
            box_from: None,
            edge_from: None,
            pending_edge: None,
            picked_edge: None,
            center_on: None,
            fit: true,
            dirty: false,
            save_as: String::new(),
            seen: (0, 0),
        }
    }
}

pub fn list_views(p: &Project) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(p.meta().join("layouts"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".json").map(String::from))
        .filter(|n| ids::check(n).is_ok())
        .collect();
    v.sort();
    v
}

impl GraphState {
    pub fn load(&mut self, p: &Project, name: &str) {
        let text = fsx::resolve(&p.root, &format!(".mathres/layouts/{name}.json")).and_then(|f| fsx::read_text(&f, fsx::MAX_TEXT_BYTES));
        let v = text.ok().and_then(|t| serde_json::from_str::<SavedView>(&t).ok());
        self.fit = v.is_none();
        self.view = v.unwrap_or_else(|| SavedView { zoom: 1.0, show_areas: false, ..Default::default() });
        self.view.name = name.into();
        self.view.zoom = if self.view.zoom.is_finite() { self.view.zoom.clamp(0.02, 3.0) } else { 1.0 };
        self.view.positions.retain(|_, p| p[0].is_finite() && p[1].is_finite());
        self.model = Model::default();
        self.dirty = false;
    }
    pub fn save(&mut self, p: &Project) -> std::result::Result<(), String> {
        ids::check(&self.view.name)?;
        let t = serde_json::to_string_pretty(&self.view).map_err(|e| e.to_string())?;
        // Layouts are owned by the application, so the last writer wins.
        p.save_text(&format!(".mathres/layouts/{}.json", self.view.name), &(t + "\n"), &Expect::Any).map_err(|e| e.to_string())?;
        self.dirty = false;
        Ok(())
    }

    fn rebuild(&mut self, ix: &Index, an: &Analysis, focus: Option<&str>) {
        let fkey = if self.focus_on { focus.map(|f| (f.to_string(), self.focus_depth)) } else { None };
        let key = (ix.revision, an.revision, self.view.filter.clone(), self.view.collapsed.iter().cloned().collect(), fkey.clone());
        if self.model.key == key && !self.model.ids.is_empty() {
            return;
        }
        let q = Query::parse(&self.view.filter);
        let matched: Option<HashSet<String>> =
            (!q.is_empty()).then(|| search(ix, an, &q, usize::MAX).into_iter().map(|h| h.id).collect());
        let near: Option<HashSet<&str>> = fkey.as_ref().filter(|(f, _)| an.idx(f).is_some()).map(|(f, d)| {
            let mut s: HashSet<&str> = HashSet::from([f.as_str()]);
            for up in [true, false] {
                s.extend(an.reach(f, up, *d).into_keys().map(|i| an.id(i)));
            }
            for e in ix.edges_of(f) {
                s.insert(&e.from);
                s.insert(&e.to);
            }
            s
        });
        let mut m = Model { key, ..Default::default() };
        // Outermost collapsed ancestor, if any.
        let folded = |area: &str| -> Option<String> {
            let mut acc = String::new();
            for part in area.split('/') {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(part);
                if self.view.collapsed.contains(&acc) {
                    return Some(acc);
                }
            }
            None
        };
        let mut rep: HashMap<&str, usize> = HashMap::new();
        for n in ix.nodes() {
            if matched.as_ref().is_some_and(|s| !s.contains(&n.id)) || near.as_ref().is_some_and(|s| !s.contains(n.id.as_str())) {
                m.hidden += 1;
                continue;
            }
            let i = match folded(&n.area) {
                Some(a) => {
                    let gid = format!("area:{a}");
                    let i = *m.at.entry(gid.clone()).or_insert_with(|| {
                        m.ids.push(gid);
                        let parent = a.rsplit_once('/').map(|p| p.0.to_string()).unwrap_or_default();
                        m.nodes.push(NodeVis { title: a.clone(), sub: String::new(), tone: Tone::Gray, area: parent, foundational: false, group: 0 });
                        m.ids.len() - 1
                    });
                    m.nodes[i].group += 1;
                    m.nodes[i].sub = format!("{} records · click ▸ to expand", m.nodes[i].group);
                    i
                }
                None => {
                    let (tone, icon, label) = theme::node_label(n, an.unconditional(&n.id));
                    let f = ix.formal(n);
                    let formal = match f.status {
                        FormalStatus::NotAttempted => String::new(),
                        s => format!("  Lean {}", theme::formal_icon(s)),
                    };
                    let sub = if n.kind.foundational() { format!("{icon} {label}{formal}") } else { format!("{} · {icon} {label}{formal}", n.kind.label()) };
                    m.ids.push(n.id.clone());
                    m.at.insert(n.id.clone(), m.ids.len() - 1);
                    m.nodes.push(NodeVis { title: n.title.clone(), sub, tone, area: n.area.clone(), foundational: n.kind.foundational(), group: 0 });
                    m.ids.len() - 1
                }
            };
            rep.insert(&n.id, i);
        }
        let mut seen = HashSet::new();
        let mut add = |m: &mut Model, from: &str, to: &str, kind: EdgeKind, link: Link| {
            if let (Some(&a), Some(&b)) = (rep.get(from), rep.get(to)) {
                let merged = m.nodes[a].group > 0 || m.nodes[b].group > 0;
                if a != b && (seen.insert((a, b, kind)) || !merged) {
                    m.edges.push(GEdge { a, b, kind, link });
                }
            }
        };
        for n in ix.nodes() {
            for d in &n.depends_on {
                add(&mut m, d, &n.id, EdgeKind::DependsOn, Link::Inline);
            }
            for s in &n.strategies {
                let mut v = vec![];
                s.requires.iter().for_each(|r| r.ids(&mut v));
                for d in v {
                    let t = if s.title.is_empty() { s.id.clone() } else { s.title.clone() };
                    let dead = matches!(s.status, StrategyStatus::Failed | StrategyStatus::Abandoned);
                    add(&mut m, &d, &n.id, EdgeKind::DependsOn, Link::Strategy(if dead { format!("{t} (failed/abandoned)") } else { t }));
                }
            }
        }
        for e in ix.edges() {
            let (a, b) = if e.kind.is_logical() && e.kind != EdgeKind::Proves { (&e.to, &e.from) } else { (&e.from, &e.to) };
            add(&mut m, a, b, e.kind, Link::Edge(e.id.clone()));
        }
        self.model = m;
        self.place_missing(an);
        self.picked_edge = None;
    }

    /// Give nodes without a stored position a place without moving the others.
    fn place_missing(&mut self, an: &Analysis) {
        let missing: Vec<usize> = (0..self.model.ids.len()).filter(|&i| !self.view.positions.contains_key(&self.model.ids[i])).collect();
        if missing.is_empty() {
            return;
        }
        if missing.len() * 2 > self.model.ids.len() {
            let keep = self.view.positions.clone();
            self.auto_layout(an);
            self.view.positions.extend(keep);
            return;
        }
        for i in missing {
            let near: Vec<[f32; 2]> = self
                .model
                .edges
                .iter()
                .filter(|e| e.a == i || e.b == i)
                .filter_map(|e| self.view.positions.get(&self.model.ids[if e.a == i { e.b } else { e.a }]).copied())
                .collect();
            let n = near.len().max(1) as f32;
            let mut p = [near.iter().map(|p| p[0]).sum::<f32>() / n, near.iter().map(|p| p[1]).sum::<f32>() / n + H * 2.0];
            let taken = |p: &[f32; 2], s: &Self| s.view.positions.values().any(|q| (q[0] - p[0]).abs() < W && (q[1] - p[1]).abs() < H + 6.0);
            let mut tries = 0;
            while taken(&p, self) && tries < 400 {
                p[0] += W + 20.0;
                tries += 1;
            }
            self.view.positions.insert(self.model.ids[i].clone(), p);
        }
    }

    pub fn auto_layout(&mut self, an: &Analysis) {
        let m = &self.model;
        let layer: Vec<u32> = {
            // Collapsed areas take the lowest layer of their members' neighbours.
            let mut l: Vec<u32> = m.ids.iter().map(|id| an.idx(id).map_or(0, |i| an.layer[i])).collect();
            for e in m.edges.iter().filter(|e| e.kind.is_logical()) {
                if m.nodes[e.b].group > 0 && m.nodes[e.a].group == 0 {
                    l[e.b] = l[e.b].max(l[e.a] + 1);
                }
            }
            l
        };
        let groups: Vec<Vec<usize>> = match self.view.layout {
            LayoutKind::Layered => vec![(0..m.ids.len()).collect()],
            LayoutKind::ByArea => {
                let mut g: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
                (0..m.ids.len()).for_each(|i| g.entry(&m.nodes[i].area).or_default().push(i));
                g.into_values().collect()
            }
        };
        let mut adj: Vec<Vec<usize>> = vec![vec![]; m.ids.len()];
        for e in &m.edges {
            adj[e.a].push(e.b);
            adj[e.b].push(e.a);
        }
        let blocks: Vec<Vec<(usize, Vec2)>> = groups.iter().map(|g| layered(g, &layer, &adj)).collect();
        let size = |b: &Vec<(usize, Vec2)>| b.iter().fold(Vec2::ZERO, |m, (_, p)| m.max(*p)) + vec2(W, H);
        // Shelf packing of the blocks.
        let total: f32 = blocks.iter().map(|b| (size(b).x + 80.0) * (size(b).y + 90.0)).sum();
        let shelf = (total * 1.8).sqrt().max(800.0);
        let (mut x, mut y, mut row) = (0.0, 0.0, 0.0f32);
        let mut pos = BTreeMap::new();
        for b in &blocks {
            let s = size(b);
            if x > 0.0 && x + s.x > shelf {
                x = 0.0;
                y += row + 90.0;
                row = 0.0;
            }
            for (i, p) in b {
                pos.insert(m.ids[*i].clone(), [x + p.x, y + p.y]);
            }
            x += s.x + 80.0;
            row = row.max(s.y);
        }
        self.view.positions.retain(|k, _| !m.at.contains_key(k));
        self.view.positions.extend(pos);
        self.fit = true;
        self.dirty = true;
    }

    fn rect(&self, i: usize) -> Rect {
        let p = self.view.positions.get(&self.model.ids[i]).copied().unwrap_or_default();
        Rect::from_min_size(pos2(p[0], p[1]), vec2(W, H))
    }
}

/// Barycenter-ordered layers, prerequisites at the bottom. Wide layers wrap into several rows.
fn layered(g: &[usize], layer: &[u32], adj: &[Vec<usize>]) -> Vec<(usize, Vec2)> {
    let mut levels: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    g.iter().for_each(|&i| levels.entry(layer[i]).or_default().push(i));
    let mut rows: Vec<Vec<usize>> = levels.into_values().collect();
    let mut slot: HashMap<usize, f32> = HashMap::new();
    let renumber = |r: &[usize], slot: &mut HashMap<usize, f32>| {
        let c = r.len() as f32 / 2.0;
        r.iter().enumerate().for_each(|(k, &i)| {
            slot.insert(i, k as f32 - c);
        });
    };
    rows.iter().for_each(|r| renumber(r, &mut slot));
    for pass in 0..6 {
        let order: Vec<usize> = if pass % 2 == 0 { (0..rows.len()).collect() } else { (0..rows.len()).rev().collect() };
        for r in order {
            let mut v: Vec<(f32, usize)> = rows[r]
                .iter()
                .map(|&i| {
                    let n: Vec<f32> = adj[i].iter().filter_map(|j| slot.get(j).copied()).collect();
                    (if n.is_empty() { slot[&i] } else { n.iter().sum::<f32>() / n.len() as f32 }, i)
                })
                .collect();
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            rows[r] = v.into_iter().map(|x| x.1).collect();
            renumber(&rows[r], &mut slot);
        }
    }
    let per_row = ((g.len() as f32).sqrt() * 1.6).ceil().max(6.0) as usize;
    let lines: Vec<&[usize]> = rows.iter().flat_map(|r| r.chunks(per_row)).collect();
    let widest = lines.iter().map(|l| l.len()).max().unwrap_or(1) as f32;
    let mut out = vec![];
    for (k, l) in lines.iter().rev().enumerate() {
        let off = (widest - l.len() as f32) / 2.0;
        for (j, &i) in l.iter().enumerate() {
            out.push((i, vec2((j as f32 + off) * (W + 34.0), k as f32 * (H + 56.0))));
        }
    }
    out
}

fn edge_color(kind: EdgeKind) -> Color32 {
    match kind {
        EdgeKind::Contradicts | EdgeKind::Blocks | EdgeKind::ProvidesCounterexample => theme::color(Tone::Red),
        EdgeKind::SupportsComputationally => theme::color(Tone::Purple),
        k if k.is_logical() => Color32::from_rgb(0x8a, 0x94, 0xa6),
        _ => Color32::from_rgb(0x5f, 0x86, 0x96),
    }
}

pub fn ui(cx: &mut Cx, ui: &mut Ui) {
    let ix = cx.s.ix.clone();
    let d = cx.s.d.clone();
    let an = &d.an;
    if std::mem::take(&mut cx.s.layouts_changed) && !cx.v.graph.dirty {
        let name = if cx.v.graph.model.ids.is_empty() { cx.s.p.manifest.preferences.default_graph_view.clone() } else { cx.v.graph.view.name.clone() };
        let name = if ids::check(&name).is_ok() { name } else { "main".into() };
        cx.v.graph.load(&cx.s.p, &name);
    }
    toolbar(cx, ui, an);
    if an.ids.is_empty() && ix.nodes().next().is_none() {
        ui.centered_and_justified(|ui| ui.weak("No mathematical records yet. Double-click here or use New to create one."));
    }
    let g = &mut cx.v.graph;
    g.rebuild(&ix, an, cx.s.focus.as_deref());
    g.seen = (ix.revision, an.revision);

    let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    g.canvas = resp.rect;
    let view = resp.rect;
    painter.rect_filled(view, 0.0, theme::BG);
    if view.width() < 10.0 {
        return;
    }

    if std::mem::take(&mut g.fit) && !g.model.ids.is_empty() {
        let b = (0..g.model.ids.len()).fold(Rect::NOTHING, |r, i| r.union(g.rect(i)));
        g.view.zoom = ((view.width() - 60.0) / b.width()).min((view.height() - 60.0) / b.height()).clamp(0.02, 1.1);
        let c = b.center().to_vec2();
        g.view.pan = [c.x, c.y];
    }
    if let Some(id) = g.center_on.take() {
        if let Some(&i) = g.model.at.get(&id) {
            let c = g.rect(i).center();
            g.view.pan = [c.x, c.y];
            g.view.zoom = g.view.zoom.max(0.8);
        }
    }

    // Zoom around the pointer.
    if resp.contains_pointer() {
        crate::app::claim_zoom(ui.ctx());
        let (scroll, pinch, ptr) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta(), i.pointer.hover_pos()));
        let f = (scroll * 0.0025).exp() * pinch;
        if let Some(p) = ptr.filter(|_| (f - 1.0).abs() > 1e-4) {
            let old = g.view.zoom;
            g.view.zoom = (old * f).clamp(0.02, 3.0);
            let off = (p - view.center()) * (1.0 / old - 1.0 / g.view.zoom);
            g.view.pan[0] += off.x;
            g.view.pan[1] += off.y;
        }
    }
    let zoom = g.view.zoom;
    let pan = vec2(g.view.pan[0], g.view.pan[1]);
    let to_screen = |p: Pos2| view.center() + (p.to_vec2() - pan) * zoom;
    let to_world = |p: Pos2| ((p - view.center()) / zoom + pan).to_pos2();
    let world_view = Rect::from_min_max(to_world(view.min), to_world(view.max)).expand(30.0);
    let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| view.contains(*p) && resp.contains_pointer());

    let n = g.model.ids.len();
    let rects: Vec<Rect> = (0..n).map(|i| g.rect(i)).collect();
    let visible: Vec<usize> = (0..n).filter(|&i| world_view.intersects(rects[i])).collect();
    let hover = pointer.and_then(|p| {
        let w = to_world(p);
        visible.iter().rev().copied().find(|&i| rects[i].contains(w))
    });
    // The right-hand handle of a node starts a new edge.
    let handle = |i: usize| to_screen(rects[i].right_center());
    let on_handle = zoom > 0.35 && hover.is_some_and(|i| g.model.nodes[i].group == 0 && pointer.is_some_and(|p| p.distance(handle(i)) < 9.0));

    // --- Highlighting
    let sel: HashSet<usize> = cx.s.selected.iter().filter_map(|s| g.model.at.get(s).copied()).collect();
    let single = if cx.s.selected.len() == 1 { cx.s.selected.first() } else { None };
    let (mut up, mut down) = (HashSet::new(), HashSet::new());
    if let Some(s) = single.filter(|_| g.highlight) {
        up = an.reach(s, true, usize::MAX).into_keys().filter_map(|i| g.model.at.get(an.id(i)).copied()).collect();
        down = an.reach(s, false, usize::MAX).into_keys().filter_map(|i| g.model.at.get(an.id(i)).copied()).collect();
    }
    let lit = |i: usize| sel.contains(&i) || up.contains(&i) || down.contains(&i);
    let dimming = !sel.is_empty() && g.highlight && single.is_some();

    // --- Area frames, outermost first
    if g.view.show_areas && zoom > 0.04 {
        let mut areas: BTreeMap<&str, Rect> = BTreeMap::new();
        for (i, v) in g.model.nodes.iter().enumerate() {
            let a = v.area.as_str();
            let ends = a.match_indices('/').map(|(k, _)| k).chain((!a.is_empty()).then_some(a.len()));
            for e in ends {
                let depth = a[..e].matches('/').count() as f32;
                let r = areas.entry(&a[..e]).or_insert(Rect::NOTHING);
                *r = r.union(rects[i].expand(22.0 - 7.0 * depth.min(2.0)));
            }
        }
        let mut toggled = None;
        for (a, r) in areas.iter().filter(|(_, r)| world_view.intersects(**r)) {
            let s = Rect::from_min_max(to_screen(r.min), to_screen(r.max));
            painter.rect(s, 4.0, Color32::from_rgba_unmultiplied(120, 140, 170, 9), Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 140, 170, 45)), egui::StrokeKind::Inside);
            let name = format!("▾ {a}");
            let tag = painter.text(s.left_top() + vec2(4.0, -2.0), Align2::LEFT_BOTTOM, name, FontId::proportional(11.0), theme::DIM);
            let tr = ui.interact(tag.expand(2.0).intersect(view), resp.id.with(("area", a)), Sense::click()).on_hover_text("Collapse this area");
            if tr.clicked() {
                toggled = Some(a.to_string());
            }
        }
        if let Some(a) = toggled {
            g.view.collapsed.insert(a);
            g.dirty = true;
        }
    }

    // --- Edges
    let mut drawn = 0;
    let mut skipped = 0;
    let mut near_edge: Option<(f32, usize)> = None;
    for (k, e) in g.model.edges.iter().enumerate() {
        if g.view.hide_relations && !e.kind.is_logical() {
            continue;
        }
        let (ra, rb) = (rects[e.a], rects[e.b]);
        if !world_view.intersects(ra.union(rb)) {
            continue;
        }
        let hot = sel.contains(&e.a) || sel.contains(&e.b);
        let path = hot || (lit(e.a) && lit(e.b));
        // Far zoomed out on a large project, unselected edges are only noise.
        if drawn > 6000 && !hot {
            skipped += 1;
            continue;
        }
        drawn += 1;
        let (a, b) = if ra.center().y >= rb.center().y {
            (ra.center_top(), rb.center_bottom())
        } else {
            (ra.center_bottom(), rb.center_top())
        };
        let (a, b) = if (ra.center().y - rb.center().y).abs() < H {
            if ra.center().x < rb.center().x { (ra.right_center(), rb.left_center()) } else { (ra.left_center(), rb.right_center()) }
        } else {
            (a, b)
        };
        let (sa, sb) = (to_screen(a), to_screen(b));
        let mut c = edge_color(e.kind);
        if dimming && !path {
            c = theme::blend(theme::BG, c, 0.25);
        } else if path && e.kind.is_logical() {
            c = Color32::from_rgb(0xc9, 0xd3, 0xe6);
        }
        let w = if path { 1.8 } else { 1.0 };
        if let Some(p) = pointer.filter(|_| zoom > 0.15) {
            let dist = seg_dist(p, sa, sb);
            if dist < 6.0 && near_edge.is_none_or(|n| dist < n.0) {
                near_edge = Some((dist, k));
            }
        }
        let dashed = !e.kind.is_logical() || matches!(e.link, Link::Strategy(_));
        if dashed && zoom > 0.15 {
            let (dash, gap) = if e.kind.is_logical() { (9.0, 4.0) } else { (4.0, 4.0) };
            painter.extend(egui::Shape::dashed_line(&[sa, sb], Stroke::new(w, c), dash, gap));
        } else {
            painter.line_segment([sa, sb], Stroke::new(w, c));
        }
        if zoom > 0.2 {
            let dir = (sb - sa).normalized();
            let s = (8.0 * zoom.sqrt()).clamp(4.0, 9.0);
            let side = vec2(-dir.y, dir.x) * s * 0.45;
            painter.add(egui::Shape::convex_polygon(vec![sb, sb - dir * s + side, sb - dir * s - side], c, Stroke::NONE));
        }
        if zoom > 0.55 && !e.kind.is_logical() && (path || !dimming) && sa.distance(sb) > 90.0 {
            let at = sa + (sb - sa) * 0.5;
            let gal = painter.layout_no_wrap(e.kind.label().to_lowercase(), FontId::proportional(10.5), c);
            let r = Rect::from_center_size(at, gal.size() + vec2(6.0, 2.0));
            painter.rect_filled(r, 2.0, theme::BG);
            painter.galley(r.min + vec2(3.0, 1.0), gal, c);
        }
    }

    // --- Nodes
    let mut expand = None;
    for &i in &visible {
        let v = &g.model.nodes[i];
        let r = Rect::from_min_max(to_screen(rects[i].min), to_screen(rects[i].max));
        let tc = theme::color(v.tone);
        let faded = dimming && !lit(i);
        let k = if faded { 0.3 } else { 1.0 };
        let mix = |c: Color32| theme::blend(theme::BG, c, k);
        if zoom < 0.12 {
            painter.rect_filled(r, 0.0, mix(tc));
            continue;
        }
        let round = if v.foundational { 1.0 } else { 5.0 * zoom.min(1.0) };
        let stroke = if sel.contains(&i) {
            Stroke::new(2.5, Color32::WHITE)
        } else if up.contains(&i) {
            Stroke::new(1.8, theme::ACCENT)
        } else if down.contains(&i) {
            Stroke::new(1.8, Color32::from_rgb(0xe8, 0xa0, 0x60))
        } else if hover == Some(i) {
            Stroke::new(1.5, theme::TEXT)
        } else {
            Stroke::new(1.0, mix(theme::blend(theme::RAISED, tc, 0.55)))
        };
        if v.group > 0 {
            painter.rect_filled(r.translate(vec2(4.0, 4.0) * zoom), round, mix(theme::RAISED));
        }
        painter.rect(r, round, mix(theme::blend(theme::RAISED, tc, 0.13)), stroke, egui::StrokeKind::Inside);
        painter.rect_filled(Rect::from_min_size(r.min, vec2((5.0 * zoom).max(2.0), r.height())), round, mix(tc));
        if zoom > 0.38 {
            let clip = painter.with_clip_rect(r.shrink(3.0).intersect(view));
            let fs = (13.0 * zoom).round().clamp(5.0, 40.0);
            let x = r.left() + 11.0 * zoom;
            clip.text(pos2(x, r.top() + 6.0 * zoom), Align2::LEFT_TOP, &v.title, FontId::proportional(fs), mix(theme::TEXT));
            clip.text(pos2(x, r.bottom() - 6.0 * zoom), Align2::LEFT_BOTTOM, &v.sub, FontId::proportional((fs * 0.8).round()), mix(tc));
        }
        if v.group > 0 && zoom > 0.15 {
            let b = Rect::from_min_size(r.right_top() + vec2(-24.0, 2.0), vec2(22.0, 20.0));
            painter.text(b.center(), Align2::CENTER_CENTER, "▸", FontId::proportional(14.0), theme::TEXT);
            if ui.interact(b, resp.id.with(("expand", i)), Sense::click()).clicked() {
                expand = Some(v.title.clone());
            }
        }
    }
    if let Some(i) = hover.filter(|&i| zoom > 0.35 && g.model.nodes[i].group == 0) {
        painter.circle(handle(i), if on_handle { 6.0 } else { 4.0 }, theme::ACCENT, Stroke::new(1.0, Color32::WHITE));
    }
    if let Some(a) = expand {
        g.view.collapsed.remove(&a);
        g.dirty = true;
    }

    // --- Interaction
    let mods = ui.input(|i| i.modifiers);
    if resp.drag_started_by(egui::PointerButton::Primary) {
        let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(view.center());
        let w = to_world(origin);
        let hit = visible.iter().rev().copied().find(|&i| rects[i].contains(w) || handle(i).distance(origin) < 9.0);
        match hit {
            Some(i) if zoom > 0.35 && handle(i).distance(origin) < 9.0 && g.model.nodes[i].group == 0 => g.edge_from = Some(g.model.ids[i].clone()),
            Some(i) => {
                let id = g.model.ids[i].clone();
                if !cx.s.selected.contains(&id) {
                    if mods.command || mods.shift {
                        cx.s.selected.insert(id);
                    } else if g.model.nodes[i].group == 0 {
                        cx.s.select(&id);
                    } else {
                        cx.s.selected = BTreeSet::from([id]);
                    }
                }
            }
            None if mods.shift => g.box_from = Some(w),
            None => {}
        }
        ui.data_mut(|d| d.insert_temp(resp.id.with("node"), hit.is_some()));
    }
    let on_node: bool = ui.data(|d| d.get_temp(resp.id.with("node"))).unwrap_or(false);
    if resp.dragged_by(egui::PointerButton::Primary) && g.edge_from.is_none() && g.box_from.is_none() {
        let dl = resp.drag_delta() / zoom;
        if on_node {
            for id in &cx.s.selected {
                if let Some(p) = g.view.positions.get_mut(id) {
                    p[0] += dl.x;
                    p[1] += dl.y;
                }
            }
            g.dirty = true;
        } else {
            g.view.pan[0] -= dl.x;
            g.view.pan[1] -= dl.y;
        }
    }
    if resp.dragged_by(egui::PointerButton::Middle) {
        let dl = resp.drag_delta() / zoom;
        g.view.pan[0] -= dl.x;
        g.view.pan[1] -= dl.y;
    }
    if let (Some(from), Some(p)) = (g.box_from, ui.input(|i| i.pointer.latest_pos())) {
        let b = Rect::from_two_pos(from, to_world(p));
        painter.rect(Rect::from_two_pos(to_screen(from), p), 0.0, Color32::from_rgba_unmultiplied(108, 168, 240, 25), Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
        if resp.drag_stopped() {
            g.box_from = None;
            let hit = (0..n).filter(|&i| b.intersects(rects[i])).map(|i| g.model.ids[i].clone());
            if !mods.command {
                cx.s.selected.clear();
            }
            cx.s.selected.extend(hit);
        }
    }
    if let (Some(from), Some(p)) = (g.edge_from.clone(), ui.input(|i| i.pointer.latest_pos())) {
        if let Some(&i) = g.model.at.get(&from) {
            painter.arrow(handle(i), p - handle(i), Stroke::new(2.0, theme::ACCENT));
        }
        if resp.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
            g.edge_from = None;
            if let Some(j) = hover.filter(|&j| g.model.ids[j] != from && g.model.nodes[j].group == 0) {
                g.pending_edge = Some((from, g.model.ids[j].clone(), p));
            }
        }
    }
    if resp.clicked() {
        g.picked_edge = None;
        match hover {
            Some(i) if mods.command || mods.shift => {
                let id = g.model.ids[i].clone();
                if !cx.s.selected.remove(&id) {
                    cx.s.selected.insert(id);
                }
            }
            Some(i) if g.model.nodes[i].group == 0 => cx.acts.push(Act::Select(g.model.ids[i].clone())),
            Some(i) => cx.s.selected = BTreeSet::from([g.model.ids[i].clone()]),
            None => match near_edge {
                Some((_, k)) => g.picked_edge = pointer.map(|p| (k, p)),
                None => cx.s.selected.clear(),
            },
        }
    }
    if resp.double_clicked() {
        match hover {
            Some(i) if g.model.nodes[i].group == 0 => cx.acts.push(Act::Open(Tab::Record(g.model.ids[i].clone()))),
            Some(_) => {}
            None => cx.acts.push(Act::NewNode(None, pointer.map(|p| to_world(p) - vec2(W, H) / 2.0).map(|p| [p.x, p.y]))),
        }
    }
    if let Some(node) = hover.and_then(|i| ix.node(&g.model.ids[i])) {
        resp.clone().on_hover_text_at_pointer(theme::node_status_help(node, an.unconditional(&node.id)));
    } else if hover.is_none() {
        if let Some((_, k)) = near_edge.filter(|_| g.picked_edge.is_none()) {
            let e = &g.model.edges[k];
            let extra = match &e.link {
                Link::Strategy(s) => format!(" (strategy: {s})"),
                _ => String::new(),
            };
            let (from, to) = if e.kind.is_logical() && e.kind != EdgeKind::Proves { (e.b, e.a) } else { (e.a, e.b) };
            let t = format!("{} — {} — {}{extra}", g.model.ids[from], e.kind.label().to_lowercase(), g.model.ids[to]);
            resp.clone().on_hover_text_at_pointer(t);
        }
    }
    if resp.contains_pointer() && !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(egui::Key::Delete)) {
        let v: Vec<String> = cx.s.selected.iter().filter(|s| !s.starts_with("area:")).cloned().collect();
        if !v.is_empty() {
            cx.acts.push(Act::AskDelete(v));
        }
    }
    if resp.secondary_clicked() {
        if let Some(i) = hover.filter(|&i| !sel.contains(&i) && g.model.nodes[i].group == 0) {
            cx.s.select(&g.model.ids[i].clone());
        }
    }
    let selected: Vec<String> = cx.s.selected.iter().filter(|s| !s.starts_with("area:")).cloned().collect();
    resp.context_menu(|ui| {
        if selected.is_empty() {
            if ui.button("New record here…").clicked() {
                cx.acts.push(Act::NewNode(None, None));
                ui.close();
            }
            return;
        }
        ui.weak(if selected.len() == 1 { selected[0].clone() } else { format!("{} records", selected.len()) });
        if selected.len() == 1 && ui.button("Open").clicked() {
            cx.acts.push(Act::Open(Tab::Record(selected[0].clone())));
            ui.close();
        }
        if selected.len() == 1 && ui.button("Show dependency frontier").clicked() {
            cx.acts.push(Act::Frontier(selected[0].clone()));
            ui.close();
        }
        if ui.button("Create handoff from selection").clicked() {
            cx.acts.push(Act::Handoff(selected.clone()));
            ui.close();
        }
        if ui.button("Verify linked declarations…").clicked() {
            cx.acts.push(Act::Verify(selected.clone()));
            ui.close();
        }
        ui.menu_button("Move to area", |ui| {
            for a in ix.areas() {
                if ui.button(&a).clicked() {
                    for id in &selected {
                        cx.s.modify(id, |r| if let Record::Node(n) = r { n.area = a.clone() });
                    }
                    ui.close();
                }
            }
        });
        ui.separator();
        if ui.button("Delete…").clicked() {
            cx.acts.push(Act::AskDelete(selected.clone()));
            ui.close();
        }
    });

    minimap(g, &painter, ui, view, world_view, &rects, resp.id);
    legend(&painter, view, g.model.hidden, skipped, n);
    edge_popups(cx, ui, &ix);
}

fn seg_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1.0)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn legend(p: &egui::Painter, view: Rect, hidden: usize, skipped: usize, n: usize) {
    let mut t = format!("{n} nodes");
    if hidden > 0 {
        t += &format!(" · {hidden} filtered out");
    }
    if skipped > 0 {
        t += &format!(" · {skipped} edges hidden at this zoom");
    }
    let y = view.bottom() - 10.0;
    let f = FontId::proportional(11.0);
    let mut x = view.left() + 12.0;
    let r = p.text(pos2(x, y), Align2::LEFT_BOTTOM, t, f.clone(), theme::DIM);
    x = r.right() + 18.0;
    for (name, dash, c) in [
        ("required", 0.0, edge_color(EdgeKind::DependsOn)),
        ("one alternative", 9.0, edge_color(EdgeKind::DependsOn)),
        ("research relation", 4.0, edge_color(EdgeKind::Implies)),
    ] {
        let l = [pos2(x, y - 6.0), pos2(x + 26.0, y - 6.0)];
        if dash > 0.0 {
            p.extend(egui::Shape::dashed_line(&l, Stroke::new(1.5, c), dash, 4.0));
        } else {
            p.line_segment(l, Stroke::new(1.5, c));
        }
        x = p.text(pos2(x + 31.0, y), Align2::LEFT_BOTTOM, name, f.clone(), theme::DIM).right() + 14.0;
    }
}

fn minimap(g: &mut GraphState, painter: &egui::Painter, ui: &Ui, view: Rect, wv: Rect, rects: &[Rect], id: egui::Id) {
    if rects.len() < 8 || view.width() < 420.0 || view.height() < 260.0 {
        return;
    }
    let all = rects.iter().fold(Rect::NOTHING, |a, r| a.union(*r)).expand(60.0);
    let size = vec2(170.0, 110.0);
    let frame = Rect::from_min_size(view.right_bottom() - size - vec2(12.0, 12.0), size);
    painter.rect(frame, 2.0, Color32::from_rgba_unmultiplied(20, 22, 26, 225), Stroke::new(1.0, theme::LINE), egui::StrokeKind::Inside);
    let k = (size.x / all.width()).min(size.y / all.height());
    let o = frame.center() - all.center().to_vec2() * k;
    let map = |p: Pos2| o + p.to_vec2() * k;
    let p = painter.with_clip_rect(frame);
    let step = rects.len().div_ceil(3000);
    for (i, r) in rects.iter().enumerate().step_by(step) {
        let m = Rect::from_min_max(map(r.min), map(r.max));
        p.rect_filled(Rect::from_center_size(m.center(), m.size().max(vec2(2.0, 1.5))), 0.0, theme::color(g.model.nodes[i].tone));
    }
    p.rect_stroke(Rect::from_min_max(map(wv.min), map(wv.max)), 0.0, Stroke::new(1.0, Color32::WHITE), egui::StrokeKind::Inside);
    let r = ui.interact(frame, id.with("minimap"), Sense::click_and_drag());
    if let Some(p) = r.interact_pointer_pos() {
        let w = (p - o) / k;
        g.view.pan = [w.x, w.y];
    }
}

fn toolbar(cx: &mut Cx, ui: &mut Ui, an: &Analysis) {
    egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 5)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            let g = &mut cx.v.graph;
            let star = if g.dirty { " •" } else { "" };
            ui.menu_button(format!("View: {}{star}", g.view.name), |ui| {
                for n in list_views(&cx.s.p) {
                    if ui.selectable_label(n == g.view.name, &n).clicked() {
                        g.load(&cx.s.p, &n);
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button("Save view").clicked() {
                    match g.save(&cx.s.p) {
                        Ok(()) => cx.s.toast(format!("Saved graph view `{}`", g.view.name), false),
                        Err(e) => cx.s.toast(e, true),
                    }
                    ui.close();
                }
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut g.save_as).hint_text("new-view-name").desired_width(130.0));
                    if ui.add_enabled(ids::check(&g.save_as).is_ok(), egui::Button::new("Save as")).clicked() {
                        g.view.name = std::mem::take(&mut g.save_as);
                        if let Err(e) = g.save(&cx.s.p) {
                            cx.s.toast(e, true);
                        }
                        ui.close();
                    }
                });
            });
            if ui.button("Auto layout").on_hover_text("Recompute all positions in this view").clicked() {
                g.auto_layout(an);
            }
            for (k, l, h) in [
                (LayoutKind::Layered, "Layered", "Topological: prerequisites below what depends on them"),
                (LayoutKind::ByArea, "By area", "One block per research area"),
            ] {
                if ui.selectable_label(g.view.layout == k, l).on_hover_text(h).clicked() {
                    g.view.layout = k;
                    // Area boxes only separate cleanly when the layout groups by area.
                    g.view.show_areas = k == LayoutKind::ByArea;
                    g.auto_layout(an);
                }
            }
            if ui.button("Fit").clicked() {
                g.fit = true;
            }
            ui.separator();
            ui.add(egui::TextEdit::singleline(&mut g.view.filter).hint_text("Filter: type:lemma status:open …").desired_width(210.0));
            if !g.view.filter.is_empty() && ui.small_button("✖").clicked() {
                g.view.filter.clear();
            }
            ui.separator();
            ui.toggle_value(&mut g.focus_on, "Focus").on_hover_text("Show only the selected record and its neighbourhood");
            if g.focus_on {
                ui.add(egui::DragValue::new(&mut g.focus_depth).range(1..=20).suffix(" levels"));
            }
            ui.toggle_value(&mut g.highlight, "Highlight").on_hover_text("Blue: prerequisites of the selection. Orange: results that depend on it");
            let mut rel = !g.view.hide_relations;
            if ui.toggle_value(&mut rel, "Relations").on_hover_text("Non-logical research relationships").clicked() {
                g.view.hide_relations = !rel;
            }
            ui.toggle_value(&mut g.view.show_areas, "Areas");
            if !g.view.collapsed.is_empty() && ui.button("Expand all").clicked() {
                g.view.collapsed.clear();
            }
            if !an.cycles.is_empty() {
                let r = theme::badge(ui, Tone::Red, "⚠", &format!("{} circular proof dependencies", an.cycles.len()));
                if r.interact(Sense::click()).on_hover_text("Open diagnostics").clicked() {
                    cx.acts.push(Act::Open(Tab::Diagnostics));
                }
            }
            ui.weak("Graph controls").on_hover_text("Drag: pan or move nodes · Wheel: zoom · Shift+drag: box select · Ctrl+click: add to selection\nDrag from a node's right handle: new edge · Double-click: open / create · Delete: delete selection");
        });
    });
}

fn edge_popups(cx: &mut Cx, ui: &mut Ui, ix: &Index) {
    if let Some((from, to, at)) = cx.v.graph.pending_edge.clone() {
        let mut open = true;
        egui::Window::new("New edge").fixed_pos(at).resizable(false).collapsible(false).open(&mut open).show(ui.ctx(), |ui| {
            ui.label(RichText::new(format!("{from}  →  {to}")).monospace());
            ui.weak("Proof dependencies");
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width(330.0);
                for &k in EdgeKind::ALL.iter().filter(|k| k.is_logical()) {
                    if ui.button(k.label()).clicked() {
                        create_edge(cx, &from, k, &to);
                    }
                }
            });
            ui.weak("Research relationships");
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width(330.0);
                for &k in EdgeKind::ALL.iter().filter(|k| !k.is_logical()) {
                    if ui.button(k.label()).clicked() {
                        create_edge(cx, &from, k, &to);
                    }
                }
            });
        });
        if !open {
            cx.v.graph.pending_edge = None;
        }
    }
    let Some((k, at)) = cx.v.graph.picked_edge else { return };
    let Some((kind, link, a, b)) = cx.v.graph.model.edges.get(k).map(|e| {
        let m = &cx.v.graph.model;
        (e.kind, e.link.clone(), m.ids[e.a].clone(), m.ids[e.b].clone())
    }) else {
        return;
    };
    let mut open = true;
    egui::Window::new("Edge").fixed_pos(at).resizable(false).collapsible(false).open(&mut open).show(ui.ctx(), |ui| match &link {
        Link::Edge(id) => {
            let Some(e) = ix.get(id).and_then(|r| r.as_edge().cloned()) else { return };
            ui.label(RichText::new(format!("{} → {}", e.from, e.to)).monospace());
            let mut new = e.kind;
            egui::ComboBox::from_id_salt("edge-kind").selected_text(new.label()).show_ui(ui, |ui| {
                for &k in EdgeKind::ALL {
                    ui.selectable_value(&mut new, k, k.label());
                }
            });
            if new != e.kind {
                cx.s.modify(id, |r| if let Record::Edge(e) = r { e.kind = new });
            }
            if !e.note.is_empty() {
                ui.label(&e.note);
            }
            ui.horizontal(|ui| {
                if ui.button("Edit").clicked() {
                    cx.acts.push(Act::Open(Tab::Record(id.clone())));
                }
                if ui.button("Delete").clicked() {
                    cx.s.delete(id);
                    cx.v.graph.picked_edge = None;
                }
            });
        }
        Link::Inline => {
            ui.label(RichText::new(format!("{b} {} {a}", kind.label().to_lowercase())).monospace());
            if a.starts_with("area:") || b.starts_with("area:") {
                ui.weak("Expand the area to edit this dependency.");
            } else if ui.button("Remove dependency").clicked() {
                cx.s.modify(&b, |r| if let Record::Node(n) = r { n.depends_on.retain(|d| *d != a) });
                cx.v.graph.picked_edge = None;
            }
        }
        Link::Strategy(s) => {
            ui.label(format!("Needed only by the alternative “{s}” of {b}"));
            if ui.button("Edit strategies").clicked() {
                cx.acts.push(Act::Open(Tab::Record(b.clone())));
            }
        }
    });
    if !open {
        cx.v.graph.picked_edge = None;
    }
}

/// Plain dependencies go into the record itself; every other relation becomes an edge file.
fn create_edge(cx: &mut Cx, from: &str, kind: EdgeKind, to: &str) {
    cx.v.graph.pending_edge = None;
    if kind == EdgeKind::DependsOn {
        cx.s.modify(from, |r| {
            if let Record::Node(n) = r {
                if !n.depends_on.iter().any(|d| d == to) {
                    n.depends_on.push(to.into());
                }
            }
        });
    } else {
        let id = ids::generate("e", &format!("{from} {} {to}", kind.key()), |i| cx.s.ix.exists(i));
        cx.s.create(Record::Edge(Edge { id, from: from.into(), kind, to: to.into(), created: fsx::now(), ..Default::default() }));
    }
}

/// Shared by the inspector: short description of derived support.
pub fn support_badge(ui: &mut Ui, s: Support) {
    let (t, i, help) = match s {
        Support::Unconditional => (Tone::Green, "✔", "The recorded prerequisite route is established."),
        Support::Conditional => (Tone::Yellow, "◇", "The recorded prerequisite route relies on stated assumptions."),
        Support::Unresolved => (Tone::Yellow, "○", "At least one required prerequisite remains unresolved on each recorded route."),
    };
    theme::badge(ui, t, i, s.label()).on_hover_text(help);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layered_layout_has_no_overlaps_and_respects_order() {
        let layer = [0, 0, 1, 2, 0, 1];
        let adj = vec![vec![2], vec![2, 5], vec![0, 1, 3], vec![2], vec![], vec![1]];
        let p = layered(&[0, 1, 2, 3, 4, 5], &layer, &adj);
        assert_eq!(p.len(), 6);
        for (i, a) in &p {
            for (j, b) in &p {
                assert!(i == j || (a.x - b.x).abs() >= W || (a.y - b.y).abs() >= H);
            }
        }
        let y = |k: usize| p.iter().find(|x| x.0 == k).unwrap().1.y;
        assert!(y(3) < y(2) && y(2) < y(0), "prerequisites are drawn below");
    }
}
