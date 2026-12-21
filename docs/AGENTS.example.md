# AGENTS.md

Example for a repository tracked with MathResearch Studio. Replace this paragraph with your own project rules.

## MathResearch project records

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
- Do not write summaries, indexes, layouts or statistics, and do not edit `.mathres/verification/`,
  `layouts/`, `cache/` or `journal/events/`.
- Re-read a file right before changing it and preserve fields you do not know.
- Finish with `mathres validate --json`. Start with `mathres context <id>` to load what you need.
