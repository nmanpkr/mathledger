//! Explicit, local experiment replay. Commands and arguments are stored separately.
use crate::{fsx, ids, reproduction, Error, Expect, Experiment, Project, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const PREVIEW: u64 = 128 * 1024;

fn timestamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preview {
    pub hash: String,
    pub size: u64,
    pub text: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Replay {
    pub id: String,
    pub started: String,
    pub finished: String,
    pub exit_code: Option<i32>,
    pub cancelled: bool,
    pub recipe: reproduction::Recipe,
    pub parameters: serde_json::Map<String, serde_json::Value>,
    pub seeds: Vec<serde_json::Value>,
    pub inputs: BTreeMap<String, String>,
    pub before: BTreeMap<String, Option<Preview>>,
    pub outputs: BTreeMap<String, Option<Preview>>,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub recipe: reproduction::Recipe,
    pub directory: PathBuf,
    executable: PathBuf,
    files: Vec<String>,
}

pub fn plan(project: &Project, experiment: &Experiment) -> Result<Plan> {
    ids::check(&experiment.id).map_err(Error::Invalid)?;
    let recipe = reproduction::recipe(&experiment.extra);
    let program =
        recipe.argv.first().filter(|program| !program.trim().is_empty()).ok_or_else(|| {
            Error::Invalid("Set the replay executable and arguments in the experiment recipe.".into())
        })?;
    let executable =
        if program.contains(['/', '\\', ':']) { fsx::resolve(&project.root, program)? } else { program.into() };
    if cfg!(windows)
        && executable.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("bat") || ext.eq_ignore_ascii_case("cmd"))
    {
        return Err(Error::Invalid(
            "For Windows scripts, specify an explicit interpreter as the replay executable.".into(),
        ));
    }
    let directory =
        fsx::resolve(&project.root, if recipe.directory.trim().is_empty() { "." } else { recipe.directory.trim() })?;
    if !directory.is_dir() {
        return Err(Error::Invalid("The replay working directory does not exist.".into()));
    }
    let mut files = vec![];
    for input in recipe.inputs.iter().chain(&experiment.sources) {
        let rel = crate::validate::split_source(input).0;
        if !fsx::resolve(&project.root, &rel)?.is_file() {
            return Err(Error::Invalid(format!("Replay input is missing: {rel}")));
        }
        files.push(rel);
    }
    files.sort();
    files.dedup();
    for output in &experiment.outputs {
        fsx::resolve(&project.root, output)?;
    }
    Ok(Plan { recipe, directory, executable, files })
}

fn capture(project: &Project, outputs: &[String]) -> Result<BTreeMap<String, Option<Preview>>> {
    outputs
        .iter()
        .map(|rel| {
            let path = fsx::resolve(&project.root, rel)?;
            if !path.is_file() {
                return Ok((rel.clone(), None));
            }
            let mut file = File::open(&path).map_err(fsx::io(&path))?;
            let size = file.metadata().map_err(fsx::io(&path))?.len();
            let mut bytes = Vec::new();
            if size <= PREVIEW {
                (&mut file).take(PREVIEW + 1).read_to_end(&mut bytes).map_err(fsx::io(&path))?;
            }
            let text = (size <= PREVIEW && !bytes.contains(&0)).then(|| String::from_utf8(bytes).ok()).flatten();
            let hash = fsx::hash_file(&path).ok_or_else(|| Error::Invalid(format!("Could not hash {rel}.")))?;
            Ok((rel.clone(), Some(Preview { hash, size, text })))
        })
        .collect()
}

fn drain(mut pipe: impl Read) -> std::io::Result<String> {
    let mut data = Vec::new();
    (&mut pipe).take(PREVIEW + 1).read_to_end(&mut data)?;
    let truncated = data.len() as u64 > PREVIEW;
    if truncated {
        data.truncate(PREVIEW as usize);
        std::io::copy(&mut pipe, &mut std::io::sink())?;
    }
    let mut text = String::from_utf8_lossy(&data).into_owned();
    if truncated {
        text.push_str("\n[log truncated]");
    }
    Ok(text)
}

fn history_dir(project: &Project, experiment: &str) -> Result<PathBuf> {
    ids::check(experiment).map_err(Error::Invalid)?;
    fsx::resolve(&project.root, &format!(".mathres/replays/{experiment}"))
}

pub fn execute(project: &Project, experiment: &Experiment, plan: &Plan, cancel: &AtomicBool) -> Result<Replay> {
    let lock = fsx::resolve(&project.root, ".mathres/cache/experiment-replay.lock")?;
    let parent = lock.parent().expect("replay lock directory");
    fs::create_dir_all(parent).map_err(fsx::io(parent))?;
    let lockfile =
        OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&lock).map_err(fsx::io(&lock))?;
    lockfile
        .try_lock()
        .map_err(|error| Error::Invalid(format!("Could not acquire the project replay lock: {error}")))?;
    let inputs = plan
        .files
        .iter()
        .map(|rel| {
            let path = fsx::resolve(&project.root, rel)?;
            let digest =
                fsx::hash_file(&path).ok_or_else(|| Error::Invalid(format!("Could not hash replay input {rel}.")))?;
            Ok((rel.clone(), digest))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    let before = capture(project, &experiment.outputs)?;
    let started = timestamp();
    let mut command = Command::new(&plan.executable);
    command
        .args(&plan.recipe.argv[1..])
        .current_dir(&plan.directory)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(fsx::io(&plan.executable))?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let stdout = std::thread::spawn(move || drain(stdout));
    let stderr = std::thread::spawn(move || drain(stderr));
    let (exit, cancelled) = loop {
        if let Some(status) = child.try_wait().map_err(fsx::io(&plan.executable))? {
            break (status, false);
        }
        if cancel.load(Ordering::Relaxed) {
            child.kill().map_err(fsx::io(&plan.executable))?;
            break (child.wait().map_err(fsx::io(&plan.executable))?, true);
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let read = |reader: std::thread::JoinHandle<std::io::Result<String>>| {
        reader
            .join()
            .map_err(|_| Error::Invalid("Replay log reader exited early.".into()))?
            .map_err(fsx::io(&plan.executable))
    };
    let replay = Replay {
        id: format!("replay-{}", uuid::Uuid::new_v4().simple()),
        started,
        finished: timestamp(),
        exit_code: exit.code(),
        cancelled,
        recipe: plan.recipe.clone(),
        parameters: experiment.parameters.clone(),
        seeds: experiment.seeds.clone(),
        inputs,
        before,
        outputs: capture(project, &experiment.outputs)?,
        stdout: read(stdout)?,
        stderr: read(stderr)?,
    };
    let path = history_dir(project, &experiment.id)?.join(format!("{}.json", replay.id));
    let bytes = serde_json::to_vec_pretty(&replay).map_err(|error| Error::Invalid(error.to_string()))?;
    fsx::atomic_write(&path, &bytes, &Expect::New, None)?;
    Ok(replay)
}

pub fn history(project: &Project, experiment: &str) -> Result<Vec<Replay>> {
    let dir = history_dir(project, experiment)?;
    let files = match fs::read_dir(&dir) {
        Ok(files) => files,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(error) => return Err(fsx::io(&dir)(error)),
    };
    let mut rows = Vec::new();
    for file in files {
        let path = file.map_err(fsx::io(&dir))?.path();
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("replay-") && name.ends_with(".json"))
        {
            let text = fsx::read_text(&path, fsx::MAX_TEXT_BYTES)?;
            rows.push(
                serde_json::from_str::<Replay>(&text)
                    .map_err(|error| Error::Invalid(format!("{}: {error}", path.display())))?,
            );
        }
    }
    rows.sort_by(|a, b| (&b.finished, &b.id).cmp(&(&a.finished, &a.id)));
    Ok(rows)
}
