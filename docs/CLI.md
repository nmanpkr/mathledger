# Command line reference

`mathres` finds the project by searching upward from the current directory, or takes `--project DIR`. Add `--json` for compact
machine-readable output and `--help` for all options of a command.

| Command | Purpose |
|---|---|
| `init [DIR] --title T` | Create project metadata. `--agents` also extends an existing `AGENTS.md` |
| `validate [--quiet]` | Check every record |
| `status [ID]` | Project counts, or one record |
| `show ID` | Record plus derived information |
| `search QUERY` | Text and filters, e.g. `"type:lemma status:open fourier"` |
| `add KIND --title T` | Create a record. `--statement`, `--depends-on`, `--status`, `--area`, `--tags`, `--proof FILE`, `--field k=v` |
| `set ID k=v …` | Change fields. Values are parsed as JSON if possible; `k=` clears |
| `task list / add / update` | Tasks |
| `run list / show / start / edit / log / stop / day` | Research runs and daily activity. `log --parent EVENT_ID` branches from an existing event |
| `bundle TARGET` | Stage and export a project folder or `.zip`. Select files with `--minimum`, `--everything`, `--include PATH`, and `--exclude PATH`. Use `--dry-run` to preview the privacy review |
| `agent-task list / show / start / block / complete` | Work on published tasks in the AI Handoff queue |
| `summary [--target ID] [--since-run ID]` | Explain new unlocks, weakened support, related records, and possible leads. `unlocks` is an alias. Add `--snapshot` for the full readiness snapshot or `--save-checkpoint` to set the shared Unlocks baseline |
| `replay ID [--yes | --history]` | Preview or run a saved experiment recipe, or list its recorded replays |
| `graph --format text/dot/json/topo` | Dependency graph; `--target ID` limits it to prerequisites |
| `obligations [--target ID]` | Open claims, or the frontier of one record |
| `context [ID …]` | Handoff text. `--depth`, `--detail`, `--full-proofs`, `--max-chars`, `--since`, `--out` |
| `checkpoint [NAME]` | Save a checkpoint, or list them |
| `verify [ID …]` | Show the Lean plan; run it with `--yes`. `--stale-only` skips current results |
| `sync` | Record changes since the last run in the journal |
| `schema [KIND] [--out DIR]` | JSON Schemas |
| `migrate` | Upgrade an older project; originals are kept |
| `agents` | Install or refresh the section in `AGENTS.md` |
| `doc list / mark / unmark` | Documents and diagrams listed first in the app. `mark PATH… [--diagram] [--title T] [--note N] [--tag X]`; `list [--diagrams] [--marked]`. Files are never changed |
| `notation list [QUERY] / add NAME TEX / remove NAME` | Project notation. `add` takes `--aliases "a, b"` and `--record ID`, and replaces an entry with the same name |

Exit codes: 0 success, 1 problems found by the check, 2 the command failed or was invalid, 3 approval needed (`verify` without `--yes`).

```sh
mathres add lemma --title "Tail bound" --statement 'For all $n \ge 1$, …' --area analysis/series
mathres set lem-tail-bound math_status=proved
mathres graph --format dot --target thm-main > main.dot
```

`run start --title TITLE [--description TEXT] --json` returns a run ID. Use
`run log RUN_ID --title UPDATE [--detail TEXT] [--actor NAME] [--record ID] --json` for updates
and add `--parent EVENT_ID` for a branch. Use `run show RUN_ID --json` to read the timeline,
`run stop RUN_ID` to close it, and `run day [YYYY-MM-DD]` to review local-day activity.

Use `mathres agent-task list --status ready --json` to list ready tasks and
`mathres agent-task show ID --json` for the task and its revision. Start work with
`mathres agent-task start ID --expect-revision N`. Updates accept `--work`, `--verified`,
`--remaining`, `--follow-up`, and `--notes-file PATH`. Read multiline notes from stdin in
PowerShell with `Get-Content -Raw .\update.md | mathres agent-task complete ID --notes-file -`.
Use `block` or `start` for required work remaining and `--follow-up` for optional next steps
on a completed task.
Run `mathres agents` in an existing project to refresh the managed instructions in its `AGENTS.md`.

Add `--changed-record RECORD_ID` for each record the run actually changed, or
`--blocked-by RECORD_ID` to a parked update. Use `run stop RUN_ID --outcome TEXT
--open TEXT --next TEXT` to save a run wrap-up.
