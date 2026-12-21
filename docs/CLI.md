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
| `graph --format text/dot/json/topo` | Dependency graph; `--target ID` limits it to prerequisites |
| `obligations [--target ID]` | Open claims, or the frontier of one record |
| `context [ID …]` | Handoff text. `--depth`, `--detail`, `--full-proofs`, `--max-chars`, `--since`, `--out` |
| `checkpoint [NAME]` | Save a checkpoint, or list them |
| `verify [ID …]` | Show the Lean plan; run it with `--yes`. `--stale-only` skips current results |
| `sync` | Record changes since the last run in the journal |
| `schema [KIND] [--out DIR]` | JSON Schemas |
| `migrate` | Upgrade an older project; originals are kept |
| `agents` | Install or refresh the section in `AGENTS.md` |

Exit codes: 0 success, 1 problems found by the check, 2 the command failed or was invalid, 3 approval needed (`verify` without `--yes`).

```sh
mathres add lemma --title "Tail bound" --statement 'For all $n \ge 1$, …' --area analysis/series
mathres set lem-tail-bound math_status=proved
mathres graph --format dot --target thm-main > main.dot
```
