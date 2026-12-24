# MathLedger

A native desktop workspace for mathematical research: statements, proofs, dependencies, failed approaches,
tasks, experiments and Lean verification, stored as small text files next to your own sources.

- **Local and offline.** No account, API key, telemetry or network access. Nothing in the application calls a language model.
- **Files are the source of truth.** External agents and scripts take part by reading and writing JSON and Markdown. They never need the window to be open.
- **Same records for people and agents.** Everything an agent can write has a form in the application.
- **Verification is earned.** Formal status is derived from Lean runs on your machine; writing "verified" in a file has no effect.
- **Your notes, readable.** Markdown notes render with math and images. A Documents view and a Diagrams view list the files
  you or an agent mark, and project notation explains symbols on demand.
- **Built for long material.** Files with millions of lines, such as large Lean developments, stream from disk and open read-only,
  with go-to-line and background search.

![Dependency graph](docs/images/graph.png)

## Build and run

You need [Rust](https://rustup.rs) 1.95 or newer. Lean (through `elan`) is needed only for verification, git only for the history tab.

The desktop app has been tested on Windows 10 and verified to launch on Linux.

### Linux

On Debian or Ubuntu, install the native build dependencies:

```sh
sudo apt install build-essential pkg-config libxkbcommon-dev libwayland-dev libx11-dev libgl1-mesa-dev
```

For file dialogs, install `xdg-desktop-portal` and a portal backend for your desktop environment.

```sh
sh ./build.sh
sh ./run.sh examples/collatz-demo
./target/release/mathres -p examples/collatz-demo validate
```

### Windows

Close the application before rebuilding so Cargo can replace the executable.

```powershell
.\build.bat
.\run.bat examples\collatz-demo
```

The build scripts compile the desktop app and CLI. The run scripts build the desktop app if needed and open it.
Omit the project argument to open the start screen, or pass a project directory or `project.mathres` file.

On either platform, you can install both programs on your `PATH`:

```text
cargo install --locked --path crates/mathres-studio
cargo install --locked --path crates/mathres-cli
```

## Start a project

In the application choose *New project…* and pick a directory, or run `mathres init --title "My project"` there. An existing
Lean, Rust or Python repository is fine: only `project.mathres` and `.mathres/` are added, plus `AGENTS.md` if none exists.
An existing `AGENTS.md` is changed only if you ask for it.

In a large repository, set *Project settings → Source directories* to the folders you care about. Hidden folders, build
outputs and installed packages are always skipped.

Commit `project.mathres` and `.mathres/` to version control and ignore `.mathres/cache/`.

### Let an AI agent set it up

To bring an existing research repository into MathLedger, give an AI coding agent the prompt in
[docs/SETUP_PROMPT.md](docs/SETUP_PROMPT.md). It initializes the project, surveys your files, shows you a plan, and then
records definitions, results, open questions, failed approaches, experiments, tasks, documents, diagrams and notation,
following the rules in `AGENTS.md`. It never marks anything as formally verified and does not change your own files.

## Documentation

| | |
|---|---|
| [User guide](docs/USER_GUIDE.md) | The tabs, editing, conflicts, shortcuts |
| [Working with AI agents](docs/AI_INTEROPERABILITY.md) | How an agent joins in, with minimal token use |
| [Example AGENTS.md](docs/AGENTS.example.md) | Ready to copy |
| [Setup prompt](docs/SETUP_PROMPT.md) | For an AI agent to set up a project and record existing work |
| [Command line](docs/CLI.md) | `mathres` reference |
| [File formats](docs/SCHEMAS.md) | Records and [JSON Schemas](docs/schemas) |
| [Architecture](docs/ARCHITECTURE.md) | Crates, data flow, security, measured performance |
| [Known limitations](docs/KNOWN_LIMITATIONS.md) and [roadmap](docs/ROADMAP.md) | |

`examples/collatz-demo` is a synthetic project, labelled as such, that uses every record type.

## Release builds

The **Build release archives** workflow runs on pushes to `main` and can also be started manually from **Actions**.
It tests and builds the workspace on Windows and Ubuntu, then uploads a Windows x64 ZIP and a Linux x64
`.tar.gz`. Each archive contains the desktop app, the CLI, and both license texts. The Linux build targets Ubuntu 22.04 or compatible x64 systems.

Download the artifacts from the workflow run, extract the release archives from the artifact downloads, and attach
the ZIP and `.tar.gz` to a GitHub release for the commit that produced them.

## Tests

```text
cargo test --workspace --locked
```

Tests that run real Lean are skipped by default:

```text
cargo test --workspace --locked -- --include-ignored --skip large_project
```

## Contributors

- [nmanpkr](https://github.com/nmanpkr)
- [Claude](https://github.com/claude) by Anthropic and [Codex](https://github.com/codex) by OpenAI contributed through AI-assisted coding and documentation.

## License

MathLedger is available under the [MIT License](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), at your option.
