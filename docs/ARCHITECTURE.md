# Architecture

| Crate | Role |
|---|---|
| `mathres-core` | Everything about the data. No interface code |
| `mathres-cli` | `mathres`, a thin layer over core |
| `mathres-studio` | Desktop application (egui). Can be replaced without touching core |

## Core modules

| Module | Responsibility |
|---|---|
| `model`, `schema` | Record types; JSON Schemas generated from them |
| `fsx` | Confined paths, atomic conflict-checked writes, backups |
| `project` | Create, open, save, trash, migrate |
| `index` | In-memory view of all files; incremental updates; last valid versions |
| `sync` | File watching, three-way field merge |
| `graph` | Dependency analysis: support, cycles, layers, frontier |
| `insight`, `search`, `validate`, `context`, `snapshot` | Deterministic views over index and graph |
| `lean`, `verify` | Declaration scan, plans, Lean runs, signed evidence |
| `git` | Read-only log and diff |

## Data flow

```text
files ──watcher──▶ parse (worker thread) ──▶ Index ──▶ Analysis, statistics, diagnostics ──▶ views
  ▲                                                                                          │
  └───────────── atomic write, only if the file is still the version that was read ◀─────────┘
```

The index is rebuilt from files at every start. No database can get out of step with them. The interface thread never scans the project or analyses
the graph; it receives finished snapshots.

## Support of a result

Each claim is unresolved, conditional or unconditional. The value is the least fixpoint over its recorded requirements: all mandatory ones,
and one complete alternative if there are any. A claim therefore never supports itself through a cycle. Failed and abandoned routes do not count.

## Verification

`lake build` (or `lean` for a single file) runs first. A generated check file then prints the axioms and type of the exact declaration. Declaration
names are validated before they are placed in that file. Evidence stores hashes of the source, its local imports, the toolchain and the Lake
files, and is signed (HMAC-SHA256) with a key in the user's configuration directory. Evidence without a valid signature, or whose hashes no longer match,
does not count.

## Security

- Project files are untrusted input: size limits, path checks against traversal, links and junctions, and no execution of anything they contain.
- Lean runs need approval in a dialog or `--yes`. Programs are started directly, without a shell.
- Links in documents show their target before opening a browser.
- There is no networking code in this workspace. (Lake may download a project's own dependencies when *you* run verification.)
- Writes stay inside the project, except for exports you choose and settings in the configuration directory (`~/.config/mathres`,
  or `MATHRES_CONFIG_DIR`).

## Measured performance

Synthetic project with 10,000 records, 49,704 dependency edges and 3,334 proofs; Windows 10, 24 logical cores, release build, warm disk cache.
Run `cargo run --release -p mathres-core --example bench`.

| Operation | Average |
|---|---|
| Open: read, parse, index | 1,030 ms |
| Full dependency analysis | 31 ms |
| Validation | 27 ms |
| Obligations | 13 ms |
| Frontier of one target | 3.5 ms |
| Search | 1.6 ms |
| Context, depth 2 | 6.6 ms |
| Apply one external edit to the index | 4.0 ms |

Interface time per frame on the same project, without GPU time: dashboard 11 ms, library 9 ms, obligations 10 ms, graph 12 ms median (18 ms
worst). Frames are drawn only when something changes.

A real repository with 458,000 files (about 41,000 of them indexed sources) takes 3.5 s to open. Narrow `source_dirs` to reduce this.

## Tests

Core tests run on real temporary projects. Interface tests in `ui_tests.rs` run the actual application without a window, through its accessibility tree: every
view and record opens, edits reach the disk, conflicts are not overwritten, verification asks first, graph nodes can be dragged. Set `MATHRES_SHOTS=<dir>` to save pictures.
