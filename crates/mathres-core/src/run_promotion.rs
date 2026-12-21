use crate::runs::{Event, Run};
use crate::{Experiment, Failure, JournalEntry, MathStatus, Node, NodeType, Record, Task};
use serde_json::{Map, Value};

#[derive(Clone, Copy)]
pub enum Destination {
    Journal,
    Task,
    Lemma,
    FailedApproach,
    Experiment,
}

impl Destination {
    pub const ALL: [Self; 5] = [Self::Journal, Self::Task, Self::Lemma, Self::FailedApproach, Self::Experiment];

    pub fn label(self) -> &'static str {
        match self {
            Self::Journal => "Journal note",
            Self::Task => "Task",
            Self::Lemma => "Open lemma",
            Self::FailedApproach => "Failed approach",
            Self::Experiment => "Experiment",
        }
    }
}

pub fn origin(record: &Record) -> Option<(&str, &str)> {
    let extra = record.extra();
    Some((extra.get("x_run_id")?.as_str()?, extra.get("x_run_event")?.as_str()?))
}

pub fn record(run: &Run, event: &Event, destination: Destination, node_target: Option<&str>) -> Record {
    let extra = || {
        Map::<String, Value>::from_iter([
            ("x_run_id".into(), Value::String(run.id.clone())),
            ("x_run_event".into(), Value::String(event.id.clone())),
        ])
    };
    let id = |prefix| format!("{prefix}-{}", event.id);
    let title = || event.title.clone();
    let info = || event.detail.clone();
    let actor = || event.actor.clone().unwrap_or_default();
    let related = || event.record.iter().cloned().collect::<Vec<_>>();
    match destination {
        Destination::Journal => Record::Journal(JournalEntry {
            id: id("note"),
            title: title(),
            body: info(),
            at: event.at.clone(),
            records: related(),
            author: actor(),
            extra: extra(),
            ..Default::default()
        }),
        Destination::Task => Record::Task(Task {
            id: id("task"),
            title: title(),
            description: info(),
            records: related(),
            created: crate::fsx::now(),
            extra: extra(),
            ..Default::default()
        }),
        Destination::Lemma => Record::Node(Node {
            id: id("lem"),
            kind: NodeType::Lemma,
            title: title(),
            statement: info(),
            author: actor(),
            created: crate::fsx::now(),
            extra: extra(),
            ..Default::default()
        }),
        Destination::FailedApproach => Record::Node(Node {
            id: id("strat"),
            kind: NodeType::ProofStrategy,
            title: title(),
            math_status: MathStatus::FailedApproach,
            failure: Some(Failure {
                target: node_target.unwrap_or_default().into(),
                point_of_failure: info(),
                ..Default::default()
            }),
            author: actor(),
            created: crate::fsx::now(),
            extra: extra(),
            ..Default::default()
        }),
        Destination::Experiment => Record::Experiment(Experiment {
            id: id("exp"),
            title: title(),
            objective: info(),
            author: actor(),
            records: related(),
            created: crate::fsx::now(),
            extra: extra(),
            ..Default::default()
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{runs, Project};

    #[test]
    fn promoted_records_round_trip_with_their_origin() {
        let directory = tempfile::tempdir().unwrap();
        let (project, _) = Project::init(directory.path(), "Research", "").unwrap();
        let run = runs::start(&project, "Study", "").unwrap();
        let event = runs::log(
            &project,
            &run.id,
            "A new estimate",
            "Uniformity is unresolved",
            None,
            Some("Researcher"),
            Some("conj-target"),
        )
        .unwrap();
        for destination in Destination::ALL {
            let record = record(&run, &event, destination, Some("conj-target"));
            let parsed = Record::parse(record.kind(), &record.to_json()).unwrap();
            assert_eq!(origin(&parsed), Some((run.id.as_str(), event.id.as_str())));
            if let Record::Node(node) = parsed {
                if let Some(failure) = node.failure {
                    assert_eq!(failure.target, "conj-target");
                    assert_eq!(node.math_status, MathStatus::FailedApproach);
                } else {
                    assert_eq!(node.math_status, MathStatus::Open);
                    assert!(node.depends_on.is_empty());
                }
            }
        }
    }
}
