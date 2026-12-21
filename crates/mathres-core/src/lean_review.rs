//! Versions for human reviews of correspondence between informal and Lean statements.
use crate::{fsx, Correspondence, Evidence, Index, LeanDecl, Node};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const KEY: &str = "x_lean_reviews";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub at: String,
    pub informal: String,
    pub formal: String,
    pub decision: Correspondence,
    pub note: String,
}

fn key(link: &LeanDecl) -> String {
    format!("{}\n{}", link.decl, link.file)
}

fn reviews(node: &Node) -> BTreeMap<String, Review> {
    node.extra.get(KEY).and_then(|value| serde_json::from_value(value.clone()).ok()).unwrap_or_default()
}

pub fn get(node: &Node, link: &LeanDecl) -> Option<Review> {
    reviews(node).remove(&key(link))
}

fn informal(node: &Node) -> String {
    fsx::hash(serde_json::json!([node.statement, node.hypotheses, node.conclusions]).to_string().as_bytes())
}

fn formal(evidence: &Evidence) -> String {
    fsx::hash(
        serde_json::json!([
            evidence.declaration,
            evidence.formal_statement,
            evidence.source_file,
            evidence.toolchain,
            evidence.lean_version,
            evidence.fingerprint
        ])
        .to_string()
        .as_bytes(),
    )
}

pub fn current_evidence<'a>(index: &'a Index, link: &LeanDecl) -> Option<&'a Evidence> {
    let (evidence, _) = index.evidence(&link.decl).into_iter().find(|(evidence, attested)| {
        *attested && (link.file.is_empty() || link.file.replace('\\', "/") == evidence.source_file)
    })?;
    (!evidence.formal_statement.trim().is_empty()
        && !evidence.fingerprint.is_empty()
        && index.stale_files(evidence).is_empty())
    .then_some(evidence)
}

impl Review {
    pub fn capture(node: &Node, evidence: &Evidence, decision: Correspondence, note: String) -> Self {
        Self { at: fsx::now(), informal: informal(node), formal: formal(evidence), decision, note }
    }

    pub fn matches(&self, node: &Node, evidence: Option<&Evidence>) -> bool {
        self.informal == informal(node) && evidence.is_some_and(|evidence| self.formal == formal(evidence))
    }

    pub fn save(self, node: &mut Node, link: &LeanDecl) {
        let mut stored = reviews(node);
        stored.insert(key(link), self);
        node.extra.insert(KEY.into(), serde_json::json!(stored));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correspondence_review_is_bound_to_both_versions() {
        let mut node = Node { statement: "Every input is positive.".into(), ..Default::default() };
        let link = LeanDecl { decl: "positive".into(), ..Default::default() };
        let mut evidence =
            Evidence {
                declaration: "positive".into(), formal_statement: "∀ x, 0 < f x".into(), ..Default::default()
            };
        let review = Review::capture(&node, &evidence, Correspondence::Disputed, "Input hypothesis is missing.".into());
        review.clone().save(&mut node, &link);
        assert_eq!(get(&node, &link), Some(review.clone()));
        assert!(review.matches(&node, Some(&evidence)));
        evidence.finished = "later rerun".into();
        assert!(review.matches(&node, Some(&evidence)));
        evidence.fingerprint.insert("Main.lean".into(), "different".into());
        assert!(!review.matches(&node, Some(&evidence)));
        let newer = Review::capture(&node, &evidence, Correspondence::Faithful, String::new());
        node.hypotheses.push("Input is real.".into());
        assert!(!newer.matches(&node, Some(&evidence)));
    }
}
