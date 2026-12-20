# User guide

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

## Writing proofs

A record form and its typeset preview sit side by side. Longer proofs live in `.mathres/proofs/<id>.md`; *Write proof* creates the file
when you first save. Supported: Markdown, `$…$`, `$$…$$`, theorem-like environments (`\begin{theorem}[Title]`),
automatic equation numbers, `\label` and `\eqref`, tables, code, and `[[record-id]]` links. A formula that cannot be typeset is shown as
source with the reason.

Autosave runs after the pause set in *Project settings*; 0 turns it off.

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
