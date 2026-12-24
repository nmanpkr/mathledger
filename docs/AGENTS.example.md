# AGENTS.md

Example for a repository tracked with MathLedger. Replace this paragraph with your own project rules.

## MathLedger project records

This repository tracks its mathematics in `.mathres/` as small JSON and Markdown files. Read
`.mathres/AGENT_PROTOCOL.md` before your first edit there. Essentials:

- One record per file: `.mathres/nodes/<id>.json` needs `id`, `type`, `title`; put a proof in
  `.mathres/proofs/<id>.md`. Ids are permanent and unique across the project.
- `depends_on` lists every result a proof uses. Alternative routes go in `strategies`.
- Use `proved` only for a complete proof, `conditional` if it assumes something unproved.
- Keep failed attempts: `"type": "proof_strategy", "math_status": "failed_approach"` with a `failure`
  object saying what broke. A failed attempt does not make the target false.
- Formal verification status cannot be set by editing files. Run `mathres verify <id> --yes`.
- Update your task in `.mathres/tasks/<id>.json` (`status`, `progress`, `results`).
- For a substantive research session, find the active run with `mathres run list --json`.
  Use the run the researcher assigned, or start your own with `mathres run start --title "Goal"`.
  Log meaningful progress, blockers, and changes of direction as they happen with
  `mathres run log RUN_ID --title "Update" --actor "Your name"`. Use `--parent EVENT_ID`
  to branch from an earlier event, `--record RECORD_ID` to link evidence, and `--changed-record RECORD_ID`
  for each record the update actually changed.
  Stop only a run you started or were asked to close with `mathres run stop RUN_ID`.
  Use `--outcome`, `--open`, and `--next` to record the result, open issues, and next step.
  Use the CLI for updates so concurrent writers can safely share the run.
- When you write or find a document worth reading (a write-up, survey, paper or audit), mark it with
  `mathres doc mark PATH --note "one line"` so it appears in the app's Documents view. Mark a figure
  or diagram image with `mathres doc mark PATH --diagram --title "..." --tag TOPIC`. Marking never
  changes the file. `mathres doc list --json` (add `--diagrams`) shows what is listed.
- If you introduce or keep using a symbol, you may register it so the app can explain it:
  `mathres notation add "Escape potential" "G(c)" --aliases "Green function" --record def-potential`.
  Check `mathres notation list` first, and link the defining record when one exists.
- Leave generated summaries, indexes, layouts, and statistics to MathLedger. Do not edit `.mathres/verification/`,
  `layouts/`, `cache/` or `journal/events/`.
- Re-read a file right before changing it and preserve fields you do not know.
- Finish with `mathres validate --json`. Start with `mathres context <id>` to load what you need.
- Use `mathres summary --json` for current readiness and research leads. After proving a result,
  run `mathres summary --target RESULT_ID --json` to see its downstream routes, related records,
  and possible applications. Add `--since-run RUN_ID` to compare against the run's starting state
  or run `mathres summary --snapshot` for the complete current readiness snapshot.
  Treat suggestions based on shared wording or notation as leads and check the hypotheses before
  recording a proof dependency.
- For a saved experiment recipe, use `mathres replay ID` to inspect the command and inputs,
  `mathres replay ID --yes` to run it when authorized, and `mathres replay ID --history --json`
  to read previous attempts. Record numerical results as evidence.
- When asked to share the project, review the selected files and privacy findings first with
  Share Project or `mathres bundle TARGET --dry-run`. For field formats and bundles, see
  `.mathres/AGENT_PROTOCOL.md` and `mathres bundle --help`.

### AI Handoff task queue

Work only on the queue task you have been asked to pick up. Use `mathres agent-task list --status ready --json`
to find published tasks, then `mathres agent-task show ID --json` to read the objective, paths, constraints,
acceptance criteria, and latest revision. Run `mathres agent-task start ID --expect-revision N` before working.
Save code, tests, docs, and other deliverables in their normal project locations. Verify the work there.

When the criteria are met, run `mathres agent-task complete ID --work "path/to/change" --verified "Check and result"`.
Use `--follow-up` for optional work. If required work remains, use `mathres agent-task start ID --remaining "What is left"`
or `mathres agent-task block ID --remaining "What is blocked and why"`. Re-read the task and supply the latest
`--expect-revision N` when updating it. Use `--notes-file PATH` or pipe Markdown to `--notes-file -` for multiline
notes. The files in `agent-tasks/` contain the brief and update history. Update them through the app or CLI.
