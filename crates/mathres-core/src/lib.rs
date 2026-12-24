//! Project model, storage, analysis and verification for MathLedger.
//!
//! This crate has no UI dependency, performs no network access, and never invokes an LLM.

pub mod agent_tasks;
pub mod application;
pub mod big_file;
pub mod bundle;
pub mod bundle_review;
mod bundle_zip;
pub mod context;
pub mod counterexample;
pub mod documents;
pub mod fsx;
pub mod git;
pub mod graph;
pub mod ids;
pub mod index;
pub mod insight;
pub mod lean;
pub mod lean_review;
pub mod literature;
pub mod model;
pub mod notation;
pub mod passage;
pub mod project;
pub mod reproduction;
pub mod replay;
pub mod run_promotion;
pub mod runs;
pub mod schema;
pub mod search;
pub mod snapshot;
pub mod sync;
pub mod unlocks;
pub mod validate;
pub mod verify;

pub use fsx::{Error, Expect, Result};
pub use graph::Analysis;
pub use index::Index;
pub use model::*;
pub use project::Project;

/// Full protocol document, written to `.mathres/AGENT_PROTOCOL.md` by `init`.
pub const AGENT_PROTOCOL: &str = include_str!("../assets/AGENT_PROTOCOL.md");
/// Short section for AGENTS.md.
pub const AGENTS_SNIPPET: &str = include_str!("../assets/AGENTS_SNIPPET.md");
