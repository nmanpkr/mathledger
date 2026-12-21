//! `mathres`: deterministic command-line access to a MathResearch project. No LLM, no network.

use clap::{Args, Parser, Subcommand, ValueEnum};
use mathres_core::context::{self, Detail, Options};
use mathres_core::fsx::{self, Expect};
use mathres_core::graph::{Group, Item, Support};
use mathres_core::validate::Severity;
use mathres_core::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

#[derive(Parser)]
#[command(name = "mathres", version, about = "Work with MathResearch Studio projects from the command line")]
struct Cli {
    /// Project directory or manifest (default: search upward from the current directory)
    #[arg(short, long, global = true)]
    project: Option<PathBuf>,
    /// Compact machine-readable output
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create project metadata in a directory (existing files are never modified)
    Init {
        dir: Option<PathBuf>,
        #[arg(long)]
        title: Option<String>,
        #[arg(long, default_value = "")]
        description: String,
        /// Also append the MathRES section to an existing AGENTS.md
        #[arg(long)]
        agents: bool,
    },
    /// Check every record; exits with 1 if there are errors
    Validate {
        /// Show only errors and warnings
        #[arg(long)]
        quiet: bool,
    },
    /// Create a mathematical record, e.g. `mathres add lemma --title "Tail bound"`
    Add(AddArgs),
    /// Change fields: `mathres set lem-x math_status=proved tags='["a"]'`. `field=` clears a field
    Set {
        id: String,
        #[arg(required = true)]
        fields: Vec<String>,
    },
    /// Project statistics, or the status of one record
    Status { id: Option<String> },
    /// Print a record with its derived information
    Show { id: String },
    /// Full-text and filter search, e.g. `mathres search "type:lemma status:open fourier"`
    Search {
        query: Vec<String>,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Research tasks
    Task {
        #[command(subcommand)]
        cmd: TaskCmd,
    },
    /// Dependency graph
    Graph {
        #[arg(long, value_enum, default_value = "text")]
        format: GraphFormat,
        /// Only this record and its prerequisites
        #[arg(long)]
        target: Option<String>,
    },
    /// Unresolved proof obligations
    Obligations {
        /// Show the dependency frontier of one record
        #[arg(long)]
        target: Option<String>,
    },
    /// Generate a handoff for an external agent (printed, never sent)
    Context(ContextArgs),
    /// Manage checkpoints for incremental handoffs
    Checkpoint {
        /// Create or replace this checkpoint; lists checkpoints if omitted
        name: Option<String>,
    },
    /// Check linked Lean declarations with the local toolchain
    Verify {
        /// Record ids or declaration names (default: all linked declarations)
        targets: Vec<String>,
        /// Run the listed commands. Building a Lean project executes code from that project
        #[arg(long)]
        yes: bool,
        /// Skip declarations whose evidence is current
        #[arg(long)]
        stale_only: bool,
    },
    /// Record observed changes since the last run in the journal
    Sync,
    /// Print or export JSON Schemas
    Schema {
        kind: Option<String>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Upgrade an older project to the current schema version
    Migrate,
    /// Install or refresh the MathRES section in AGENTS.md
    Agents,
}

#[derive(Args)]
struct AddArgs {
    /// definition, lemma, theorem, proof_strategy, ... or edge, task, experiment, reference, journal
    kind: String,
    #[arg(long, default_value = "")]
    title: String,
    #[arg(long)]
    id: Option<String>,
    #[arg(long)]
    statement: Option<String>,
    #[arg(long, value_delimiter = ',')]
    depends_on: Vec<String>,
    #[arg(long)]
    status: Option<String>,
    #[arg(long)]
    area: Option<String>,
    #[arg(long, value_delimiter = ',')]
    tags: Vec<String>,
    /// Store this Markdown file as the record's proof
    #[arg(long)]
    proof: Option<PathBuf>,
    /// Additional `field=value` pairs (values are parsed as JSON if possible)
    #[arg(long = "field")]
    fields: Vec<String>,
}

#[derive(Subcommand)]
enum TaskCmd {
    List {
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        assignee: Option<String>,
    },
    Add {
        title: String,
        #[arg(long, value_delimiter = ',')]
        records: Vec<String>,
        #[arg(long)]
        assignee: Option<String>,
        #[arg(long)]
        priority: Option<String>,
    },
    /// Append a progress note and optionally change the status
    Update {
        id: String,
        #[arg(long)]
        note: Option<String>,
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        by: Option<String>,
        /// Records produced by this task
        #[arg(long, value_delimiter = ',')]
        results: Vec<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum GraphFormat {
    Text,
    Dot,
    Json,
    Topo,
}

#[derive(Clone, Copy, ValueEnum)]
enum DetailArg {
    Metadata,
    Statements,
    Proofs,
}

#[derive(Args)]
struct ContextArgs {
    /// Records or tasks to focus on (default: objectives and active tasks)
    ids: Vec<String>,
    #[arg(long, default_value = "")]
    area: String,
    #[arg(long, default_value_t = 1)]
    depth: usize,
    #[arg(long, value_enum, default_value = "statements")]
    detail: DetailArg,
    /// Embed proof documents instead of naming their paths (implies --detail proofs)
    #[arg(long)]
    full_proofs: bool,
    /// Also include proofs of dependencies
    #[arg(long)]
    dependency_proofs: bool,
    #[arg(long)]
    no_obligations: bool,
    #[arg(long)]
    no_failures: bool,
    #[arg(long)]
    no_evidence: bool,
    /// Drop lower-priority sections beyond this size
    #[arg(long, default_value_t = 0)]
    max_chars: usize,
    /// Only what changed since this checkpoint
    #[arg(long)]
    since: Option<String>,
    #[arg(long)]
    out: Option<PathBuf>,
}

type Res<T> = std::result::Result<T, String>;
fn es<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .init();
    let cli = Cli::parse();
    let as_json = cli.json;
    match run(cli) {
        Ok(c) => c,
        Err(e) => {
            if as_json {
                println!("{}", json!({ "error": e }));
            } else {
                eprintln!("error: {e}");
            }
            ExitCode::from(2)
        }
    }
}

/// Write to stdout without panicking when the reader (e.g. `head`) goes away.
fn out(s: &str) {
    use std::io::Write;
    if writeln!(std::io::stdout(), "{s}").is_err() {
        std::process::exit(0);
    }
}

struct Ctx {
    p: Project,
    ix: Index,
    an: Analysis,
}

fn load(path: &Option<PathBuf>) -> Res<Ctx> {
    let start = match path {
        Some(p) => p.clone(),
        None => {
            let cwd = std::env::current_dir().map_err(es)?;
            project::discover(&cwd).ok_or("no MathResearch project found here or above; run `mathres init` or pass --project")?
        }
    };
    let p = Project::open(&start).map_err(es)?;
    if p.needs_migration() {
        return Err(format!("project uses schema version {}; run `mathres migrate` first", p.manifest.schema_version));
    }
    let ix = Index::load(&p);
    let an = Analysis::build(&ix);
    Ok(Ctx { p, ix, an })
}

fn set_fields(v: &mut Value, fields: &[String]) -> Res<()> {
    let o = v.as_object_mut().ok_or("not an object")?;
    for f in fields {
        let (k, val) = f.split_once('=').ok_or_else(|| format!("`{f}` is not of the form field=value"))?;
        if k == "id" {
            return Err("ids are permanent and cannot be changed".into());
        }
        if val.is_empty() {
            o.shift_remove(k);
        } else {
            // A bare word such as `2024` for a text field must stay text, so try JSON only for
            // structured values and let the schema decide between number and string.
            let parsed = serde_json::from_str::<Value>(val).ok();
            let v = match parsed {
                Some(x @ (Value::Array(_) | Value::Object(_) | Value::String(_))) => x,
                Some(x) if matches!(k, "year") => x,
                _ => Value::String(val.into()),
            };
            o.insert(k.into(), v);
        }
    }
    Ok(())
}

impl Ctx {
    /// Reload one record from disk, change it, and write it back with conflict detection.
    fn modify(&self, id: &str, f: impl FnOnce(&mut Value) -> Res<()>) -> Res<Record> {
        let e = self.ix.entry(id).ok_or_else(|| format!("unknown record `{id}`"))?;
        if let Some(err) = &e.error {
            return Err(format!("{} is malformed ({err}); fix it first", e.rel));
        }
        if e.kind == RecordKind::Evidence {
            return Err("verification evidence is immutable".into());
        }
        let rec = e.record.as_ref().ok_or("no valid version")?;
        let mut v = rec.to_value();
        f(&mut v)?;
        let mut new = Record::from_value(e.kind, v)?;
        new.set_modified(&fsx::now());
        self.p.save_record(&new, Some(&e.rel), &Expect::Hash(e.hash.clone())).map_err(es)?;
        Ok(new)
    }
    fn create(&self, rec: &Record) -> Res<String> {
        if self.ix.exists(rec.id()) {
            return Err(format!("id `{}` is already in use", rec.id()));
        }
        Ok(self.p.save_record(rec, None, &Expect::New).map_err(es)?.0)
    }
    fn log_changes(&self) {
        let ix = Index::load(&self.p);
        if let Err(e) = snapshot::record_events(&self.p, &ix) {
            eprintln!("warning: could not record journal events: {e}");
        }
    }
}

fn run(cli: Cli) -> Res<ExitCode> {
    let j = cli.json;
    let ok = Ok(ExitCode::SUCCESS);
    match cli.cmd {
        Cmd::Init { dir, title, description, agents } => {
            let dir = dir.or(cli.project).unwrap_or_else(|| ".".into());
            let dir = std::path::absolute(&dir).map_err(es)?;
            let title = title.unwrap_or_else(|| dir.file_name().unwrap_or_default().to_string_lossy().into());
            let (p, a) = Project::init(&dir, &title, &description).map_err(es)?;
            let untouched = a == project::AgentsFile::LeftUntouched;
            if untouched && agents {
                p.install_agents_section().map_err(es)?;
            }
            if j {
                out(&json!({"root": p.root, "manifest": p.manifest_file, "agents_md": if !untouched {"created"} else if agents {"section_added"} else {"untouched"}}).to_string());
            } else {
                out(&format!("Initialized {} in {}", p.manifest.title, p.root.display()));
                if untouched && !agents {
                    out("AGENTS.md already exists and was not changed. Run `mathres agents` to append the MathRES section.");
                }
            }
            ok
        }
        Cmd::Migrate => {
            let start = cli.project.or_else(|| project::discover(&std::env::current_dir().ok()?)).ok_or("no project found")?;
            let mut p = Project::open(&start).map_err(es)?;
            let from = p.manifest.schema_version;
            let n = p.migrate().map_err(es)?;
            if j {
                out(&json!({"from": from, "to": p.manifest.schema_version, "changed": n}).to_string());
            } else {
                out(&format!("schema {from} -> {}: {n} files updated (originals in .mathres/cache/)", p.manifest.schema_version));
            }
            ok
        }
        Cmd::Schema { kind, out: dir } => {
            if let Some(d) = dir {
                std::fs::create_dir_all(&d).map_err(es)?;
                for (name, v) in schema::all() {
                    std::fs::write(d.join(&name), serde_json::to_string_pretty(&v).map_err(es)? + "\n").map_err(es)?;
                }
                return ok;
            }
            let want = kind.unwrap_or_else(|| "node".into());
            let (_, v) = schema::all()
                .into_iter()
                .find(|(n, _)| *n == format!("{want}.schema.json"))
                .ok_or_else(|| format!("unknown schema `{want}`; use manifest, node, edge, task, experiment, reference, journal or verification"))?;
            out(&if j { v.to_string() } else { serde_json::to_string_pretty(&v).map_err(es)? });
            ok
        }
        cmd => project_cmd(load(&cli.project)?, cmd, j),
    }
}

fn project_cmd(c: Ctx, cmd: Cmd, j: bool) -> Res<ExitCode> {
    let ok = Ok(ExitCode::SUCCESS);
    let (p, ix, an) = (&c.p, &c.ix, &c.an);
    match cmd {
        Cmd::Init { .. } | Cmd::Migrate | Cmd::Schema { .. } => unreachable!("handled before loading"),
        Cmd::Agents => {
            p.install_agents_section().map_err(es)?;
            out("AGENTS.md updated");
        }
        Cmd::Validate { quiet } => {
            let mut d = validate::validate(p, ix, an);
            if quiet {
                d.retain(|d| d.severity != Severity::Info);
            }
            let n = |s| d.iter().filter(|d| d.severity == s).count();
            let (e, w) = (n(Severity::Error), n(Severity::Warning));
            if j {
                out(&json!({"ok": e == 0, "errors": e, "warnings": w, "diagnostics": d}).to_string());
            } else {
                for d in &d {
                    let sev = format!("{:?}", d.severity).to_lowercase();
                    out(&format!("{sev}[{}] {}: {}", d.code, if d.file.is_empty() { &d.record } else { &d.file }, d.message));
                }
                out(&format!("{} records checked: {e} errors, {w} warnings", ix.records().count()));
            }
            return Ok(if e > 0 { ExitCode::from(1) } else { ExitCode::SUCCESS });
        }
        Cmd::Add(a) => {
            let (rec, rel) = add(&c, &a)?;
            if let Some(f) = &a.proof {
                let text = fsx::read_text(f, fsx::MAX_TEXT_BYTES).map_err(es)?;
                p.save_text(&Project::proof_rel(rec.id()), &text, &Expect::New).map_err(es)?;
            }
            c.log_changes();
            out(&if j { json!({"id": rec.id(), "file": rel}).to_string() } else { format!("created {} ({rel})", rec.id()) });
        }
        Cmd::Set { id, fields } => {
            let r = c.modify(&id, |v| set_fields(v, &fields))?;
            c.log_changes();
            out(&if j { r.to_value().to_string() } else { format!("updated {id}") });
        }
        Cmd::Status { id: None } => {
            let s = insight::stats(ix, an);
            if j {
                out(&json!({"title": p.manifest.title, "objectives": p.manifest.objectives, "stats": s}).to_string());
            } else {
                out(&format!("{}\n", p.manifest.title));
                for o in &p.manifest.objectives {
                    out(&format!("objective: {} {}", o.title, o.record));
                }
                for (k, v) in [
                    ("mathematical records", s.records),
                    ("marked proved", s.paper_proved),
                    ("  with open prerequisites", s.proved_with_open_dependencies),
                    ("formally verified declarations", s.formally_verified_declarations),
                    ("linked declarations", s.linked_declarations),
                    ("stale verifications", s.stale),
                    ("open conjectures", s.open_conjectures),
                    ("conditional results", s.conditional),
                    ("unresolved dependencies", s.unresolved_dependencies),
                    ("failed approaches", s.failed_approaches),
                ] {
                    out(&format!("{k:<34}{v:>6}"));
                }
                let t: Vec<_> = s.tasks.iter().map(|(k, v)| format!("{v} {k}")).collect();
                out(&format!("tasks: {}", if t.is_empty() { "none".into() } else { t.join(", ") }));
            }
        }
        Cmd::Status { id: Some(id) } => {
            let r = ix.get(&id).ok_or_else(|| format!("unknown record `{id}`"))?;
            match &**r {
                Record::Node(n) => {
                    let f = ix.formal(n);
                    if j {
                        out(&json!({"id": id, "math_status": n.math_status, "support": an.support_of(&id), "formal_status": f.status, "formal_detail": f.why, "review_status": n.review_status, "workflow_status": n.workflow_status}).to_string());
                    } else {
                        out(&format!("{} {id}: {}", n.kind.label(), n.title));
                        out(&format!("mathematical: {}\nprerequisites: {}\nformal: {} ({})\nreview: {}\nworkflow: {}", n.math_status.label(), an.support_of(&id).label(), f.status.label(), f.why, n.review_status.label(), n.workflow_status.label()));
                    }
                }
                Record::Task(t) => out(&if j { json!({"id": id, "status": t.status}).to_string() } else { format!("task {id}: {}", t.status.label()) }),
                r => out(&if j { r.to_value().to_string() } else { r.title() }),
            }
        }
        Cmd::Show { id } => {
            let r = ix.get(&id).ok_or_else(|| format!("unknown record `{id}`"))?;
            let back: Vec<Value> = ix.backlinks(&id).map(|(s, r)| json!({"from": s, "roles": r})).collect();
            let mut v = json!({"file": ix.entry(&id).map(|e| &e.rel), "record": r.to_value(), "referenced_by": back});
            if let Some(n) = r.as_node() {
                let f = ix.formal(n);
                v["derived"] = json!({"support": an.support_of(&id), "formal_status": f.status, "formal_detail": f.why, "proof_file": ix.proof_path(n)});
            }
            out(&if j { v.to_string() } else { serde_json::to_string_pretty(&v).map_err(es)? });
        }
        Cmd::Search { query, limit } => {
            let hits = search::search(ix, an, &search::Query::parse(&query.join(" ")), limit);
            if j {
                out(&json!(hits).to_string());
            } else {
                hits.iter().for_each(|h| out(&format!("{:<40} {}", h.id, h.title)));
            }
        }
        Cmd::Task { cmd } => task(&c, cmd, j)?,
        Cmd::Graph { format, target } => graph(&c, format, target, j)?,
        Cmd::Obligations { target: Some(t) } => {
            let f = an.frontier(&t).ok_or_else(|| format!("unknown mathematical record `{t}`"))?;
            if j {
                out(&json!(f).to_string());
            } else {
                out(&format!("{t}: {}", f.target_support.label()));
                print_items(&f.mandatory, 0);
                print_groups(&f.groups, 0);
                out(&format!("\n{}", f.caveat));
            }
        }
        Cmd::Obligations { target: None } => {
            let o = insight::obligations(&p.manifest, ix, an);
            if j {
                out(&json!({"obligations": o, "cycles": an.cycles.iter().map(|c| c.iter().map(|&i| an.id(i)).collect::<Vec<_>>()).collect::<Vec<_>>(),
                    "missing": an.missing.iter().map(|(i, m)| json!({"record": an.id(*i), "missing": m})).collect::<Vec<_>>()}).to_string());
            } else {
                for x in o {
                    out(&format!("{:<36} {:<12} downstream {:>4}  {}{}", x.id, x.math_status.label(), x.downstream, if x.ready { "ready  " } else { "blocked" }, if x.objectives.is_empty() { String::new() } else { format!("  for {}", x.objectives.join(", ")) }));
                }
            }
        }
        Cmd::Context(a) => {
            let o = Options {
                focus: a.ids,
                area: a.area,
                depth: a.depth,
                detail: match a.detail {
                    _ if a.full_proofs => Detail::Proofs,
                    DetailArg::Metadata => Detail::Metadata,
                    DetailArg::Statements => Detail::Statements,
                    DetailArg::Proofs => Detail::Proofs,
                },
                dependency_proofs: a.dependency_proofs,
                obligations: !a.no_obligations,
                failed_approaches: !a.no_failures,
                evidence: !a.no_evidence,
                paths_only: !a.full_proofs,
                max_chars: a.max_chars,
                since: a.since,
            };
            let h = context::generate(p, ix, an, &o, j).map_err(es)?;
            eprintln!("{} characters, approximately {} tokens (estimate: characters / 4)", h.chars, h.approx_tokens);
            match a.out {
                Some(f) => std::fs::write(&f, &h.text).map_err(es)?,
                None => out(&h.text),
            }
        }
        Cmd::Checkpoint { name: Some(n) } => {
            snapshot::save_checkpoint(p, &n, ix).map_err(es)?;
            out(&if j { json!({"checkpoint": n}).to_string() } else { format!("checkpoint `{n}` saved") });
        }
        Cmd::Checkpoint { name: None } => {
            let v = snapshot::checkpoints(p);
            out(&if j { json!(v).to_string() } else { v.join("\n") });
        }
        Cmd::Sync => {
            let e = snapshot::record_events(p, ix).map_err(es)?;
            if j {
                out(&json!(e).to_string());
            } else {
                e.iter().for_each(|e| out(&format!("{} {} {} {}", e.id, e.change, e.from, e.to)));
                out(&format!("{} changes recorded", e.len()));
            }
        }
        Cmd::Verify { targets, yes, stale_only } => return verify_cmd(&c, &targets, yes, stale_only, j),
    }
    ok
}

fn print_items(items: &[Item], ind: usize) {
    for i in items {
        let tag = if i.missing { "missing record" } else if i.ready { "ready to work on" } else { "blocked" };
        out(&format!("{}- {} [{tag}]", "  ".repeat(ind), i.id));
    }
}
fn print_groups(gs: &[Group], ind: usize) {
    for g in gs {
        out(&format!("{}- {} needs ONE of:", "  ".repeat(ind), g.owner));
        for r in &g.routes {
            out(&format!("{}* {}{}", "  ".repeat(ind + 1), r.label, if r.live { "" } else { " (failed or abandoned)" }));
            print_items(&r.items, ind + 2);
            print_groups(&r.nested, ind + 2);
        }
    }
}

fn add(c: &Ctx, a: &AddArgs) -> Res<(Record, String)> {
    let kind = RecordKind::parse(&a.kind).filter(|k| !matches!(k, RecordKind::Node));
    let node = NodeType::parse(&a.kind);
    let (rk, prefix) = match (kind, node) {
        (Some(RecordKind::Evidence), _) => return Err("evidence is created by `mathres verify` only".into()),
        (Some(RecordKind::Edge), _) => (RecordKind::Edge, "e"),
        (Some(RecordKind::Task), _) => (RecordKind::Task, "task"),
        (Some(RecordKind::Experiment), _) => (RecordKind::Experiment, "exp"),
        (Some(RecordKind::Reference), _) => (RecordKind::Reference, "ref"),
        (Some(RecordKind::Journal), _) => (RecordKind::Journal, "note"),
        (_, Some(t)) => (RecordKind::Node, t.prefix()),
        _ => return Err(format!("unknown record type `{}`", a.kind)),
    };
    let now = fsx::now();
    let mut v = json!({});
    let o = v.as_object_mut().expect("object");
    o.insert("id".into(), json!(""));
    if let Some(t) = node.filter(|_| rk == RecordKind::Node) {
        o.insert("type".into(), json!(t));
    }
    if !a.title.is_empty() {
        o.insert("title".into(), json!(a.title));
    } else if rk != RecordKind::Edge {
        return Err("--title is required".into());
    }
    if let Some(s) = &a.statement {
        o.insert("statement".into(), json!(s));
    }
    if let Some(s) = &a.status {
        o.insert(if rk == RecordKind::Node { "math_status" } else { "status" }.into(), json!(s));
    }
    if !a.depends_on.is_empty() {
        o.insert("depends_on".into(), json!(a.depends_on));
    }
    if let Some(s) = &a.area {
        o.insert("area".into(), json!(s));
    }
    if !a.tags.is_empty() {
        o.insert("tags".into(), json!(a.tags));
    }
    o.insert(if rk == RecordKind::Journal { "at" } else { "created" }.into(), json!(now));
    set_fields(&mut v, &a.fields)?;
    let name = if rk == RecordKind::Edge {
        format!("{} {} {}", v["from"].as_str().unwrap_or(""), v["kind"].as_str().unwrap_or(""), v["to"].as_str().unwrap_or(""))
    } else {
        a.title.clone()
    };
    let id = a.id.clone().unwrap_or_else(|| ids::generate(prefix, &name, |i| c.ix.exists(i)));
    v["id"] = json!(id);
    let rec = Record::from_value(rk, v)?;
    if let Some(k) = rec.extra().keys().find(|k| !k.starts_with("x_")) {
        return Err(format!("`{k}` is not a field of {} records (custom fields start with `x_`)", rk.key()));
    }
    let rel = c.create(&rec)?;
    Ok((rec, rel))
}

fn task(c: &Ctx, cmd: TaskCmd, j: bool) -> Res<()> {
    match cmd {
        TaskCmd::List { status, assignee } => {
            let want = status.map(|s| TaskStatus::parse(&s).ok_or(format!("unknown status `{s}`"))).transpose()?;
            let mut v: Vec<&Task> = c
                .ix
                .tasks()
                .filter(|t| want.is_none_or(|w| t.status == w) && assignee.as_ref().is_none_or(|a| t.assignee == *a))
                .collect();
            v.sort_by(|a, b| (a.status, b.priority, &a.id).cmp(&(b.status, a.priority, &b.id)));
            if j {
                let v: Vec<Value> = v.iter().map(|t| json!({"id": t.id, "title": t.title, "status": t.status, "priority": t.priority, "assignee": t.assignee, "records": t.records})).collect();
                out(&json!(v).to_string());
            } else {
                v.iter().for_each(|t| out(&format!("{:<10} {:<9} {:<32} {}", t.status.key(), t.priority.key(), t.id, t.title)));
            }
        }
        TaskCmd::Add { title, records, assignee, priority } => {
            let t = Task {
                id: ids::generate("task", &title, |i| c.ix.exists(i)),
                title,
                records,
                assignee: assignee.unwrap_or_default(),
                priority: match priority {
                    Some(s) => Priority::parse(&s).ok_or(format!("unknown priority `{s}`"))?,
                    None => Priority::Normal,
                },
                created: fsx::now(),
                ..Default::default()
            };
            let id = t.id.clone();
            let rel = c.create(&Record::Task(t))?;
            c.log_changes();
            out(&if j { json!({"id": id, "file": rel}).to_string() } else { format!("created {id} ({rel})") });
        }
        TaskCmd::Update { id, note, status, by, results } => {
            if c.ix.task(&id).is_none() {
                return Err(format!("unknown task `{id}`"));
            }
            c.modify(&id, |v| {
                let o = v.as_object_mut().ok_or("not an object")?;
                if let Some(s) = status {
                    o.insert("status".into(), json!(s));
                }
                let mut push = |k: &str, x: Value| {
                    if let Some(a) = o.entry(k).or_insert_with(|| json!([])).as_array_mut() {
                        if !a.contains(&x) {
                            a.push(x);
                        }
                    }
                };
                if let Some(n) = note {
                    let mut e = json!({"at": fsx::now(), "note": n});
                    if let Some(b) = by {
                        e["by"] = json!(b);
                    }
                    push("progress", e);
                }
                results.into_iter().for_each(|r| push("results", json!(r)));
                Ok(())
            })?;
            c.log_changes();
            out(&if j { json!({"id": id}).to_string() } else { format!("updated {id}") });
        }
    }
    Ok(())
}

fn graph(c: &Ctx, format: GraphFormat, target: Option<String>, j: bool) -> Res<()> {
    let (ix, an) = (&c.ix, &c.an);
    let keep: Vec<u32> = match &target {
        Some(t) => {
            let i = an.idx(t).ok_or_else(|| format!("unknown mathematical record `{t}`"))? as u32;
            let mut v: Vec<u32> = an.reach(t, true, usize::MAX).into_keys().collect();
            v.push(i);
            v.sort();
            v
        }
        None => (0..an.ids.len() as u32).collect(),
    };
    let has = |i: &u32| keep.binary_search(i).is_ok();
    let idset: std::collections::HashSet<&str> = keep.iter().map(|&i| an.id(i)).collect();
    let rel: Vec<&Edge> = ix.edges().filter(|e| !e.kind.is_logical() && idset.contains(e.from.as_str()) && idset.contains(e.to.as_str())).collect();
    match format {
        _ if j => json_graph(c, &keep, &rel),
        GraphFormat::Json => json_graph(c, &keep, &rel),
        GraphFormat::Topo => {
            if !an.cycles.is_empty() || !an.soft_cycles.is_empty() {
                return Err("the logical graph has cycles; run `mathres validate`".into());
            }
            let order = an.topological().unwrap_or_default();
            order.iter().filter(|i| has(i)).for_each(|&i| out(&format!("{:>4}  {}", an.layer[i as usize], an.id(i))));
        }
        GraphFormat::Text => {
            for &i in &keep {
                let deps: Vec<&str> = an.prereqs[i as usize].iter().map(|&d| an.id(d)).collect();
                out(&if deps.is_empty() { an.id(i).to_string() } else { format!("{} <- {}", an.id(i), deps.join(", ")) });
            }
        }
        GraphFormat::Dot => {
            out("digraph mathres {\n  rankdir=BT;\n  node [shape=box, style=filled];");
            for &i in &keep {
                let n = ix.node(an.id(i)).ok_or("inconsistent index")?;
                let color = match n.tone(an.support[i as usize] == Support::Unconditional) {
                    Tone::Green => "palegreen",
                    Tone::Yellow => "khaki",
                    Tone::Red => "salmon",
                    Tone::Blue => "lightblue",
                    Tone::Purple => "plum",
                    Tone::Gray => "gray85",
                };
                let title = n.title.replace('\\', "\\\\").replace('"', "\\\"");
                out(&format!("  \"{}\" [label=\"{title}\\n{} · {}\", fillcolor={color}];", n.id, n.kind.label(), n.math_status.label()));
            }
            for &i in &keep {
                an.prereqs[i as usize].iter().filter(|d| has(d)).for_each(|&d| out(&format!("  \"{}\" -> \"{}\";", an.id(d), an.id(i))));
            }
            rel.iter().for_each(|e| out(&format!("  \"{}\" -> \"{}\" [style=dashed, label=\"{}\"];", e.from, e.to, e.kind.label())));
            out("}");
        }
    }
    Ok(())
}

fn json_graph(c: &Ctx, keep: &[u32], rel: &[&Edge]) {
    let (ix, an) = (&c.ix, &c.an);
    let nodes: Vec<Value> = keep
        .iter()
        .filter_map(|&i| {
            let n = ix.node(an.id(i))?;
            let deps: Vec<&str> = an.prereqs[i as usize].iter().map(|&d| an.id(d)).collect();
            Some(json!({"id": n.id, "type": n.kind, "math_status": n.math_status, "support": an.support[i as usize], "layer": an.layer[i as usize], "depends_on": deps}))
        })
        .collect();
    let edges: Vec<Value> = rel.iter().map(|e| json!([e.from, e.kind, e.to])).collect();
    let cyc = |v: &Vec<Vec<u32>>| v.iter().map(|c| c.iter().map(|&i| an.id(i).to_string()).collect::<Vec<_>>()).collect::<Vec<_>>();
    out(&json!({"nodes": nodes, "relations": edges, "cycles": cyc(&an.cycles), "strategy_cycles": cyc(&an.soft_cycles)}).to_string());
}

fn verify_cmd(c: &Ctx, targets: &[String], yes: bool, stale_only: bool, j: bool) -> Res<ExitCode> {
    let (mut plans, problems) = verify::plans(&c.p, &c.ix, targets);
    if stale_only {
        let current = |d: &String| !matches!(c.ix.decl_status(d).status, FormalStatus::Stale | FormalStatus::Unverified);
        plans.iter_mut().for_each(|p| p.decls.retain(|d| !current(d)));
        plans.retain(|p| !p.decls.is_empty());
    }
    problems.iter().for_each(|p| eprintln!("warning: {p}"));
    if plans.is_empty() {
        return if problems.is_empty() { Ok(ExitCode::SUCCESS) } else { Err("nothing to verify".into()) };
    }
    if !yes {
        if j {
            let v: Vec<Value> = plans.iter().map(|p| json!({"file": p.source_file, "declarations": p.decls, "workspace": p.workspace, "commands": p.commands()})).collect();
            out(&json!({"approval_required": true, "plans": v}).to_string());
        } else {
            out("Verification builds the Lean project, which runs code from it. Planned commands:");
            for p in &plans {
                out(&format!("\n{} ({})\n  in {}", p.source_file, p.decls.join(", "), c.p.root.join(&p.workspace).display()));
                p.commands().iter().for_each(|c| out(&format!("  $ {c}")));
            }
            out("\nRe-run with --yes to execute them.");
        }
        return Ok(ExitCode::from(3));
    }
    let cancel = AtomicBool::new(false);
    let mut all = vec![];
    for p in &plans {
        all.extend(verify::execute(&c.p, p, &cancel, &mut |l| eprintln!("{l}")).map_err(es)?);
    }
    c.log_changes();
    let good = problems.is_empty() && all.iter().all(|e| e.outcome != Outcome::Failed);
    if j {
        let v: Vec<Value> = all.iter().map(|e| json!({"declaration": e.declaration, "outcome": e.outcome, "detail": e.detail, "axioms": e.axioms, "evidence": e.id})).collect();
        out(&json!({"ok": good, "results": v, "problems": problems}).to_string());
    } else {
        all.iter().for_each(|e| out(&format!("{}: {} ({})", e.declaration, e.outcome.label(), e.detail)));
    }
    Ok(if good { ExitCode::SUCCESS } else { ExitCode::from(1) })
}
