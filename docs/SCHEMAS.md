# File formats

Schema version 1. Machine-readable JSON Schemas are in [schemas/](schemas); regenerate them with `mathres schema --out docs/schemas`.
The field-by-field description that agents read is [AGENT_PROTOCOL.md](../crates/mathres-core/assets/AGENT_PROTOCOL.md); it is tested
against the parser.

| Path | Schema | Written by |
|---|---|---|
| `project.mathres` | [manifest](schemas/manifest.schema.json) | anyone |
| `.mathres/nodes/<id>.json` | [node](schemas/node.schema.json) | anyone |
| `.mathres/proofs/<id>.md` | Markdown with LaTeX | anyone |
| `.mathres/edges/<id>.json` | [edge](schemas/edge.schema.json) | anyone |
| `.mathres/tasks/<id>.json` | [task](schemas/task.schema.json) | anyone |
| `.mathres/experiments/<id>.json` | [experiment](schemas/experiment.schema.json) | anyone |
| `.mathres/references/<id>.json` | [reference](schemas/reference.schema.json) | anyone |
| `.mathres/journal/<id>.json` | [journal](schemas/journal.schema.json) | anyone |
| `.mathres/verification/<id>.json` | [verification](schemas/verification.schema.json) | verification only |
| `.mathres/journal/events/`, `layouts/`, `checkpoints/` | internal | application |
| `.mathres/cache/`, `trash/` | backups and deleted files | application |

## Rules

- Ids are unique across all kinds, permanent, and match `[A-Za-z0-9._-]+`. With duplicates, the first path wins and an error is reported.
- Only `id`, `title` and the kind's few required fields are needed. Empty fields are omitted on saving.
- Unknown fields are preserved and reported. Names starting with `x_` are yours and are never reported.
- A dependency is logical if it comes from `depends_on`, `strategies`, or an edge of kind `depends_on`, `requires`, `reduces_to`,
  `uses_definition` or `proves`. Circular mandatory dependencies are errors; cycles through alternatives are warnings; other
  edges may form cycles.
- Formal status never appears in a record. It is derived from `verification/`.

## Versions

`schema_version` in the manifest is checked on opening. Older projects are upgraded only after you agree, and the originals are kept in
`.mathres/cache/`. Projects from a newer version are refused instead of being damaged.
