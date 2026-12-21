use crate::{Node, NodeType};
use serde::{Deserialize, Serialize};

const KEY: &str = "x_counterexample";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Candidate {
    pub targets: Vec<String>,
    pub specimen: String,
    pub hypotheses_satisfied: String,
    pub calculation: String,
}

pub fn get(node: &Node) -> Candidate {
    if node.kind == NodeType::Counterexample {
        node.extra.get(KEY).and_then(|value| serde_json::from_value(value.clone()).ok()).unwrap_or_default()
    } else {
        Candidate::default()
    }
}

pub fn set(node: &mut Node, candidate: &Candidate) {
    if candidate == &Candidate::default() {
        node.extra.remove(KEY);
    } else {
        node.extra.insert(KEY.into(), serde_json::json!(candidate));
    }
}
