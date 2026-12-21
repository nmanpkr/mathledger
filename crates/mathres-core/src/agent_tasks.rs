//! Project-local Markdown queue shared by the desktop and CLI.
use crate::{fsx, ids, Error, Expect, Project, Result};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::path::PathBuf;

pub const DIR: &str = "agent-tasks";
const HEADER: &str = "<!-- mathledger-agent-task-v1 ";
const LIMIT: u64 = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Ready,
    InProgress,
    Blocked,
    Complete,
}

impl Status {
    pub const ALL: [Self; 4] = [Self::Ready, Self::InProgress, Self::Blocked, Self::Complete];
    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::InProgress => "In progress",
            Self::Blocked => "Blocked",
            Self::Complete => "Complete",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Brief {
    pub title: String,
    pub objective: String,
    pub paths: Vec<String>,
    pub constraints: String,
    pub acceptance: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub context: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Update {
    pub status: Status,
    pub at: String,
    pub work: String,
    pub verified: String,
    pub remaining: String,
    pub follow_up: String,
    pub notes: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub created: String,
    pub status: Status,
    pub brief: Brief,
    pub updates: Vec<Update>,
}

impl Task {
    pub fn revision(&self) -> usize {
        self.updates.len()
    }

    pub fn prompt(&self) -> String {
        format!(
            "Work on task {} using the project CLI. Start with mathres agent-task show {} and follow AGENTS.md.",
            self.id, self.id
        )
    }

    pub fn summary(&self) -> String {
        let mut out = format!(
            "# {}\n\nID: {}  \nStatus: **{}**  \nPublished: {}\n",
            self.brief.title,
            self.id,
            self.status.label(),
            self.created
        );
        section(&mut out, "Objective", &self.brief.objective);
        if !self.brief.paths.is_empty() {
            out.push_str("\n## Relevant paths\n");
            for path in &self.brief.paths {
                out.push_str(&format!("- {path}\n"));
            }
        }
        section(&mut out, "Constraints", &self.brief.constraints);
        section(&mut out, "Acceptance criteria", &self.brief.acceptance);
        section(&mut out, "Context handoff", &self.brief.context);
        if !self.updates.is_empty() {
            out.push_str("\n## Updates\n");
        }
        for update in &self.updates {
            out.push_str(&format!("\n### {} · {}\n", update.at, update.status.label()));
            for (label, value) in [
                ("Work landed", &update.work),
                ("Verified", &update.verified),
                ("Required work remaining", &update.remaining),
                ("Optional follow-up", &update.follow_up),
                ("Notes", &update.notes),
            ] {
                if !value.trim().is_empty() {
                    out.push_str(&format!("\n**{label}**\n\n{}\n", value.trim()));
                }
            }
        }
        out
    }
}

fn section(out: &mut String, title: &str, body: &str) {
    if !body.trim().is_empty() {
        out.push_str(&format!("\n## {title}\n\n{}\n", body.trim()));
    }
}

fn markdown(task: &Task) -> Result<String> {
    let metadata = serde_json::to_string(task)
        .map_err(|error| Error::Invalid(error.to_string()))?
        .replace('<', "\\u003c")
        .replace('>', "\\u003e");
    Ok(format!("{HEADER}{metadata} -->\n\n{}", task.summary()))
}

fn path(project: &Project, id: &str) -> Result<PathBuf> {
    ids::check(id).map_err(Error::Invalid)?;
    fsx::resolve(&project.root, &format!("{DIR}/{id}.md"))
}

fn read(project: &Project, id: &str) -> Result<(Task, String)> {
    let file = path(project, id)?;
    let raw = fsx::read_text(&file, LIMIT)?;
    let invalid = || Error::Invalid(format!("{} has invalid or manually changed queue data.", file.display()));
    let header = raw
        .lines()
        .next()
        .and_then(|line| line.strip_prefix(HEADER))
        .and_then(|line| line.strip_suffix(" -->"))
        .ok_or_else(invalid)?;
    let task: Task = serde_json::from_str(header).map_err(|_| invalid())?;
    if task.id != id || markdown(&task)? != raw.replace("\r\n", "\n") {
        return Err(invalid());
    }
    Ok((task, fsx::hash(raw.as_bytes())))
}

pub fn get(project: &Project, id: &str) -> Result<Task> {
    read(project, id).map(|(task, _)| task)
}

pub fn list(project: &Project) -> Result<(Vec<Task>, Vec<String>)> {
    let dir = fsx::resolve(&project.root, DIR)?;
    let files = match fs::read_dir(&dir) {
        Ok(files) => files,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok((vec![], vec![])),
        Err(error) => return Err(fsx::io(&dir)(error)),
    };
    let mut tasks = Vec::new();
    let mut problems = Vec::new();
    for file in files {
        let file = file.map_err(fsx::io(&dir))?.path();
        if let Some(id) = file
            .file_stem()
            .and_then(|name| name.to_str())
            .filter(|name| name.starts_with("agent-") && file.extension().is_some_and(|ext| ext == "md"))
        {
            match get(project, id) {
                Ok(task) => tasks.push(task),
                Err(error) => problems.push(error.to_string()),
            }
        }
    }
    tasks.sort_by(|a, b| (&b.created, &b.id).cmp(&(&a.created, &a.id)));
    problems.sort();
    Ok((tasks, problems))
}

fn save(project: &Project, task: &Task, expect: &Expect) -> Result<()> {
    let text = markdown(task)?;
    if text.len() as u64 > LIMIT {
        return Err(Error::Invalid("This agent task exceeds the supported file size.".into()));
    }
    fsx::atomic_write(&path(project, &task.id)?, text.as_bytes(), expect, Some(&project.backups()))?;
    Ok(())
}

pub fn publish(project: &Project, mut brief: Brief) -> Result<Task> {
    brief.title = brief.title.trim().into();
    brief.objective = brief.objective.trim().replace("\r\n", "\n");
    brief.acceptance = brief.acceptance.trim().replace("\r\n", "\n");
    brief.constraints = brief.constraints.trim().replace("\r\n", "\n");
    brief.context = brief.context.replace("\r\n", "\n");
    brief.paths = brief.paths.into_iter().map(|path| path.trim().to_owned()).filter(|path| !path.is_empty()).collect();
    if brief.title.is_empty()
        || brief.title.contains(['\r', '\n'])
        || brief.objective.is_empty()
        || brief.acceptance.is_empty()
    {
        return Err(Error::Invalid("Enter a single-line title, an objective, and acceptance criteria.".into()));
    }
    for relative in &brief.paths {
        fsx::resolve(&project.root, relative)?;
    }
    let id = format!("agent-{}", uuid::Uuid::new_v4().simple());
    let task = Task { id, created: fsx::now(), status: Status::Ready, brief, updates: vec![] };
    save(project, &task, &Expect::New)?;
    Ok(task)
}

pub fn update(project: &Project, id: &str, mut update: Update, expected_revision: Option<usize>) -> Result<Task> {
    ids::check(id).map_err(Error::Invalid)?;
    let lock = fsx::resolve(&project.root, &format!(".mathres/cache/agent-task-locks/{id}.lock"))?;
    let parent = lock.parent().expect("task lock directory");
    fs::create_dir_all(parent).map_err(fsx::io(parent))?;
    let guard =
        OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&lock).map_err(fsx::io(&lock))?;
    guard.lock().map_err(fsx::io(&lock))?;
    let (mut task, hash) = read(project, id)?;
    if expected_revision.is_some_and(|revision| revision != task.revision()) {
        return Err(Error::Conflict(format!("agent task {id}; read the latest update before trying again")));
    }
    if update.status == Status::Ready || task.status == Status::Complete && update.status != Status::Complete {
        return Err(Error::Invalid(
            "Choose an active queue status; a completed task may only receive a completion follow-up.".into(),
        ));
    }
    if update.status == Status::Complete && !update.remaining.trim().is_empty() {
        return Err(Error::Invalid(
            "Required work remains. Keep the task in progress or blocked, or record optional work as a follow-up."
                .into(),
        ));
    }
    for value in
        [&mut update.work, &mut update.verified, &mut update.remaining, &mut update.follow_up, &mut update.notes]
    {
        *value = value.replace("\r\n", "\n");
    }
    update.at = fsx::now();
    task.status = update.status;
    task.updates.push(update);
    save(project, &task, &Expect::Hash(hash))?;
    Ok(task)
}
