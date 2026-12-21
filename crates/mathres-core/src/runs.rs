//! Research run history shared by the desktop app and CLI.

use crate::fsx::{self, io, Error, Expect, Result, MAX_RECORD_BYTES};
use crate::{ids, Project};
use chrono::{DateTime, Local, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_at: Option<String>,
    #[serde(default)]
    pub events: Vec<Event>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrap_up: Option<WrapUp>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WrapUp {
    pub outcome: String,
    pub open: String,
    pub next: String,
}

impl WrapUp {
    pub fn is_empty(&self) -> bool {
        [&self.outcome, &self.open, &self.next].into_iter().all(|text| text.trim().is_empty())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub at: String,
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_by: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_records: Vec<String>,
}

#[derive(Serialize)]
pub struct Activity<'a> {
    pub at: &'a str,
    pub run_id: &'a str,
    pub run_title: &'a str,
    pub title: &'a str,
    pub event: Option<&'a Event>,
}

fn timestamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub fn today() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

pub fn check_date(date: &str) -> Result<()> {
    if chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok_and(|day| day.format("%Y-%m-%d").to_string() == date) {
        Ok(())
    } else {
        Err(Error::Invalid("Use a calendar date in YYYY-MM-DD format.".into()))
    }
}

pub fn local_date(at: &str) -> String {
    DateTime::parse_from_rfc3339(at)
        .map(|at| at.with_timezone(&Local).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| "Unknown date".into())
}

pub fn local_time(at: &str) -> String {
    DateTime::parse_from_rfc3339(at)
        .map(|at| at.with_timezone(&Local).format("%H:%M:%S").to_string())
        .unwrap_or_else(|_| at.into())
}

pub fn contains_observation(run: &Run, at: &str) -> bool {
    let second = |text: &str| DateTime::parse_from_rfc3339(text).ok().map(|at| at.timestamp());
    let (Some(at), Some(start)) = (second(at), second(&run.started_at)) else { return false };
    at >= start && run.stopped_at.as_deref().and_then(second).is_none_or(|end| at <= end)
}

pub fn activity(runs: &[Run]) -> Vec<Activity<'_>> {
    let mut rows = Vec::new();
    for run in runs {
        let row = |at, title, event| Activity { at, run_id: &run.id, run_title: &run.title, title, event };
        rows.push(row(&run.started_at, "Run started", None));
        rows.extend(run.events.iter().map(|event| row(&event.at, &event.title, Some(event))));
        if let Some(at) = &run.stopped_at {
            rows.push(row(at, "Run stopped", None));
        }
    }
    rows.sort_by(|a, b| a.at.cmp(b.at));
    rows.reverse();
    rows
}

fn title(value: &str) -> Result<String> {
    let text = value.trim();
    if text.is_empty() || text.contains(['\n', '\r']) {
        return Err(Error::Invalid("Enter a nonempty, single-line title.".into()));
    }
    Ok(text.into())
}

fn path(project: &Project, id: &str) -> Result<std::path::PathBuf> {
    ids::check(id).map_err(Error::Invalid)?;
    fsx::resolve(&project.root, &format!(".mathres/runs/{id}.json"))
}

fn read(project: &Project, id: &str) -> Result<(Run, String)> {
    let path = path(project, id)?;
    let text = fsx::read_text(&path, MAX_RECORD_BYTES)?;
    let run: Run = serde_json::from_str(&text).map_err(|e| Error::Invalid(format!("{}: {e}", path.display())))?;
    if run.id != id {
        return Err(Error::Invalid(format!("{}: run ID must match the file name", path.display())));
    }
    Ok((run, fsx::hash(text.as_bytes())))
}

pub fn get(project: &Project, id: &str) -> Result<Run> {
    read(project, id).map(|(run, _)| run)
}

/// Return readable runs and report individual files that could not be loaded.
pub fn list(project: &Project) -> Result<(Vec<Run>, Vec<String>)> {
    let dir = fsx::resolve(&project.root, ".mathres/runs")?;
    let files = match fs::read_dir(&dir) {
        Ok(files) => files,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((vec![], vec![])),
        Err(e) => return Err(io(&dir)(e)),
    };
    let mut runs = Vec::new();
    let mut errors = Vec::new();
    for file in files {
        let file = file.map_err(io(&dir))?;
        let file = file.path();
        if file.extension().is_some_and(|ext| ext == "json") {
            if let Some(id) = file.file_stem().and_then(|name| name.to_str()).filter(|name| !fsx::is_temp(name)) {
                match get(project, id) {
                    Ok(run) => runs.push(run),
                    Err(e) => errors.push(e.to_string()),
                }
            }
        }
    }
    runs.sort_by(|a, b| (&b.started_at, &b.id).cmp(&(&a.started_at, &a.id)));
    errors.sort();
    Ok((runs, errors))
}

fn save(project: &Project, run: &Run, expect: &Expect) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(run).map_err(|e| Error::Invalid(e.to_string()))?;
    bytes.push(b'\n');
    if bytes.len() as u64 > MAX_RECORD_BYTES {
        return Err(Error::Invalid("This run has reached the record size limit.".into()));
    }
    fsx::atomic_write(&path(project, &run.id)?, &bytes, expect, None)?;
    Ok(())
}

pub fn start(project: &Project, name: &str, description: &str) -> Result<Run> {
    let title = title(name)?;
    let index = crate::Index::load(project);
    let baseline = crate::unlocks::Baseline::capture(&crate::Analysis::build(&index));
    let id = format!("run-{}", uuid::Uuid::new_v4().simple());
    let run = Run {
        id,
        title,
        description: description.trim().into(),
        started_at: timestamp(),
        stopped_at: None,
        events: vec![],
        wrap_up: None,
    };
    baseline.save_for_run(project, &run.id)?;
    save(project, &run, &Expect::New)?;
    Ok(run)
}

fn change<T>(project: &Project, id: &str, apply: impl FnOnce(&mut Run) -> Result<T>) -> Result<T> {
    ids::check(id).map_err(Error::Invalid)?;
    // All desktop and CLI updates to one run serialize here. The OS releases the lock on exit.
    let lock = fsx::resolve(&project.root, &format!(".mathres/cache/run-locks/{id}.lock"))?;
    let dir = lock.parent().expect("relative lock path has a parent");
    fs::create_dir_all(dir).map_err(io(dir))?;
    let guard =
        OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&lock).map_err(io(&lock))?;
    guard.lock().map_err(io(&lock))?;
    let (mut run, hash) = read(project, id)?;
    let result = apply(&mut run)?;
    save(project, &run, &Expect::Hash(hash))?;
    Ok(result)
}

pub fn stop(project: &Project, id: &str) -> Result<Run> {
    finish(project, id, None)
}

pub fn finish(project: &Project, id: &str, wrap_up: Option<WrapUp>) -> Result<Run> {
    change(project, id, |run| {
        if run.stopped_at.is_none() {
            run.stopped_at = Some(timestamp());
            run.wrap_up = wrap_up.filter(|notes| !notes.is_empty());
        } else if wrap_up.is_some() {
            return Err(Error::Invalid(format!("Run {id} is already stopped.")));
        }
        Ok(run.clone())
    })
}

pub fn edit(project: &Project, id: &str, name: Option<&str>, description: Option<&str>) -> Result<Run> {
    change(project, id, |run| {
        if let Some(name) = name {
            run.title = title(name)?;
        }
        if let Some(description) = description {
            run.description = description.trim().into();
        }
        Ok(run.clone())
    })
}

pub fn log(
    project: &Project,
    id: &str,
    name: &str,
    detail: &str,
    parent: Option<&str>,
    actor: Option<&str>,
    record: Option<&str>,
) -> Result<Event> {
    log_update(project, id, name, LogDetails { detail, parent, actor, record, ..Default::default() })
}

#[derive(Default)]
pub struct LogDetails<'a> {
    pub detail: &'a str,
    pub parent: Option<&'a str>,
    pub actor: Option<&'a str>,
    pub record: Option<&'a str>,
    pub blocked_by: Option<&'a str>,
    pub changed_records: &'a [String],
}

pub fn log_update(project: &Project, id: &str, name: &str, fields: LogDetails<'_>) -> Result<Event> {
    let LogDetails { detail, parent, actor, record, blocked_by, changed_records } = fields;
    let title = title(name)?;
    for id in record.into_iter().chain(blocked_by) {
        ids::check(id).map_err(Error::Invalid)?;
    }
    let mut changed_records = changed_records.to_vec();
    changed_records.sort();
    changed_records.dedup();
    for id in &changed_records {
        ids::check(id).map_err(Error::Invalid)?;
    }
    change(project, id, |run| {
        if run.stopped_at.is_some() {
            return Err(Error::Invalid(format!("Run {id} is stopped.")));
        }
        if let Some(parent) = parent {
            if !run.events.iter().any(|event| event.id == parent) {
                return Err(Error::Invalid(format!("Event {parent} is not in run {id}.")));
            }
        }
        let event = Event {
            id: format!("evt-{}", uuid::Uuid::new_v4().simple()),
            at: timestamp(),
            title,
            detail: detail.trim().into(),
            parent: parent.map(str::to_owned),
            actor: actor.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned),
            record: record.map(str::to_owned),
            blocked_by: blocked_by.map(str::to_owned),
            changed_records,
        };
        run.events.push(event.clone());
        Ok(event)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_updates_keep_every_event_in_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let (project, _) = Project::init(dir.path(), "P", "").unwrap();
        let run = start(&project, "Check an estimate", "").unwrap();
        let root = log(&project, &run.id, "Initial estimate", "", None, None, None).unwrap();
        let workers = 8;
        let ready = std::sync::Barrier::new(workers);
        std::thread::scope(|scope| {
            for index in 0..workers {
                let (project, run, root, ready) = (&project, &run, &root, &ready);
                scope.spawn(move || {
                    ready.wait();
                    log(project, &run.id, &format!("Attempt {index}"), "", Some(&root.id), None, None).unwrap();
                });
            }
        });
        let saved = stop(&project, &run.id).unwrap();
        assert_eq!(saved.events.len(), workers + 1);
        assert!(saved.events.iter().skip(1).all(|event| event.parent.as_ref() == Some(&root.id)));
        assert_eq!(stop(&project, &run.id).unwrap().stopped_at, saved.stopped_at);
        assert!(log(&project, &run.id, "Too late", "", None, None, None).is_err());
    }
}
