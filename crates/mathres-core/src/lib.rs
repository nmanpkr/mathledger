//! Project model, storage, analysis and verification for MathResearch Studio.
//!
//! This crate has no UI dependency, performs no network access, and never invokes an LLM.

pub mod context;
pub mod fsx;
pub mod git;
pub mod graph;
pub mod ids;
pub mod index;
pub mod insight;
pub mod lean;
pub mod model;
pub mod project;
pub mod schema;
pub mod search;
pub mod snapshot;
pub mod sync;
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
