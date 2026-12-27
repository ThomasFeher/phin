---
type: plan-task
title: Docs — architecture.md GUI section + model.rs module doc
id: T4
---
Plan: [03_plan.md](./03_plan.md)
# T4 - Docs — architecture.md GUI section + model.rs module doc

**Depends on:** T3
**Provisional until:** -
**Size:** 2 files, ~40-80 LOC of doc text (no production code); brief ~700 tokens.
**Why:** AGENTS.md:3-7 makes doc/architecture/architecture.md the source of truth, requires asking the user before changing it, and requires keeping it up to date; adding egui_plot + graph behavior is an architecture-relevant GUI change (D6). The model.rs module doc currently claims tables are "shown by the view as plain rows — the GUI does NOT re-render tables specially" (model.rs:16-18), which becomes false; it must be corrected (view.rs:5-6 was already corrected in T2). Precedent: commit e7cbeae landed a GUI feature WITH an architecture.md paragraph (01_research.md H).
**Current state (verified):**
- architecture.md:416-420 — "## GUI toolkit: egui" section (Status: accepted): "The GUI process uses `egui` (immediate mode, pure Rust, no system toolchain fight), because Linux is the main target but Windows and macOS must stay possible without a second toolchain. Cost: the GUI does not look native on any desktop." — names only egui; no plotting crate recorded.
- architecture.md:242-244 — GUI paragraph: "…The GUI import row offers an egui-drawn file/directory browser that fills the path — no native dialog, no new dependency." — the "no new dependency" phrase is scoped to the import-row browser (01_research.md H).
- architecture.md contains NO dependency-edge statement and NO analyze-tables rendering statement (01_research.md H); architecture.md is NOT doc-test-pinned (no test reads it — 01_research.md H); core-protocol.md/plugin-protocol.md ARE pinned via `<!-- test-example id=… -->` markers — this task must not touch them.
- gui/src/model.rs:16-18 — "an `analyze` result's `tables` are kept as they arrived on the wire ([`serde_json::Value`], shown by the view as plain rows — the GUI does NOT re-render tables specially)". Hygiene gate (model_headless.rs:1015-1024): model.rs source must not contain "eframe","egui","std::fs","std::io","std::env","std::net","std::process","std::path" — so the corrected comment must NOT name the plotting crate ("egui_plot" contains "egui"); say "the view's plotting crate" instead.
**Already done / do not redo:** view.rs module doc (fixed in T2); the feature itself (T1-T3); protocol docs (no wire change → no edits needed).
**Files:**
- Modify: `doc/architecture/architecture.md` (new paragraph in the "## GUI toolkit: egui" section, after :420)
- Modify: `gui/src/model.rs` (module doc :16-18 region only)
- Read first: `doc/architecture/architecture.md:242-244,416-420`, `gui/src/model.rs:1-35`
**Interfaces:**
- Consumes: the implemented behavior (T1-T3) and the D1/D2/D6 answers.
- Produces: doc text only.
**Implementation brief:**
1. architecture.md — append a paragraph to the "## GUI toolkit: egui" section (D6=A approved; wording below):
   "Analyze results are additionally rendered as graphs beside the tables, using the `egui_plot` plotting crate — the version-matched companion of the pinned egui line (added to the GUI's dependency set; the GUI still contains no financial logic). Each known table — the four built-in analyses plus the in-repo analysis plugin's expense-count — has a default graph type and one toggle type, switched by a per-table toggle; the toggle is UI state held by the GUI's model, session-only. Money on axes and tooltips is formatted by core's canonical money formatter (`core::domain::money::print`), reached through a direct GUI→core dependency for value types and rendering helpers — no transport or daemon logic, the same boundary the TUI's core dependency records. Tables from unknown analyses stay plain rows. Graphs are display-only: no protocol or wire change, no persistence or export."
   (D2=C wording above; keep the paragraph truthful to the implemented path.)
2. model.rs:16-18 — correct the doc comment: tables are kept as they arrived on the wire and shown by the view as plain rows; for tables whose wire shape matches a known analysis, the view additionally draws a graph beside them (graph type is session UI state in `Inputs`). Do NOT write any forbidden substring (no "egui"/"egui_plot"/"std::…" tokens).
3. Verify: `cargo fmt --all -- --check` clean; `cargo test --workspace` SERIAL green (doc-example tests unaffected — no protocol doc touched; hygiene gate must still pass); confirm the new architecture.md paragraph is present and the model.rs comment no longer claims "does NOT re-render tables specially".
**Pinned decisions:** D6=A — architecture.md GUI-section update approved; drafted wording above (money clause names the D2=C path).
**Edge cases / failure modes:** do not add `<!-- test-example -->` markers (architecture.md is unpinned; markers would imply test coverage that does not exist); do not edit core-protocol.md/plugin-protocol.md/data-files.md (pinned / out of scope); keep the paragraph inside the existing "## GUI toolkit: egui" section (Status: accepted) rather than inventing a new section.
**Tests / acceptance criteria:** `cargo fmt --all -- --check` clean; `cargo test --workspace` (serial) green; the architecture.md GUI paragraph present (grep for "egui_plot" in doc/architecture/architecture.md → 1 hit); model.rs comment updated (grep "does NOT re-render tables specially" in gui/src/model.rs → 0 hits); hygiene gate test passes.
**Success check:** `cargo fmt --all -- --check` && `cargo test --workspace` (serial) green, with the two doc locations updated as specified.
**Review focus:** wording matches the IMPLEMENTED behavior (D1 version, D2 formatter path, D4 placement if mentioned); model.rs comment substring-safe; no protocol-doc changes; paragraph placed in the accepted GUI-toolkit section.
**Out of scope:** protocol/interface docs; README; code behavior; the spec file (frozen separately at the gate).
**References:** 01_research.md section H; AGENTS.md:3-7; doc/architecture/architecture.md:242-244,416-420; gui/src/model.rs:16-18.