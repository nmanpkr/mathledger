//! Deterministic dependency analysis over mathematical records.
//!
//! Each record has a requirement tree: `depends_on` and logical edges are AND-ed; strategies and
//! attached `proves` records are alternatives (OR). Nothing here infers truth: "support" only
//! propagates the statuses researchers recorded.

use crate::index::Index;
use crate::model::*;
use petgraph::graph::{DiGraph, NodeIndex};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

#[derive(Clone, Debug, PartialEq)]
pub enum Req {
    Node(u32),
    Missing(String),
    All(Vec<Req>),
    Any(Vec<Req>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    /// Some prerequisite is missing, unresolved, refuted, or part of a cycle.
    Unresolved,
    /// Rests only on established records and explicitly assumed hypotheses / conditional results.
    Conditional,
    /// Every prerequisite is recorded as established.
    Unconditional,
}
impl Support {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unresolved => "Prerequisites unresolved",
            Self::Conditional => "Rests on assumptions",
            Self::Unconditional => "Prerequisites established",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Alternative {
    pub label: String,
    pub req: Req,
    /// Failed and abandoned routes are kept for history but never count as open alternatives.
    pub live: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Info {
    pub mandatory: Vec<Req>,
    pub alternatives: Vec<Alternative>,
}

#[derive(Clone, Default)]
pub struct Analysis {
    pub revision: u64,
    pub ids: Vec<String>,
    pub at: HashMap<String, u32>,
    pub info: Vec<Info>,
    /// Logical prerequisites (AND and live OR branches), deduplicated.
    pub prereqs: Vec<Vec<u32>>,
    pub dependents: Vec<Vec<u32>>,
    pub support: Vec<Support>,
    /// Whether the record itself counts as established, ignoring prerequisites.
    pub standing: Vec<Standing>,
    /// Cycles that make a proof circular.
    pub cycles: Vec<Vec<u32>>,
    /// Cycles that exist only through alternative strategies.
    pub soft_cycles: Vec<Vec<u32>>,
    /// Longest-path layer in the logical graph; records on cycles share a layer.
    pub layer: Vec<u32>,
    pub downstream: Vec<u32>,
    pub missing: Vec<(u32, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    Established,
    Assumed,
    Conditional,
    Unresolved,
    /// Disproved, withdrawn, superseded or a failed approach: cannot support anything.
    Invalid,
}

pub fn standing(n: &Node) -> Standing {
    use MathStatus::*;
    match n.math_status {
        Disproved | FailedApproach | Superseded | Withdrawn => Standing::Invalid,
        _ if n.kind == NodeType::Hypothesis => Standing::Assumed,
        _ if n.kind.foundational() => Standing::Established,
        // Numerical observations and heuristic computations never establish anything.
        _ if n.kind == NodeType::NumericalObservation => Standing::Unresolved,
        Proved if n.kind == NodeType::ComputationalCertificate && n.rigor.unwrap_or_default() == Rigor::Heuristic => {
            Standing::Unresolved
        }
        Proved => Standing::Established,
        Conditional => Standing::Conditional,
        _ => Standing::Unresolved,
    }
}

impl Analysis {
    /// Scenario only: supply a result without changing any project record.
    pub fn assuming_established(&self, id: &str) -> Option<Self> {
        let index = self.idx(id)?;
        let mut copy = self.clone();
        copy.info[index] = Info::default();
        copy.standing[index] = Standing::Established;
        copy.support = propagate(&copy.info, &copy.standing, &copy.dependents);
        Some(copy)
    }

    /// Readiness of each recorded route, including common prerequisites.
    pub fn route_support(&self, i: usize) -> Vec<(Option<&str>, Support, Vec<String>)> {
        fn dependencies(analysis: &Analysis, req: &Req, ids: &mut BTreeSet<String>) {
            match req {
                Req::Node(i) => { ids.insert(analysis.id(*i).into()); }
                Req::Missing(id) => { ids.insert(id.clone()); }
                Req::All(items) => items.iter().for_each(|item| dependencies(analysis, item, ids)),
                Req::Any(items) => {
                    let best = eval(req, &analysis.support);
                    items.iter().filter(|item| eval(item, &analysis.support) == best)
                        .for_each(|item| dependencies(analysis, item, ids));
                }
            }
        }
        let info = &self.info[i];
        let common = info.mandatory.iter().map(|req| eval(req, &self.support)).min().unwrap_or(Support::Unconditional);
        let mut shared = BTreeSet::new();
        info.mandatory.iter().for_each(|req| dependencies(self, req, &mut shared));
        if info.alternatives.is_empty() {
            return if info.mandatory.is_empty() { vec![] } else { vec![(None, common, shared.into_iter().collect())] };
        }
        info.alternatives.iter().filter(|route| route.live).map(|route| {
            let mut ids = shared.clone();
            dependencies(self, &route.req, &mut ids);
            (Some(route.label.as_str()), common.min(eval(&route.req, &self.support)), ids.into_iter().collect())
        }).collect()
    }

    pub fn build(ix: &Index) -> Analysis {
        let nodes: Vec<&Node> = ix.nodes().collect();
        let ids: Vec<String> = nodes.iter().map(|n| n.id.clone()).collect();
        let at: HashMap<String, u32> = ids.iter().enumerate().map(|(i, s)| (s.clone(), i as u32)).collect();
        let n = nodes.len();
        let mut missing = vec![];
        let mut info: Vec<Info> = vec![Info::default(); n];

        fn conv(r: &Requirement, me: u32, at: &HashMap<String, u32>, missing: &mut Vec<(u32, String)>) -> Req {
            match r {
                Requirement::Id(s) => match at.get(s) {
                    Some(i) => Req::Node(*i),
                    None => {
                        missing.push((me, s.clone()));
                        Req::Missing(s.clone())
                    }
                },
                Requirement::All { all } => Req::All(all.iter().map(|r| conv(r, me, at, missing)).collect()),
                Requirement::Any { any } => Req::Any(any.iter().map(|r| conv(r, me, at, missing)).collect()),
            }
        }
        for (i, node) in nodes.iter().enumerate() {
            let me = i as u32;
            for d in &node.depends_on {
                info[i].mandatory.push(conv(&Requirement::Id(d.clone()), me, &at, &mut missing));
            }
            for (k, s) in node.strategies.iter().enumerate() {
                let label = match (s.title.is_empty(), s.id.is_empty()) {
                    (false, _) => s.title.clone(),
                    (true, false) => s.id.clone(),
                    _ => format!("strategy {}", k + 1),
                };
                let req = Req::All(s.requires.iter().map(|r| conv(r, me, &at, &mut missing)).collect());
                let live = !matches!(s.status, StrategyStatus::Failed | StrategyStatus::Abandoned);
                info[i].alternatives.push(Alternative { label, req, live });
            }
        }
        for e in ix.edges().filter(|e| e.kind.is_logical()) {
            // `P proves T` makes P an alternative route for T; the others make `to` a prerequisite.
            let (user, need) = if e.kind == EdgeKind::Proves { (&e.to, &e.from) } else { (&e.from, &e.to) };
            let Some(&u) = at.get(user) else { continue };
            let req = conv(&Requirement::Id(need.clone()), u, &at, &mut missing);
            if e.kind == EdgeKind::Proves {
                let live = !matches!(&req, Req::Node(p) if standing(nodes[*p as usize]) == Standing::Invalid);
                info[u as usize].alternatives.push(Alternative { label: format!("proof {need}"), req, live });
            } else {
                info[u as usize].mandatory.push(req);
            }
        }

        fn leaves(r: &Req, out: &mut Vec<u32>) {
            match r {
                Req::Node(i) => out.push(*i),
                Req::Missing(_) => {}
                Req::All(v) | Req::Any(v) => v.iter().for_each(|r| leaves(r, out)),
            }
        }
        let mut hard: Vec<Vec<u32>> = Vec::with_capacity(n);
        let mut prereqs: Vec<Vec<u32>> = Vec::with_capacity(n);
        let mut dependents: Vec<Vec<u32>> = vec![vec![]; n];
        for (i, inf) in info.iter().enumerate() {
            let mut h = vec![];
            inf.mandatory.iter().for_each(|r| leaves(r, &mut h));
            let mut all = h.clone();
            inf.alternatives.iter().filter(|a| a.live).for_each(|a| leaves(&a.req, &mut all));
            for v in [&mut h, &mut all] {
                v.sort_unstable();
                v.dedup();
            }
            all.iter().for_each(|&p| dependents[p as usize].push(i as u32));
            hard.push(h);
            prereqs.push(all);
        }

        let sccs = scc(&prereqs);
        let cycles = cyclic(&hard, scc(&hard));
        let hard_members: BTreeSet<u32> = cycles.iter().flatten().copied().collect();
        let soft_cycles: Vec<Vec<u32>> = cyclic(&prereqs, sccs.clone())
            .into_iter()
            .filter(|c| !c.iter().any(|m| hard_members.contains(m)))
            .collect();

        let standing: Vec<Standing> = nodes.iter().map(|n| standing(n)).collect();
        let support = propagate(&info, &standing, &dependents);
        let (layer, downstream) = closure_stats(&prereqs, &dependents, &sccs);
        missing.sort();
        missing.dedup();
        Analysis {
            revision: ix.revision,
            ids,
            at,
            info,
            prereqs,
            dependents,
            support,
            standing,
            cycles,
            soft_cycles,
            layer,
            downstream,
            missing,
        }
    }

    pub fn idx(&self, id: &str) -> Option<usize> {
        self.at.get(id).map(|i| *i as usize)
    }
    pub fn id(&self, i: u32) -> &str {
        &self.ids[i as usize]
    }
    pub fn support_of(&self, id: &str) -> Support {
        self.idx(id).map(|i| self.support[i]).unwrap_or(Support::Unresolved)
    }
    /// Nothing the record's own proof needs is unresolved, taking alternatives into account.
    pub fn ready(&self, i: usize) -> bool {
        needs(&self.info[i], &self.support) != Support::Unresolved
    }
    pub fn unconditional(&self, id: &str) -> bool {
        self.support_of(id) == Support::Unconditional
    }

    /// Transitive closure with distance, limited to `depth` steps.
    pub fn reach(&self, start: &str, up: bool, depth: usize) -> BTreeMap<u32, usize> {
        let adj = if up { &self.prereqs } else { &self.dependents };
        let mut out = BTreeMap::new();
        let Some(s) = self.idx(start) else { return out };
        let mut q = VecDeque::from([(s as u32, 0usize)]);
        while let Some((u, d)) = q.pop_front() {
            if d >= depth {
                continue;
            }
            for &v in &adj[u as usize] {
                if v as usize != s && !out.contains_key(&v) {
                    out.insert(v, d + 1);
                    q.push_back((v, d + 1));
                }
            }
        }
        out
    }

    /// Records ordered so that prerequisites come first. `None` if the logical graph has a cycle.
    pub fn topological(&self) -> Option<Vec<u32>> {
        if !self.cycles.is_empty() || !self.soft_cycles.is_empty() {
            return None;
        }
        let mut v: Vec<u32> = (0..self.ids.len() as u32).collect();
        v.sort_by_key(|&i| (self.layer[i as usize], i));
        Some(v)
    }

    /// Why is `target` not unconditionally supported? Walks the requirement tree.
    pub fn frontier(&self, target: &str) -> Option<Frontier> {
        let t = self.idx(target)? as u32;
        // The walk recurses along dependency chains, which can be thousands of records long.
        std::thread::scope(|s| {
            std::thread::Builder::new()
                .stack_size(256 << 20)
                .spawn_scoped(s, || self.frontier_inner(t, target))
                .ok()?
                .join()
                .ok()
        })
    }

    /// A chosen top-level strategy, including the target's common requirements.
    pub fn compare_routes(&self, target: &str, left: usize, right: usize) -> Option<[RouteComparison; 2]> {
        let owner = self.idx(target)?;
        let info = &self.info[owner];
        let chosen = [info.alternatives.get(left)?, info.alternatives.get(right)?];
        if left == right || chosen.iter().any(|route| !route.live) {
            return None;
        }
        std::thread::scope(|scope| {
            std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(scope, || {
                chosen.map(|route| {
                    let requirements = info.mandatory.iter().chain([&route.req]);
                    let support = requirements.clone().map(|req| eval(req, &self.support)).min().unwrap_or(Support::Unconditional);
                    let required = requirements.clone().flat_map(required_nodes).collect::<BTreeSet<_>>();
                    let mut items = Vec::new();
                    let mut groups = Vec::new();
                    let mut seen = BTreeSet::from([owner as u32]);
                    let mut walker = Walker { an: self, budget: WALK_BUDGET, depth: 0 };
                    for req in requirements {
                        walker.walk(owner as u32, req, &mut seen, &mut items, &mut groups);
                    }
                    items.sort_by(|a, b| a.id.cmp(&b.id));
                    RouteComparison {
                        label: route.label.clone(), support, items, groups, truncated: walker.budget == 0,
                        required: required.into_iter().map(|id| self.id(id).into()).collect(),
                    }
                })
            }).ok()?.join().ok()
        })
    }

    fn frontier_inner(&self, t: u32, target: &str) -> Frontier {
        let mut f = Frontier { target: target.into(), target_support: self.support_of(target), ..Default::default() };
        let mut seen = BTreeSet::from([t]);
        let mut w = Walker { an: self, budget: WALK_BUDGET, depth: 0 };
        for r in &self.info[t as usize].mandatory {
            w.walk(t, r, &mut seen, &mut f.mandatory, &mut f.groups);
        }
        w.alternatives(t, &mut seen, &mut f.groups);
        f.truncated = w.budget == 0;
        f.mandatory.sort_by(|a, b| (!a.ready, &a.id).cmp(&(!b.ready, &b.id)));
        f
    }

    /// Records with the most transitive dependents that are not yet unconditionally supported.
    pub fn bottlenecks(&self, limit: usize) -> Vec<(u32, u32)> {
        let mut v: Vec<(u32, u32)> = (0..self.ids.len())
            .filter(|&i| self.support[i] != Support::Unconditional && self.downstream[i] > 0)
            .map(|i| (i as u32, self.downstream[i]))
            .collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v.truncate(limit);
        v
    }
}

/// Nested alternatives can multiply; the walk stops (and says so) after this many steps.
const WALK_BUDGET: usize = 200_000;
const WALK_DEPTH: usize = 50_000;

struct Walker<'a> {
    an: &'a Analysis,
    budget: usize,
    depth: usize,
}
impl Walker<'_> {
    fn alternatives(&mut self, owner: u32, seen: &mut BTreeSet<u32>, groups: &mut Vec<Group>) {
        let an = self.an;
        let alts = &an.info[owner as usize].alternatives;
        if alts.is_empty() || alts.iter().any(|a| a.live && eval(&a.req, &an.support) == Support::Unconditional) {
            return;
        }
        let gi = groups.len();
        groups.push(Group { owner: an.id(owner).into(), routes: vec![] });
        for a in alts {
            let mut items = vec![];
            let mut nested = vec![];
            if a.live {
                // Each route is explored independently: an item may appear in several routes.
                let mut s = seen.clone();
                self.walk(owner, &a.req, &mut s, &mut items, &mut nested);
            }
            items.sort_by(|a, b| (!a.ready, &a.id).cmp(&(!b.ready, &b.id)));
            groups[gi].routes.push(Route { label: a.label.clone(), live: a.live, items, nested });
        }
    }

    fn walk(&mut self, owner: u32, r: &Req, seen: &mut BTreeSet<u32>, out: &mut Vec<Item>, groups: &mut Vec<Group>) {
        if self.budget == 0 || self.depth > WALK_DEPTH {
            self.budget = 0;
            return;
        }
        self.budget -= 1;
        self.depth += 1;
        self.step(owner, r, seen, out, groups);
        self.depth -= 1;
    }

    fn step(&mut self, owner: u32, r: &Req, seen: &mut BTreeSet<u32>, out: &mut Vec<Item>, groups: &mut Vec<Group>) {
        let an = self.an;
        match r {
            Req::All(v) => v.iter().for_each(|r| self.walk(owner, r, seen, out, groups)),
            Req::Any(v) => {
                if v.iter().any(|r| eval(r, &an.support) == Support::Unconditional) {
                    return;
                }
                let routes = v
                    .iter()
                    .enumerate()
                    .map(|(k, r)| {
                        let (mut items, mut nested) = (vec![], vec![]);
                        self.walk(owner, r, &mut seen.clone(), &mut items, &mut nested);
                        Route { label: format!("option {}", k + 1), live: true, items, nested }
                    })
                    .collect();
                groups.push(Group { owner: an.id(owner).into(), routes });
            }
            Req::Missing(id) => {
                if !out.iter().any(|i| i.id == *id) {
                    out.push(Item { id: id.clone(), missing: true, ready: false, standing: Standing::Unresolved });
                }
            }
            Req::Node(i) => {
                let u = *i as usize;
                if an.support[u] == Support::Unconditional || !seen.insert(*i) {
                    return;
                }
                let inf = &an.info[u];
                if an.standing[u] != Standing::Established {
                    let ready = needs(inf, &an.support) != Support::Unresolved && an.standing[u] != Standing::Invalid;
                    out.push(Item { id: an.ids[u].clone(), missing: false, ready, standing: an.standing[u] });
                }
                inf.mandatory.iter().for_each(|r| self.walk(*i, r, seen, out, groups));
                self.alternatives(*i, seen, groups);
            }
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Item {
    pub id: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
    /// All of its own prerequisites are resolved, so it can be worked on now.
    pub ready: bool,
    pub standing: Standing,
}

#[derive(Clone, Debug)]
pub struct RouteComparison {
    pub label: String,
    pub support: Support,
    pub required: Vec<String>,
    pub items: Vec<Item>,
    pub groups: Vec<Group>,
    pub truncated: bool,
}

fn required_nodes(req: &Req) -> BTreeSet<u32> {
    match req {
        Req::Node(id) => BTreeSet::from([*id]),
        Req::Missing(_) => BTreeSet::new(),
        Req::All(items) => items.iter().flat_map(required_nodes).collect(),
        Req::Any(items) => {
            let mut branches = items.iter().map(required_nodes);
            let mut common = branches.next().unwrap_or_default();
            for branch in branches {
                common.retain(|id| branch.contains(id));
            }
            common
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Route {
    pub label: String,
    /// False for failed or abandoned strategies.
    pub live: bool,
    pub items: Vec<Item>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub nested: Vec<Group>,
}
/// Alternatives for `owner`: completing the items of ONE live route is enough for this group.
#[derive(Clone, Debug, Serialize)]
pub struct Group {
    pub owner: String,
    pub routes: Vec<Route>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Frontier {
    pub target: String,
    pub target_support: Support,
    /// Unresolved records every recorded route needs.
    pub mandatory: Vec<Item>,
    pub groups: Vec<Group>,
    /// The search limit was hit; the lists are incomplete.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    pub caveat: &'static str,
}
impl Default for Frontier {
    fn default() -> Self {
        Frontier {
            target: String::new(),
            target_support: Support::Unresolved,
            mandatory: vec![],
            groups: vec![],
            truncated: false,
            caveat: "Lists recorded prerequisites only. Closing them does not prove the target unless a complete proof of the target from them is recorded.",
        }
    }
}

fn eval(r: &Req, s: &[Support]) -> Support {
    match r {
        Req::Node(i) => s[*i as usize],
        Req::Missing(_) => Support::Unresolved,
        Req::All(v) => v.iter().map(|r| eval(r, s)).min().unwrap_or(Support::Unconditional),
        Req::Any(v) => v.iter().map(|r| eval(r, s)).max().unwrap_or(Support::Unresolved),
    }
}

fn needs(inf: &Info, s: &[Support]) -> Support {
    let base = inf.mandatory.iter().map(|r| eval(r, s)).min().unwrap_or(Support::Unconditional);
    if inf.alternatives.is_empty() {
        return base;
    }
    let alt = inf.alternatives.iter().filter(|a| a.live).map(|a| eval(&a.req, s)).max().unwrap_or(Support::Unresolved);
    base.min(alt)
}

/// Least fixpoint, so members of a circular argument never support each other.
fn propagate(info: &[Info], standing: &[Standing], dependents: &[Vec<u32>]) -> Vec<Support> {
    let n = info.len();
    let mut s = vec![Support::Unresolved; n];
    let mut queued = vec![true; n];
    let mut q: VecDeque<u32> = (0..n as u32).collect();
    while let Some(u) = q.pop_front() {
        let i = u as usize;
        queued[i] = false;
        let new = match standing[i] {
            Standing::Established => needs(&info[i], &s),
            Standing::Conditional => needs(&info[i], &s).min(Support::Conditional),
            Standing::Assumed => Support::Conditional,
            Standing::Unresolved | Standing::Invalid => Support::Unresolved,
        };
        if new > s[i] {
            s[i] = new;
            for &d in &dependents[i] {
                if !std::mem::replace(&mut queued[d as usize], true) {
                    q.push_back(d);
                }
            }
        }
    }
    s
}

/// Components in reverse topological order of the dependency relation: prerequisites first.
fn scc(adj: &[Vec<u32>]) -> Vec<Vec<u32>> {
    let edges: usize = adj.iter().map(Vec::len).sum();
    let mut g: DiGraph<(), (), u32> = DiGraph::with_capacity(adj.len(), edges);
    adj.iter().for_each(|_| {
        g.add_node(());
    });
    for (i, v) in adj.iter().enumerate() {
        for &j in v {
            g.add_edge(NodeIndex::new(i), NodeIndex::new(j as usize), ());
        }
    }
    // Kosaraju is iterative in petgraph, so very long dependency chains cannot overflow the stack.
    petgraph::algo::kosaraju_scc(&g).into_iter().map(|c| c.into_iter().map(|n| n.index() as u32).collect()).collect()
}

fn cyclic(adj: &[Vec<u32>], sccs: Vec<Vec<u32>>) -> Vec<Vec<u32>> {
    let mut out: Vec<Vec<u32>> = sccs
        .into_iter()
        .filter(|c| c.len() > 1 || adj[c[0] as usize].contains(&c[0]))
        .map(|mut c| {
            c.sort_unstable();
            c
        })
        .collect();
    out.sort();
    out
}

/// Above this size exact transitive counts would need too much memory; direct counts are used.
const EXACT_DOWNSTREAM_LIMIT: usize = 40_000;

fn closure_stats(prereqs: &[Vec<u32>], dependents: &[Vec<u32>], sccs: &[Vec<u32>]) -> (Vec<u32>, Vec<u32>) {
    let n = prereqs.len();
    let mut comp = vec![0u32; n];
    for (c, m) in sccs.iter().enumerate() {
        m.iter().for_each(|&i| comp[i as usize] = c as u32);
    }
    let mut clayer = vec![0u32; sccs.len()];
    for (c, m) in sccs.iter().enumerate() {
        let l = m
            .iter()
            .flat_map(|&i| &prereqs[i as usize])
            .filter(|&&p| comp[p as usize] != c as u32)
            .map(|&p| clayer[comp[p as usize] as usize] + 1)
            .max();
        clayer[c] = l.unwrap_or(0);
    }
    let layer = comp.iter().map(|&c| clayer[c as usize]).collect();
    if n > EXACT_DOWNSTREAM_LIMIT {
        return (layer, dependents.iter().map(|d| d.len() as u32).collect());
    }
    // One bitset per component, filled from dependents back to prerequisites.
    let words = n.div_ceil(64);
    let mut bits = vec![0u64; words * sccs.len()];
    let mut down = vec![0u32; n];
    for c in (0..sccs.len()).rev() {
        let mut acc = vec![0u64; words];
        for &i in &sccs[c] {
            acc[i as usize / 64] |= 1 << (i % 64);
            for &d in &dependents[i as usize] {
                let dc = comp[d as usize] as usize;
                if dc != c {
                    acc.iter_mut().zip(&bits[dc * words..(dc + 1) * words]).for_each(|(a, b)| *a |= b);
                }
            }
        }
        let count: u32 = acc.iter().map(|w| w.count_ones()).sum();
        sccs[c].iter().for_each(|&i| down[i as usize] = count - 1);
        bits[c * words..(c + 1) * words].copy_from_slice(&acc);
    }
    (layer, down)
}
