//! Durable source anchors for research tasks.

use crate::{fsx, Project, Task};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Passage {
    pub path: String,
    pub line: usize,
    pub excerpt: String,
}

impl Passage {
    const KEY: &str = "x_proof_gap";

    pub fn from_task(task: &Task) -> Option<Self> {
        serde_json::from_value(task.extra.get(Self::KEY)?.clone()).ok()
    }

    pub fn attach(&self, task: &mut Task) {
        task.extra.insert(Self::KEY.into(), serde_json::json!(self));
    }

    pub fn locate(&self, project: &Project) -> fsx::Result<usize> {
        let path = fsx::resolve(&project.root, &self.path)?;
        let text = fsx::read_text(&path, fsx::MAX_TEXT_BYTES)?;
        let line_at = |at: usize| text[..at].bytes().filter(|byte| *byte == b'\n').count() + 1;
        let exact = (!self.excerpt.is_empty())
            .then(|| {
                text.match_indices(&self.excerpt).map(|(at, _)| line_at(at)).min_by_key(|line| line.abs_diff(self.line))
            })
            .flatten();
        Ok(exact.unwrap_or_else(|| self.line.clamp(1, text.lines().count().max(1))))
    }
}
