# User guide

## AI Handoff task queue

In **AI Handoff → Task queue**, create a task with its title, objective, relevant paths,
constraints, and acceptance criteria. **Publish task** puts it in Ready and saves Markdown
under `agent-tasks/`. **Copy agent prompt** gives you a prompt to share when you choose.
Use **Context handoff** to return to the existing export workflow.
Choose **Create task from handoff** there to prefill a task title and attach the current context.
Add the objective and acceptance criteria, then publish when the task is ready for pickup.

Choose a task to review its updates or change its status. The app refreshes CLI updates
while the queue is open. Completing from the app asks you to confirm the acceptance
criteria. **Update project AGENTS.md** refreshes the managed MathLedger instructions in an
existing project.

## Counterexamples

Use **Counterexample** in a claim’s Inspector to start a candidate with that claim linked.
In the **Counterexample workbench**, add any other target claims and record the candidate
object, why the hypotheses hold, and the calculation that breaks the conclusion. The candidate
appears in the targets’ research links and obligations. Recording it does not update their status.

## The window

The bar on the left opens the main tabs. Next to it is the explorer (records by type or area) or search. Tabs can be dragged,
split and closed. The inspector shows the selected record, and the console shows file changes and Lean output. Each project remembers its
arrangement, and *View → Workspace layout* saves named ones.

Right-click a tab to close tabs to its left, to its right, or all other tabs in the same group.

| Keys | Action |
|---|---|
| Ctrl+P | Command palette: commands, records, filters |
| Ctrl+N / Ctrl+S | New record / save all |
| Ctrl+Shift+F | Search |
| Ctrl+1 … Ctrl+9 | Main tabs |
| Ctrl+B / Ctrl+J | Side panel / console |
| Alt+Left / Alt+Right | Previous / next record |
| F5 | Rescan files |

Click a record to inspect it and double-click to edit it.

## Four separate statuses

| Status | Set by | Meaning |
|---|---|---|
| Mathematical | you | open, conditional, proved, failed approach, … |
| Formal | derived | what Lean checked on this machine |
| Review | you | whether a person checked it |
| Workflow | you | backlog, active, done, … |

"Proved" and "verified" are never mixed. A proved result whose prerequisites are open is shown as resting on open prerequisites.

## Dependency graph

Arrows point from a prerequisite to what uses it. Solid lines are required, long dashes belong to one of several alternative
routes, and short dashes are research relations without logical force.

- Drag the background to pan, use the wheel to zoom, and drag nodes to place them.
- Shift+drag selects a box; Ctrl+click adds to the selection.
- Drag from a node's right handle to another node to create an edge. Click an edge to inspect or remove it.
- *Layered* is the topological arrangement; *By area* draws one block per research area, which can be collapsed.
- *Focus* shows only the neighbourhood of the selection. The filter uses the same syntax as search.
- Use the *View* menu to keep several named views with their own positions and filters.

## Milestones

Open **Milestones** in the left toolbar for dated research highlights and links to the underlying records.
**+ New milestone** creates a journal entry with the `milestone` tag. Add that tag to any existing journal entry
to include it in the Milestones tab.

## Runs and daily activity

Open **Runs**, choose **New run**, enter a title and optional description, then choose **Start run**.
Use **Log update** to record work as it happens. Use **Branch from here** on an earlier event to track
a new approach. An update can link an existing record by ID. Select an earlier run from the run
picker to review its timeline. **Stop run** closes the log. Lean checks and external agents have
their own execution controls.

**Daily Activity** shows run starts, stops, and updates across the project on the selected local
calendar date. Click a run title to open its timeline. While either view is open, CLI updates appear
within about a second. For shared runs, give the agent the run ID displayed in the desktop app.

Fill in **Wrap-up** before stopping to record the outcome, outstanding work, and where to pick up.
Use **Create from update** to turn a timeline entry into a journal note, task, open lemma,
failed approach, or experiment. **Open source update** in the Inspector jumps back to its origin.
When logging an update, list **Changed record IDs** to attribute those specific edits to the run.
Review those reports and records created from updates under **Changes attributed to this run**.
On a stopped run, **Start follow-up** can use that next step as the new run description. An update
can also name the record that blocks it. **Unlocks** surfaces parked updates whose blocker has
become established and shows newly ready routes after you set a readiness checkpoint.
Use **Compare against** in Unlocks to select the start of a recorded run. Under
**Support weakened**, expand **Earlier dependency path** to see a recorded path
to a prerequisite whose support dropped, including withdrawn or removed results.
Use `mathres summary --target RESULT_ID --json` to give an agent the result's unlocks,
recorded relationships, and possible leads ranked by shared terms. Add `--since-run RUN_ID`
for a comparison against the beginning of that run.
Use **View → Compare Checkpoints** to compare saved claims, dependencies, proofs and status with
another checkpoint or with the current project.
Expand **Compare Git commits** there to see record fields, dependency changes and attached
proof changes between two committed states. MathLedger reads the commit contents without
switching branches or checking either commit out.
Open a result’s **Frontier** and expand **Compare proof routes** to compare two live strategies.
The view shows shared assumptions and obligations above the two routes, including nested choices
and the verification status of required Lean-linked results.
Under **Unlocks → Possible applications**, propose a connection between a result and a potential
target with your rationale. A proposal is a research relation. Use **Mark explored** to record
that it was investigated, or **Adopt as proof dependency** once the target’s proof uses the result.

## Writing proofs

A record form and its typeset preview sit side by side. Longer proofs live in `.mathres/proofs/<id>.md`; *Write proof* creates the file
when you first save. Supported: Markdown, `$…$`, `$$…$$`, theorem-like environments (`\begin{theorem}[Title]`),
automatic equation numbers, `\label` and `\eqref`, tables, code, and `[[record-id]]` links. A formula that cannot be typeset is shown as
source with the reason.

Autosave runs after the pause set in *Project settings*; 0 turns it off.

Choose **Insert Math**, or start a query such as **[sum** in a Markdown field. The picker searches
templates, project notation, and records by name. Project notation expands to TeX, and a project
record inserts a link. Matching records with math in their statements also preview their first
displayed equation, or their first inline formula. Choose **Insert formula** to copy its TeX.
Use Tab to move through template fields. Define notation in
**Project settings → Project notation**. Give an entry a record ID to connect it to the Inspector.

In a prose reading tab, select text and right-click **Find related to selection**. Search can
also start from a rendered paragraph or equation. Results show shared terms from project records
and text files. Click a highlighted project name to inspect it.
Markdown notes open **Rendered**, with math, tables and images; choose **Text** to see the file as
written. Images use `![caption](path)` relative to the note and must be inside the project.

**Documents** in the left bar lists the files the project has marked, then files linked from records,
and on request every other note. **Diagrams** shows marked images as thumbnails, then images used in
notes and records. Mark a file with ☆, or choose **+ Add documents…** / **+ Add diagrams…** to pick files;
a file from outside the project is copied into `docs/` or `docs/diagrams/` first, never overwriting
anything. Agents mark files with `mathres doc mark PATH` (add `--diagram` for an image). Marks are kept
in `documents` in `project.mathres`; marking never changes the file.

The launch screen shows your six most recent projects as cards with their title and when you last
opened them. Right-click a card to choose its icon or remove it from the list. Icons and dates are
stored per user, not in the project.

Large files open in a streamed, read-only view that reads only the visible lines, so files with
millions of lines stay responsive. It has **Go to line** and a **Find** that searches the file on
disk in the background. **Project settings → Large files** chooses **Automatic** (stream files over
the size set there, 8 MB by default), **Always**, or **Off**. Each tab can switch with **Stream** or
**Load whole**. Files over 32 MB are always streamed. To change a streamed file, select a line, set how many lines to
include, and choose **Edit lines** (or double-click a line). Changed lines are marked until you choose
**Save**, which writes a new copy of the file by streaming everything else, so memory use stays small
at any size. Saving refuses if the file changed on disk meanwhile. The new file is written next to the old one
and swapped in only when complete, so a failed save leaves the original intact; no backup copy is
kept, so use Git to undo. Lines over 16 KB cannot be edited in the app.
Right-click a rendered formula or selected passage and choose **Look up notation** to see
matching project symbols and open their linked definitions.
In an editor, **Paste Lean notation** converts common Lean symbols to editable TeX and
previews the result before insertion. If a formula fails to render, use the diagnostic to
select it in the editor. A missing closing brace can be repaired when the resulting formula parses.
Use **Create proof-gap task** from the reading tab’s context menu to save the selected passage
or current line as an actionable task. The task’s source link finds the excerpt again if it moves.

Edit a **Reference** and choose **+ Annotation** to record a page, theorem, or equation. Add a
direct URL when one is available. **Copy annotation link** gives you a Markdown link that opens
the saved annotation from a proof. **Export bibliography** in References saves a BibTeX file
from the project’s references, preserving supplied entries and generating entries from metadata
where needed.

## Share a project

Open **Project → Share Project** and select **Required files only**, **Everything**, or pick
specific files and folders. Required files show what depends on them. Choose a folder or ZIP
destination outside the source project, then **Stage and scan**. The app checks that the staged
project opens and shows potential credentials and files that need manual review. Exclude optional
files and stage the selection again as needed. The bundle contains the MathLedger project and
its selected research files. Lean validation still needs the configured toolchain and dependencies.

Use **Reproduction recipe** on a mathematical record or experiment to record a command,
working directory, expected output, and input files. Share Project collects those inputs
and writes the recipes, experiment parameters and seeds, and Lean verification commands into
the bundle’s guide. The guide is included in the privacy scan.

For in-app replay, add the executable and each argument as separate rows in the experiment’s
recipe. Open **Experiments → Experiment replay**, review the command and working directory, then
choose **Run this command**. Replay history records input hashes, parameters, seeds, output
hashes, small text previews, and logs. Compare a replay with another replay or its own before
state. The program runs in the recorded working directory and can write to the project.

Expand **Review an incoming bundle** in Share Project and select an exported project folder
or a ZIP created by MathLedger. The comparison shows local-only,
incoming-only, and changed records with side-by-side field values and attached-proof change
markers. Apply an incoming record individually from its expanded comparison. MathLedger
checks both versions again and copies attached proof text to its own file. Linked files
that are new come with the record. To replace a differing local linked file, select the
replacement checkbox for that file first. Apply missing referenced records first.

## When files change underneath you

Changes made by agents or other editors appear within about a second. If the same record is open with unsaved edits, saving stops
and a red banner offers *Merge both* (field by field), *Use the version on disk* or *Keep my version*. Replaced versions are
backed up in `.mathres/cache/backups`. If a file becomes invalid, the last valid version stays visible and the problem is listed in Diagnostics.

Deleted records move to `.mathres/trash`.

## Obligations

The tab lists unresolved claims, most depended-upon first. Choose an objective to see its *frontier*: what every route needs, and then
the choices, where completing one route is enough. The list covers recorded prerequisites only; finishing it proves the target
only if a complete proof from them is recorded.

## Lean

1. In *Project settings*, enable the Lean workspace.
2. Add the declaration name to a record.
3. Press *Verify*. The exact commands are shown, and nothing runs until you approve them.

For a file outside the Lake source directory, *Verify* checks a temporary copy using the configured workspace's Lean
environment. The original file stays in place. For imports outside Lake's build, compile the dependencies and add their
output directories under **Project → Project settings… → Lean → Additional Lean import directories**.
These paths are relative to the project root and are saved in `project.mathres`. Verification adds them to `LEAN_PATH`.

Click a line in the read-only Lean viewer to see the nearest declaration, linked records, and saved verification details
in the Inspector.

Building a Lean project executes code from that project. Approve only projects you trust.

`Verified` means the declaration compiled without `sorry` and uses only Lean's standard axioms. Other axioms give
*Verified with additional assumptions*. A change to a source, an import or the toolchain makes the result *Stale*. Whether
the Lean statement says the same as the informal one is for you to judge: the Verification tab shows both and records your decision.

## Experiments

Shows recorded parameters, results and output files: CSV as table and scatter plot, JSON, PNG or JPEG images, and text. Nothing is ever run
from this tab.

## AI handoff

Choose records, depth, detail and a size limit, then copy or export the text. Save a checkpoint to include only later changes
next time. The token figure is characters divided by four, a rough guide. Nothing is sent anywhere.
## Manuscript

Open **Project → Manuscript** to assemble a paper. Add sections in Markdown, select ledger records by ID or from the current selection, and add project-relative PNG, JPEG, or PDF figures. Records can include their attached proofs. Reorder the items and save the outline to keep editing it later.

Choose an export location and a new folder name, then select **Export LaTeX**. The folder contains `manuscript.tex`, any cited references in `references.bib`, and copies of the figures. Included record links become LaTeX cross-references. Equation labels are scoped to their section or record.
