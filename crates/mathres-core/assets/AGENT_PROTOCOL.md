# MathResearch project protocol (schema version 1)

This directory holds a mathematical research project as small files. Any tool can take part by
reading and writing them; no API, server, or GUI is needed. Everything derived (indexes, graph
layout, statistics, dashboards, formal status) is computed locally, so **never write summaries or
derived data**.

## Layout

| Path | One file per |
|---|---|
| `.mathres/nodes/<id>.json` | mathematical record (definition, lemma, theorem, failed strategy, ...) |
| `.mathres/proofs/<id>.md` | proof of record `<id>` (Markdown + LaTeX, linked automatically) |
| `.mathres/edges/<id>.json` | typed relation that is not a plain dependency |
| `.mathres/tasks/<id>.json` | research task |
| `.mathres/runs/<id>.json` | research run and its timeline, updated through `mathres run` or the desktop app |
| `.mathres/experiments/<id>.json` | computational experiment |
| `.mathres/references/<id>.json` | bibliographic reference |
| `.mathres/journal/<id>.json` | note, decision or interpretation written by a researcher |
| `.mathres/verification/` | Lean evidence. Written by `mathres verify` only |
| `.mathres/layouts/`, `checkpoints/`, `journal/events/`, `cache/`, `trash/` | managed by the application; do not edit |

## Rules

1. `id` is permanent, unique across **all** record kinds, and matches `[A-Za-z0-9._-]+`. Use a
   prefix: `def- ax- hyp- conj- lem- prop- thm- cor- proof- strat- cex- obs- cert- num- q- ext-`, `task-`, `exp-`, `ref-`.
2. Omit empty fields. Only the fields marked * below are required.
3. Edit only what you change and keep fields you do not recognise. Custom fields start with `x_`.
4. Write atomically when you can: write `.tmp-<name>` in the same directory, then rename.
5. If a file changed since you read it, re-read it and reapply your change. Never overwrite blindly.
6. Never delete failed approaches. Mark them `failed_approach` and fill in `failure`.
7. Run `mathres validate --json` when done, if the CLI is available.

## Research runs

A run records what happened during a working session. Use the assigned run when there is one.
Run and event IDs are returned by the CLI. Replace the example IDs with the actual output.

```sh
mathres run list --json
mathres run start --title "Check the tail bound" --description "Try a direct estimate and inspect the Lean lemma" --json
mathres run log RUN_ID --title "Direct estimate stalls" --detail "Need a uniform constant" --actor "Agent name" --json
mathres run log RUN_ID --parent EVENT_ID --title "Try the existing lemma" --record lem-tail-bound --actor "Agent name"
mathres run stop RUN_ID
```

Use a repeatable `--changed-record ID` to attribute actual record edits to the update.

Log useful updates while working. Use `mathres run show RUN_ID --json` to find an earlier event ID
in the same run. Stop a run you started when you wrap up, or stop a shared run when asked.
The desktop timeline and daily activity read these files. Keep mathematical results and task status
in their existing records. Use the CLI to update the run so its writes serialize with the desktop app.

## Mathematical record

```json
{"id": "lem-tail-bound", "type": "lemma", "title": "Tail bound",
 "statement": "For all $n \\ge 1$, $\\sum_{k>n} k^{-2} < 1/n$.",
 "hypotheses": ["$n \\in \\mathbb{N}$, $n \\ge 1$"],
 "math_status": "open",
 "depends_on": ["def-tail"], "area": "analysis/series"}
```

`id`*, `title`*, `type`*: definition, axiom, hypothesis, conjecture, lemma, proposition, theorem,
corollary, proof, proof_strategy, counterexample, obstruction, computational_certificate,
numerical_observation, open_question, external_result.

Optional: `statement`, `hypotheses[]`, `conclusions[]`, `depends_on[]`, `strategies[]`, `proof`
(inline) or `proof_file` (path), `lean[]`, `sources[]` (`path` or `path:line`), `references[]`,
`area` (slash-separated), `tags[]`, `tasks[]`, `failure`, `rigor`, `author`, `provenance`,
`confidence`, `review_notes`, `created`, `modified` (UTC, `2026-01-31T12:00:00Z`).

### Statuses are independent

- `math_status`: open (default), in_progress, partial, conditional, proved, disproved,
  failed_approach, superseded, withdrawn.
  - `proved` means a complete proof from the stated hypotheses and `depends_on`. If a dependency is
    open, the result is displayed as resting on open prerequisites automatically.
  - `conditional` means proved assuming something unproved. State it in `hypotheses` or depend on a
    `hypothesis`/`conjecture` record.
  - `failed_approach` is for `proof_strategy`/`proof` records. It never implies the target is false.
- `review_status`: unreviewed (default), in_review, reviewed, disputed.
- `workflow_status`: backlog, active (default), blocked, done, archived.
- **Formal status is not a field.** It is derived from evidence. Writing `verified` anywhere has no
  effect except a warning.

### Alternatives (AND/OR)

Everything in `depends_on` is required. `strategies` are alternatives: one complete route suffices.
Inside `requires`, entries are AND-ed; nest `{"any": [...]}` or `{"all": [...]}` if needed.

```json
"strategies": [
  {"id": "s1", "title": "Compactness", "requires": ["lem-compact", "lem-limit"]},
  {"id": "s2", "title": "Direct estimate", "status": "failed", "requires": ["lem-bound"]}]
```

Strategy `status`: open (default), active, failed, abandoned, complete.

### Failed approach

```json
{"id": "strat-swap-limits", "type": "proof_strategy", "title": "Swap the limits",
 "math_status": "failed_approach",
 "failure": {"target": "thm-main", "kind": "attempt_failed", "assumptions": ["pointwise convergence"],
   "point_of_failure": "Step 3", "invalid_inference": "Interchanged limit and integral without domination.",
   "counterexample": "cex-bump", "might_work_if": "a dominating function exists", "alternatives": ["strat-truncate"]}}
```

`kind` is `attempt_failed` or `impossibility`. Use `impossibility` only if a proof that the approach
cannot work is recorded.

### Lean links

`"lean": ["Ns.tail_bound"]` or
`{"decl": "Ns.tail_bound", "file": "Ns/Tail.lean", "correspondence": "unreviewed"}`. Use the full
declaration name. `correspondence` (unreviewed, faithful, disputed) records whether a **human** judged
that the Lean statement says what `statement` says. Agents must leave it `unreviewed`.

To verify: `mathres verify <id> --yes`. This runs `lake build` and checks the axioms of that exact
declaration. `sorry` counts as failure and custom axioms are reported as additional assumptions.
Editing the source, its local imports, or the toolchain makes evidence stale.

### Computations

`numerical_observation` is never a proof. For `computational_certificate`, `rigor` is `heuristic`
(default), `interval_certified`, `exact_certified` or `formally_verified`; a heuristic one cannot be `proved`.

## Edge

For a possible application, record a `related_to` edge from the potential target to the
result it might use. Set `x_possible_application` to `proposed` and explain the connection in
`note`. MathLedger's Unlocks view can mark it explored or adopt it once the proof uses the result.

`{"id": "e-thm-a-gen-lem-b", "from": "thm-a", "kind": "generalizes", "to": "lem-b"}` reads
"thm-a generalizes lem-b". All four fields are required.

- Logical (take part in cycle and obligation analysis): depends_on, requires, reduces_to,
  uses_definition, proves (a `proof` record is one alternative route to its target).
- Relationships (cycles allowed): implies, generalizes, specializes, contradicts,
  provides_counterexample, supports_computationally, supersedes, related_to, blocks.

Prefer `depends_on` inside the record for ordinary dependencies.

## Task

```json
{"id": "task-tail", "title": "Prove the tail bound", "status": "active", "records": ["lem-tail-bound"],
 "assignee": "agent", "acceptance": [{"text": "Complete proof recorded", "done": false}],
 "progress": ["Reduced to the integral test."]}
```

`status`: backlog (default), active, blocked, completed, abandoned. `priority`: low, normal, high,
critical. Also: `objective`, `description`, `parent`, `depends_on[]`, `deliverables[]`, `results[]`
(records produced), `area`, `milestone`, `packet`, `strategy`, `tags[]`. Progress entries may be
strings or `{"at", "by", "note"}`.

## Experiment, reference, journal

- Experiment: `id`*, `title`*, `objective`, `rigor`, `language`, `sources[]`, `parameters{}`,
  `precision`, `seeds[]`, `outputs[]`, `environment{}`, `results`, `limitations`, `reproduce`, `records[]`.
  The application never runs experiments.
- Reference: `id`*, `title`*, `authors[]`, `year`, `venue`, `doi`, `arxiv`, `url`, `file`, `bibtex`, `notes`.
- Journal: `id`*, `title`*, `kind` (note, decision, interpretation), `at`, `author`, `body`, `records[]`.
  File changes are logged automatically; write entries only for reasoning and decisions.

The current research objective is `objectives[]` in `project.mathres`:
`{"title": "...", "record": "thm-main"}`.

## Documents and diagrams

`documents[]` in `project.mathres` lists files shown first in the Documents and Diagrams views:
`{"path": "docs/survey.md", "title": "...", "note": "...", "kind": "document" | "diagram", "tags": []}`.
Use `mathres doc mark PATH [--diagram] [--title T] [--note N] [--tag X]` and `mathres doc unmark PATH`
rather than editing the list by hand. Paths must be existing files inside the project; diagrams must be
images (png, jpg, gif, webp, bmp, svg). Files linked from records and images embedded in notes with
`![caption](path)` are listed automatically, so mark only what deserves to be found first.

## Notation

`x_notation[]` in `project.mathres` holds the project's symbols:
`{"name": "Escape potential", "tex": "G(c)", "aliases": "Green function, potential", "record": "def-potential"}`.
The app uses them for **Look up notation** and the math picker. Add, replace and remove entries with
`mathres notation add NAME TEX [--aliases A] [--record ID]`, `mathres notation remove NAME` and
`mathres notation list [QUERY]` instead of editing the file. A symbol may mean different things in
different notes, so give the defining record and keep names specific.

## Text

Markdown with `$inline$` and `$$display$$` LaTeX. Images in notes use `![caption](relative/path.png)`
and render in the app when the file is inside the project. Link records with `[[lem-tail-bound]]` or
`[[lem-tail-bound|the tail bound]]`. In JSON, escape backslashes (`\\frac`).

## Useful commands

`mathres context <id> --depth 1` prints a compact handoff, `mathres obligations --target <id>` the open
prerequisites, `mathres show <id>` one record, `mathres search "status:open tag:x"` a search. Every
command accepts `--json`. None uses a model or the network.
