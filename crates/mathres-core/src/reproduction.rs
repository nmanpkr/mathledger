use crate::{Index, Record};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::io::{self, Write};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recipe {
    pub command: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub argv: Vec<String>,
    pub directory: String,
    pub expected: String,
    pub inputs: Vec<String>,
}

const KEY: &str = "x_reproduction";

pub fn recipe(extra: &Map<String, Value>) -> Recipe {
    extra.get(KEY).and_then(|value| serde_json::from_value(value.clone()).ok()).unwrap_or_default()
}

pub fn set_recipe(extra: &mut Map<String, Value>, recipe: &Recipe) {
    if recipe == &Recipe::default() {
        extra.remove(KEY);
    } else {
        extra.insert(KEY.into(), serde_json::json!(recipe));
    }
}

pub fn write_bundle_notes(out: &mut impl Write, index: &Index, lean_enabled: bool) -> io::Result<()> {
    writeln!(out, "\n## Reproducing results\n")?;
    let mut any = false;
    for record in index.records() {
        let (title, recipe, experiment, lean) = match record.as_ref() {
            Record::Experiment(experiment) => (&experiment.title, recipe(&experiment.extra), Some(experiment), false),
            Record::Node(node) => (&node.title, recipe(&node.extra), None, lean_enabled && !node.lean.is_empty()),
            _ => continue,
        };
        if recipe == Recipe::default() && experiment.is_none() && !lean {
            continue;
        }
        any = true;
        writeln!(out, "### {} ({})\n", title.replace(['\r', '\n'], " "), record.id())?;
        if !recipe.command.trim().is_empty() {
            writeln!(out, "Command:\n")?;
            for line in recipe.command.lines() {
                writeln!(out, "    {line}")?;
            }
            writeln!(out)?;
        }
        if !recipe.argv.is_empty() {
            writeln!(out, "Replay executable and arguments (JSON array):\n\n    {}\n", serde_json::json!(recipe.argv))?;
        }
        if !recipe.directory.trim().is_empty() {
            writeln!(out, "Working directory: {}\n", recipe.directory)?;
        }
        if !recipe.expected.trim().is_empty() {
            writeln!(out, "Expected output:\n\n{}\n", recipe.expected)?;
        }
        list(out, "Inputs", &recipe.inputs)?;
        if let Some(experiment) = experiment {
            if !experiment.reproduce.trim().is_empty() {
                writeln!(out, "{}\n", experiment.reproduce)?;
            }
            if !experiment.language.is_empty() {
                writeln!(out, "Language: {}\n", experiment.language)?;
            }
            for (heading, value) in [
                ("Parameters", serde_json::json!(&experiment.parameters)),
                ("Seeds", serde_json::json!(&experiment.seeds)),
                ("Environment", serde_json::json!(&experiment.environment)),
            ] {
                if value.as_object().is_some_and(|object| !object.is_empty())
                    || value.as_array().is_some_and(|items| !items.is_empty())
                {
                    writeln!(out, "{heading}:\n")?;
                    for line in serde_json::to_string_pretty(&value).unwrap_or_default().lines() {
                        writeln!(out, "    {line}")?;
                    }
                    writeln!(out)?;
                }
            }
            list(out, "Source files", &experiment.sources)?;
            list(out, "Recorded outputs", &experiment.outputs)?;
        }
        if lean {
            writeln!(out, "Preview the Lean verification plan:\n\n    mathres verify {}\n\nAfter reviewing the plan, run:\n\n    mathres verify {} --yes\n", record.id(), record.id())?;
        }
    }
    if !any {
        writeln!(out, "No reproduction steps are recorded for the included results.")?;
    }
    Ok(())
}

fn list(out: &mut impl Write, heading: &str, entries: &[String]) -> io::Result<()> {
    if !entries.is_empty() {
        writeln!(out, "{heading}:\n")?;
        for entry in entries {
            writeln!(out, "- {}", entry.replace(['\r', '\n'], " "))?;
        }
        writeln!(out)?;
    }
    Ok(())
}
