# Working with AI agents

An agent needs only file access. It does not need the application, a server or an API, and the application never contacts an agent.

## Setup

`mathres init` writes `.mathres/AGENT_PROTOCOL.md` (about 2,000 tokens, read once) and, if the repository has none, `AGENTS.md`
with a short section pointing to it. For an existing `AGENTS.md`, run `mathres agents` or use *Project → AGENTS.md integration…*.
Only the text between the MathRES markers is replaced. [AGENTS.example.md](AGENTS.example.md) can be copied by hand.

## A typical session

```text
mathres context task-tail-bound            load the task, its records and direct dependencies
…edit .mathres/nodes/lem-tail-bound.json and .mathres/proofs/lem-tail-bound.md…
mathres task update task-tail-bound --note "Bound recorded" --by agent
mathres validate --json                    fix anything reported
```

Without the CLI, an agent reads and writes the same files. An open window picks up the changes by itself.

## Keeping token use low

- One small file per record: load only what the task names.
- `depends_on` ids are enough to decide what to open next.
- `mathres context` defaults to statements and proof *paths*. Ask for text with `--full-proofs`.
- `--max-chars` drops whole sections, lowest priority first, and lists what was left out. Statements are never cut in half.
- `mathres checkpoint NAME`, then later `mathres context --since NAME`, gives only what changed.
- Agents should not write summaries, indexes or statistics. Those are computed locally.

## What an agent cannot do

- **Set formal status.** Extra fields such as `formal_status` are ignored and reported. Evidence files count only with a signature made by
  `mathres verify` on this machine. See the limits of this in [Known limitations](KNOWN_LIMITATIONS.md).
- **Trigger execution.** Commands in records, such as `reproduce`, are displayed and never run. `mathres verify` without `--yes`
  prints its plan and exits with code 3.
- **Overwrite your unsaved edits.** You are asked to resolve the conflict.

## Recording failures

Keep failed approaches. Use `"type": "proof_strategy"`, `"math_status": "failed_approach"` and a `failure` object. `kind: "attempt_failed"` means the
attempt broke; `kind: "impossibility"` means the method is known not to work. Neither changes the status of the target.
