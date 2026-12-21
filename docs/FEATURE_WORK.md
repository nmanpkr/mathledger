# MathLedger feature work

## Implemented in this change

- **Share Project.** Stage a folder or ZIP with a valid MathLedger project. Offer required files only, everything eligible, and explicit file or folder selection. Include Lean, Python, C/C++, documents, scripts and inputs when selected or required by a ledger record. Review dependency reasons, staged validation, and privacy findings before export.
- **Insert Math.** Search built-in templates, project notation (names, aliases, TeX), and named records. Insert at the cursor, tab through template fields, and wrap selected text where a template has an expression slot.
- **Citation browser handoff.** Keep the external-link confirmation and launch the OS browser after confirmation. Report launch errors.
- **Search a passage.** Select text in a rendered passage or use the whole passage from its context menu. Search the project by overlap in meaningful terms and notation. Show the matching terms with results.
- **Reading view.** Render prose source without programming-language keyword colors. Highlight unambiguous project names and aliases as Inspector links.
- **What This Unlocks.** Save a readiness checkpoint and see newly ready routes, weakened support, and parked updates whose linked blocker is established. Preview the effect of treating a result as established.
- **Run-start readiness and impact paths.** Compare Unlocks against the state captured when a run began and trace weakened support back through its earlier recorded dependencies.
- **Agent unlock summary.** The CLI reports what established results unblock, their recorded connections, and leads from shared words or notation. It can compare against a run start or the shared checkpoint.
- **Versioned statement-to-Lean review.** Record a human decision and rationale against a specific informal statement and locally checked Lean type. The app flags reviews after changes.
- **Counterexample workbench.** Link a candidate to the claims it bears on and record the object, why the hypotheses hold, and the calculation that breaks the conclusion.
- **Math reading and entry.** Look up saved notation in a passage, preview and insert common Lean notation as editable TeX, and locate broken formulas with a repair for a single missing closing brace when the corrected formula parses.
- **Experiment replay.** Preview and run saved executable arguments, retain logs and output snapshots, and compare records before and after replay or across runs.
- **Run wrap-up and review.** Record an outcome, open issues, and the next step before stopping. Start a follow-up from a run or a parked update, inspect journal observations within a run, and turn an event into a note, task, open lemma, failed approach, or experiment with a link back to its source.
- **Compare checkpoints.** Compare two saved project states or a checkpoint against the current project.
- **Compare Git commits.** Compare committed ledger records, dependency fields, and attached proofs without changing the checkout.
- **Proof-gap tasks.** Capture a selected passage or source line as a task. Its source link looks for the saved excerpt when lines move, and a shared bundle includes the anchored document.
- **Literature annotations and bibliography.** Record a page, theorem, or equation with a note and optional direct URL. Copy a Markdown link back to that annotation, or export all references as a BibTeX bibliography.
- **Compare proof routes.** Compare two live strategies from a result's frontier. See shared and route-specific assumptions and obligations, nested choices, and verification status for required Lean-linked results.
- **Possible applications.** Record a proposed connection and its rationale in Unlocks, mark it explored, or explicitly adopt it as a proof dependency.
- **Reproduction recipes.** Record commands, working directories, inputs and expected results. Share Project includes required inputs and generates a scanned guide with experiment and Lean verification details.
- **Run change attribution.** Tag actual edits on individual run updates and review them alongside records created from those updates. The time-window journal observations remain available.
- **AI Handoff task queue.** Publish project-local Markdown tasks from the app, share a pickup prompt, and report work and verification through either the app or CLI. Updates are serialized, and the app checks the revision before writing.
- **Review an incoming bundle.** Compare an exported project folder or MathLedger ZIP against the local project by record ID. Inspect fields, attached proofs, and linked-file differences, then apply reviewed records and chosen file replacements.

- **Manuscript assembly.** Save an ordered outline with prose, ledger records, optional proofs, and figures. Export a LaTeX folder with record links, equation cross-references, and a bibliography for cited records.
