use crate::fsx::{self, Error, Expect, Result};
use crate::graph::{Analysis, Standing, Support};
use crate::{Index, Project};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::io::ErrorKind;

const PATH: &str = ".mathres/cache/unlocks-baseline.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Route {
    pub target: String,
    pub name: String,
    pub support: Support,
    pub dependencies: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Baseline {
    pub at: String,
    pub support: BTreeMap<String, Support>,
    pub routes: BTreeMap<String, Route>,
}

#[derive(Serialize)]
pub struct Change {
    pub route: Route,
    pub before: Option<Support>,
    pub after: Option<Support>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub improved_prerequisites: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub impact_path: Vec<String>,
}

#[derive(Serialize)]
pub struct Parked {
    pub run_id: String,
    pub run_title: String,
    pub event_id: String,
    pub title: String,
    pub detail: String,
    pub blocker: String,
}

#[derive(Serialize)]
pub struct PossibleApplication {
    pub result: String,
    pub target: String,
    pub status: String,
    pub rationale: String,
}

#[derive(Serialize)]
pub struct EstablishedResult {
    pub id: String,
    pub title: String,
    pub newly_established: bool,
    pub dependent_records: Vec<String>,
    pub recorded_connections: Vec<crate::Edge>,
    pub suggested_connections: Vec<crate::search::RelatedHit>,
}

#[derive(Serialize)]
pub struct Report {
    pub at: String,
    pub baseline_at: Option<String>,
    pub subject: Option<String>,
    pub ready: Vec<Change>,
    pub weakened: Vec<Change>,
    pub parked: Vec<Parked>,
    pub possible_applications: Vec<PossibleApplication>,
    pub related_records: Vec<crate::Edge>,
    pub established_results: Vec<EstablishedResult>,
    pub prerequisites: Option<crate::graph::Frontier>,
    pub warnings: Vec<String>,
}

pub fn report(
    project: &Project,
    index: &Index,
    analysis: &Analysis,
    current: &Baseline,
    earlier: Option<&Baseline>,
    subject: Option<&str>,
) -> Result<Report> {
    if let Some(id) = subject {
        if analysis.idx(id).is_none() {
            return Err(Error::Invalid(format!("{id} is not a mathematical record.")));
        }
    }
    let scope = subject.map(|id| analysis.reach(id, false, usize::MAX));
    let relevant = |id: &str| {
        subject == Some(id)
            || scope
                .as_ref()
                .is_none_or(|nodes| analysis.idx(id).is_some_and(|index| nodes.contains_key(&(index as u32))))
    };
    let old_support = |id: &str| earlier.and_then(|base| base.support.get(id)).copied().unwrap_or(Support::Unresolved);
    let ready = current
        .routes
        .iter()
        .filter_map(|(key, route)| {
            let before = earlier.and_then(|base| base.routes.get(key)).map(|route| route.support);
            if !relevant(&route.target)
                || route.support <= before.unwrap_or(Support::Unresolved)
                || current.support.get(&route.target) == Some(&Support::Unconditional)
            {
                return None;
            }
            let improved_prerequisites = if earlier.is_some() {
                route
                    .dependencies
                    .iter()
                    .filter(|id| current.support.get(*id).copied().unwrap_or(Support::Unresolved) > old_support(id))
                    .cloned()
                    .collect()
            } else {
                vec![]
            };
            Some(Change {
                route: route.clone(),
                before,
                after: Some(route.support),
                improved_prerequisites,
                impact_path: vec![],
            })
        })
        .collect();
    let weakened = earlier
        .into_iter()
        .flat_map(|base| {
            base.routes.iter().filter_map(|(key, route)| {
                let after = current.routes.get(key).map(|route| route.support);
                if !relevant(&route.target) || after.unwrap_or(Support::Unresolved) >= route.support {
                    return None;
                }
                Some(Change {
                    route: route.clone(),
                    before: Some(route.support),
                    after,
                    improved_prerequisites: vec![],
                    impact_path: base.impact_path(route, current),
                })
            })
        })
        .collect();
    let (runs, warnings) = crate::runs::list(project)?;
    let mut parked = Vec::new();
    for run in runs {
        for event in run.events {
            let Some(blocker) = event.blocked_by else { continue };
            if relevant(&blocker)
                && current.support.get(&blocker) == Some(&Support::Unconditional)
                && old_support(&blocker) != Support::Unconditional
            {
                parked.push(Parked {
                    run_id: run.id.clone(),
                    run_title: run.title.clone(),
                    event_id: event.id,
                    title: event.title,
                    detail: event.detail,
                    blocker,
                });
            }
        }
    }
    let possible_applications = index
        .edges()
        .filter_map(|edge| {
            let status = crate::application::status(edge)?;
            if status == "adopted" || !(relevant(&edge.to) || relevant(&edge.from)) {
                return None;
            }
            Some(PossibleApplication {
                result: edge.to.clone(),
                target: edge.from.clone(),
                status: status.into(),
                rationale: edge.note.clone(),
            })
        })
        .collect();
    let related_records = subject
        .into_iter()
        .flat_map(|id| index.edges_of(id))
        .filter(|edge| !edge.kind.is_logical() && crate::application::status(edge).is_none())
        .cloned()
        .collect();
    let mut established: Vec<_> = index
        .nodes()
        .filter(|node| {
            current.support.get(&node.id) == Some(&Support::Unconditional)
                && (subject == Some(node.id.as_str())
                    || earlier.is_some() && relevant(&node.id) && old_support(&node.id) != Support::Unconditional
                    || subject.is_none() && earlier.is_none() && node.math_status == crate::MathStatus::Proved)
        })
        .collect();
    established
        .sort_by_key(|node| (std::cmp::Reverse(index.entry(&node.id).map(|entry| entry.modified_at())), &node.id));
    if subject.is_none() && earlier.is_none() {
        established.truncate(10);
    }
    let established_results = established
        .into_iter()
        .enumerate()
        .map(|(position, node)| {
            let mut downstream: Vec<_> = analysis.reach(&node.id, false, usize::MAX).into_iter().collect();
            downstream.sort_by_key(|&(id, distance)| (distance, id));
            let recorded_connections: Vec<_> =
                index.edges_of(&node.id).filter(|edge| !edge.kind.is_logical()).cloned().collect();
            let query = format!("{} {}", node.title, node.statement);
            let suggested_connections = if position < 12 {
                crate::search::related_records(project, index, &query, 30)
                    .into_iter()
                    .filter(|hit| {
                        hit.terms.len() >= 2
                            && hit.record.as_ref().is_some_and(|id| {
                                id != &node.id
                                    && !recorded_connections.iter().any(|edge| &edge.from == id || &edge.to == id)
                                    && !downstream.iter().any(|(downstream, _)| analysis.id(*downstream) == id)
                            })
                    })
                    .take(5)
                    .collect()
            } else {
                vec![]
            };
            EstablishedResult {
                id: node.id.clone(),
                title: node.title.clone(),
                newly_established: earlier.is_some() && old_support(&node.id) != Support::Unconditional,
                dependent_records: downstream.into_iter().map(|(id, _)| analysis.id(id).into()).collect(),
                recorded_connections,
                suggested_connections,
            }
        })
        .collect();
    Ok(Report {
        at: current.at.clone(),
        baseline_at: earlier.map(|base| base.at.clone()),
        subject: subject.map(str::to_owned),
        ready,
        weakened,
        parked,
        possible_applications,
        related_records,
        established_results,
        prerequisites: subject.and_then(|id| analysis.frontier(id)),
        warnings,
    })
}

impl Baseline {
    /// Return one recorded dependency path ending at a weakened prerequisite.
    pub fn impact_path(&self, route: &Route, current: &Self) -> Vec<String> {
        let mut outgoing: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for row in self.routes.values() {
            outgoing.entry(&row.target).or_default().extend(row.dependencies.iter().map(String::as_str));
        }
        let weakened = |id: &str| {
            let before = self.support.get(id).copied().unwrap_or(Support::Unresolved);
            current.support.get(id).copied().unwrap_or(Support::Unresolved) < before
        };
        let target = route.target.as_str();
        let mut parent = BTreeMap::from([(target, target)]);
        let mut queue = VecDeque::new();
        for id in route.dependencies.iter().map(String::as_str).filter(|id| weakened(id)) {
            if let std::collections::btree_map::Entry::Vacant(entry) = parent.entry(id) {
                entry.insert(target);
                queue.push_back(id);
            }
        }
        let mut last = None;
        while let Some(id) = queue.pop_front() {
            last = Some(id);
            let mut found = false;
            for &next in outgoing.get(id).into_iter().flatten().filter(|&&id| weakened(id)) {
                if let std::collections::btree_map::Entry::Vacant(entry) = parent.entry(next) {
                    entry.insert(id);
                    queue.push_back(next);
                    found = true;
                }
            }
            if !found {
                break;
            }
        }
        let Some(mut end) = last else { return vec![] };
        let mut path = vec![end.to_owned()];
        while end != target {
            end = parent[end];
            path.push(end.into());
        }
        path.reverse();
        path
    }

    pub fn load(project: &Project) -> Result<Option<Self>> {
        Self::load_at(project, PATH)
    }

    pub fn for_run(project: &Project, id: &str) -> Result<Option<Self>> {
        Self::load_at(project, &Self::run_path(id)?)
    }

    fn run_path(id: &str) -> Result<String> {
        crate::ids::check(id).map_err(Error::Invalid)?;
        Ok(format!(".mathres/runs/baselines/{id}.json"))
    }

    fn load_at(project: &Project, relative: &str) -> Result<Option<Self>> {
        let path = fsx::resolve(&project.root, relative)?;
        let text = match fsx::read_text(&path, 32 * 1024 * 1024) {
            Ok(text) => text,
            Err(Error::Io(_, error)) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        serde_json::from_str(&text).map(Some).map_err(|error| Error::Invalid(error.to_string()))
    }

    pub fn save(&self, project: &Project) -> Result<()> {
        self.write(project, PATH, &Expect::Any)
    }

    pub(crate) fn save_for_run(&self, project: &Project, id: &str) -> Result<()> {
        self.write(project, &Self::run_path(id)?, &Expect::New)
    }

    fn write(&self, project: &Project, relative: &str, expect: &Expect) -> Result<()> {
        let path = fsx::resolve(&project.root, relative)?;
        let bytes = serde_json::to_vec(self).map_err(|error| Error::Invalid(error.to_string()))?;
        if bytes.len() > 32 * 1024 * 1024 {
            return Err(Error::Invalid("The unlock checkpoint exceeds the supported size.".into()));
        }
        fsx::atomic_write(&path, &bytes, expect, None)?;
        Ok(())
    }

    pub fn capture(analysis: &Analysis) -> Self {
        let mut baseline = Self { at: fsx::now(), ..Self::default() };
        for (i, id) in analysis.ids.iter().enumerate() {
            baseline.support.insert(id.clone(), analysis.support[i]);
            if analysis.standing[i] == Standing::Invalid {
                continue;
            }
            let mut repeated = BTreeMap::new();
            for (name, support, dependencies) in analysis.route_support(i) {
                let name = name.unwrap_or("Recorded prerequisites");
                let ordinal = repeated.entry(name).or_insert(0);
                *ordinal += 1;
                let key = format!("{id}\n{name}\n{ordinal}");
                baseline.routes.insert(key, Route { target: id.clone(), name: name.into(), support, dependencies });
            }
        }
        baseline
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Expect, Index, MathStatus, Node, NodeType, Record};

    #[test]
    fn proving_one_alternative_unlocks_that_route_only() {
        let dir = tempfile::tempdir().unwrap();
        let (project, _) = Project::init(dir.path(), "P", "").unwrap();
        let nodes = [
            serde_json::json!({"id":"lem-a","type":"lemma","title":"A"}),
            serde_json::json!({"id":"lem-b","type":"lemma","title":"B"}),
            serde_json::json!({"id":"conj-goal","type":"conjecture","title":"Goal","strategies":[
                {"id":"a","title":"Via A","requires":["lem-a"]},
                {"id":"b","title":"Via B","requires":["lem-b"]}
            ]}),
        ];
        for node in nodes {
            let node: Node = serde_json::from_value(node).unwrap();
            project.save_record(&Record::Node(node), None, &Expect::New).unwrap();
        }
        let ix = Index::load(&project);
        let analysis = Analysis::build(&ix);
        let original = Baseline::capture(&analysis);
        let run = crate::runs::start(&project, "Try A", "").unwrap();
        assert_eq!(original.support["lem-a"], Support::Unresolved);
        let [left, right] = analysis.compare_routes("conj-goal", 0, 1).unwrap();
        assert_eq!(left.items.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), ["lem-a"]);
        assert_eq!(right.items.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), ["lem-b"]);
        let hypothetical = Baseline::capture(&analysis.assuming_established("lem-a").unwrap());
        let via_a = hypothetical.routes.values().find(|r| r.name == "Via A").unwrap();
        let via_b = hypothetical.routes.values().find(|r| r.name == "Via B").unwrap();
        assert_eq!(via_a.support, Support::Unconditional);
        assert_eq!(via_a.dependencies, ["lem-a"]);
        assert_eq!(via_b.support, Support::Unresolved);
        let saved = Baseline::for_run(&project, &run.id).unwrap().unwrap();
        assert_eq!(saved.support["lem-a"], Support::Unresolved);
        assert_eq!(hypothetical.impact_path(via_a, &saved), ["conj-goal", "lem-a"]);
        assert_eq!(ix.node("lem-a").unwrap().math_status, MathStatus::Open);
        assert_eq!(ix.node("lem-a").unwrap().kind, NodeType::Lemma);
    }
}
