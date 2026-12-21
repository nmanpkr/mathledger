use crate::{Edge, EdgeKind, Error, Result};

const FIELD: &str = "x_possible_application";

pub fn status(edge: &Edge) -> Option<&str> {
    edge.extra.get(FIELD)?.as_str()
}

/// Edges read as "target may use result" so adoption keeps the same endpoints.
pub fn propose(id: String, result: &str, target: &str, rationale: &str) -> Result<Edge> {
    crate::ids::check(result).map_err(Error::Invalid)?;
    crate::ids::check(target).map_err(Error::Invalid)?;
    if result == target || rationale.trim().is_empty() {
        return Err(Error::Invalid("Choose two different results and enter a rationale.".into()));
    }
    let mut edge = Edge {
        id,
        from: target.into(),
        to: result.into(),
        kind: EdgeKind::RelatedTo,
        note: rationale.trim().into(),
        created: crate::fsx::now(),
        ..Default::default()
    };
    edge.extra.insert(FIELD.into(), serde_json::json!("proposed"));
    Ok(edge)
}

pub fn review(edge: &Edge, adopt: bool) -> Result<Edge> {
    if !matches!(status(edge), Some("proposed" | "explored")) || edge.kind != EdgeKind::RelatedTo {
        return Err(Error::Invalid("This connection has already been adopted or is not a proposal.".into()));
    }
    let mut reviewed = edge.clone();
    if adopt {
        reviewed.kind = EdgeKind::DependsOn;
    }
    reviewed.extra.insert(FIELD.into(), serde_json::json!(if adopt { "adopted" } else { "explored" }));
    reviewed.modified = crate::fsx::now();
    Ok(reviewed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_adoption_changes_proof_dependencies() {
        let proposed = propose("edge-proposal".into(), "lem-result", "conj-target", "Same uniform bound").unwrap();
        assert!(!proposed.kind.is_logical());
        let explored = review(&proposed, false).unwrap();
        assert!(!explored.kind.is_logical());
        let adopted = review(&explored, true).unwrap();
        assert!(adopted.kind.is_logical());
        assert_eq!((adopted.from.as_str(), adopted.to.as_str()), ("conj-target", "lem-result"));
    }
}
