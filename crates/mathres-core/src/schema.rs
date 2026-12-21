//! JSON Schema export, generated from the Rust types so documentation cannot drift.

use crate::model::*;
use serde_json::{json, Value};

pub fn for_kind(kind: RecordKind) -> Value {
    let s = match kind {
        RecordKind::Node => schemars::schema_for!(Node),
        RecordKind::Edge => schemars::schema_for!(Edge),
        RecordKind::Task => schemars::schema_for!(Task),
        RecordKind::Experiment => schemars::schema_for!(Experiment),
        RecordKind::Reference => schemars::schema_for!(Reference),
        RecordKind::Journal => schemars::schema_for!(JournalEntry),
        RecordKind::Evidence => schemars::schema_for!(Evidence),
    };
    let mut v = serde_json::to_value(s).unwrap_or_default();
    v["required"] = json!(kind.required());
    v
}

/// (file name, schema) for every documented format.
pub fn all() -> Vec<(String, Value)> {
    let mut v: Vec<_> =
        RecordKind::ALL.iter().map(|k| (format!("{}.schema.json", k.key()), for_kind(*k))).collect();
    let manifest = serde_json::to_value(schemars::schema_for!(Manifest)).unwrap_or_default();
    v.push(("manifest.schema.json".into(), manifest));
    v
}
