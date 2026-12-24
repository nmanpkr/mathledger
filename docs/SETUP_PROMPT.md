# Prompt: set up MathLedger in an existing research repository

Copy everything below the line into an AI coding agent (Claude Code, Codex or similar) started in the
root of your research repository. It sets up MathLedger and records the research you already have.
Read the agent's plan and its final report: it works from your files and can misjudge them.

---

Set up MathLedger in this repository and catch it up on the research that is already here. MathLedger
tracks mathematics as small JSON and Markdown files in `.mathres/`, and its `mathres` command-line tool
reads and writes them. Work only with files; nothing needs the desktop app open.

## 1. Set up

1. Check that `mathres --version` works. If not, stop and tell me.
2. If `project.mathres` is missing, run `mathres init --title "TITLE" --description "ONE LINE"` with a
   title and description taken from the README or main notes. If it exists, run `mathres status`.
3. If `AGENTS.md` already existed, `init` leaves it alone. Ask me before running `mathres agents`,
   which adds the MathLedger section to it.
4. Read `.mathres/AGENT_PROTOCOL.md` and the MathLedger section of `AGENTS.md`. Follow them.
5. Edit `project.mathres` only through the commands below, except for these fields, which you may set
   directly after reading the file again: `source_dirs` (only the folders with research, not build
   outputs or data dumps), `objectives` (`[{"title": "...", "record": "<id>"}]` for the main goal), and
   `lean` (`{"workspace": "<folder with lakefile>"}` if there is a Lean project).

## 2. Survey before writing

Read the README, notes, papers, Lean or other code, experiment folders and logs. Then show me a short
plan and wait for my answer: the main goal, the results you will record, what you will leave out, and
roughly how many records of each kind. Prefer fewer, accurate records to many guessed ones.

## 3. Record the research

- One record per real result: definitions, the main conjecture, theorems, lemmas, open questions,
  hypotheses the work depends on, counterexamples and obstructions. Use the project's own wording.
  Set `proof_file` to an existing note instead of copying it.
- `depends_on` lists only what a proof actually uses. Alternative routes to one goal go in `strategies`.
- Status: `proved` only where the repository contains a complete proof; `conditional` if it assumes
  something unproved; otherwise `open` or `in_progress`. Never claim formal verification. Link Lean
  declarations in `lean` with `"correspondence": "unreviewed"`. Only `mathres verify` establishes Lean status.
- Record failed approaches as `proof_strategy` records with `failed_approach` and a `failure` object.
  Do not delete or hide them.
- Numerical work becomes `experiment` records with an honest `rigor` (usually `heuristic`). The app never
  runs experiments, and neither should you unless I ask.
- Logs, audits, reviews and decisions become `journal` entries that link to the original file.
- Next steps become `task` records with acceptance criteria.
- Mark the documents worth reading first with `mathres doc mark PATH --note "..."`, and important
  figures with `mathres doc mark PATH --diagram --title "..." --tag TOPIC`.
- Register the main symbols with `mathres notation add NAME TEX --record <defining id>`.

## 4. Rules

- Never delete, move or rewrite my existing files. Write only inside `.mathres/` and `project.mathres`,
  plus `AGENTS.md` if I agree.
- Do not run project scripts, builds or experiments unless I ask. `mathres verify <id>` runs Lean; ask first.
- Do not commit, push or change `.gitignore`. Tell me if `.gitignore` hides `.mathres/` or `project.mathres`.
- Do not send repository content to any other service.

## 5. Finish

Run `mathres validate --json` and fix every error. Then report: what you recorded by kind, the main goal
and its open prerequisites (`mathres obligations --target <goal id>`), which statuses you were unsure
of, what you left out, and anything that needs my review. Then I will open the project in MathLedger.
