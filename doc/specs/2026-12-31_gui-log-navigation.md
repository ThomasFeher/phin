---
type: spec
title: GUI: tables block is height-capped and scrollable (#34)
status: frozen
---

Promoted-from: .agents/plans/2026-12-31_gui-log-navigation/00_spec.md (local scratch; frozen original; durable copy omits the Request (verbatim) section and restates the title as the wanted state)

# Spec

## Goal
The area that fills the complete visible area after using "assign categories" (per the user's screenshot: "the top most window (status window?)") must not swallow the whole window: it gets a fixed maximum height depending on the overall window height, everything else in the window stays visible, and oversized content scrolls.

## Desired behavior
- After "assign categories" (reportedly with very many transactions), the topmost area/window must not fill the complete visible area (user's screenshot + interview answer #1).
- That area has a fixed maximum height depending on the overall window height (user's interview answer #2, verbatim in Clarifications).
- All other elements of the window remain visible (ibid.).
- If the content is too much for that size, a scroll bar appears (ibid.).

## Acceptance direction
- Manual repro of the reported case (user's interview answer #3, verbatim in Clarifications).
- Headless model test covering the behavior (ibid.; the repo already gates the GUI model headlessly — gui/tests/model_headless.rs).
- Test data that reproduces the case must be created (ibid.: "we should also create some test data that reproduces that case").

## Non-goals
- Issue #35 "GUI: Filter entries in 'assign categories' window" — confirmed by the user as out of scope (interview answer #4).
- Nothing else stated by the user.

## Constraints & tradeoff priorities
- Cross-cutting scope is acceptable — even required — when the bug is cross-cutting: "If it is a cross-cutting bug, then it should be fixed entirely." (interview answer #5, verbatim in Clarifications).
- Scan-identified hard constraints that bear on any fix (facts, not user statements): the shared renderer `cli/src/render.rs` feeds CLI, TUI and GUI and its output shapes are pinned by tests against `core-protocol.md` examples; a frozen spec (`doc/specs/2026-12-25_gui-progress-bar.md`, D2-A) pins the GUI dropping `Event::Progress` lines; the GUI model must stay toolkit-free/I-O-free (headless gate test); the protocol has no pagination for `list-unclassified` (whole table in one `result`, core-protocol.md:190, 347-365, 481-488).

## Initial scan (facts that shaped the interview)
- [scout] The GUI event log is `UiModel.events: Vec<String>` — unbounded, oldest-first, no cap/clear/pagination anywhere in gui/ — gui/src/model.rs:333; lines pushed by `UiModel::apply_event` via the shared renderer — gui/src/model.rs:375-412.
- [scout] The events-log block already renders inside `egui::ScrollArea::vertical().max_height(320.0)`, one `ui.label` per line — gui/src/view.rs:112-119; present since the first GUI commit (6e6440a, 2026-12-04), i.e. before the issue was filed (2026-12-30).
- [scout] The "assign categories" window: button at gui/src/view.rs:87-89 → `inputs.assign_open`; `assign_window` at gui/src/view.rs:278-386 with `default_size([800,580])` (:284); its entries list is an uncapped `ScrollArea` commented "NO height cap (T3)" (gui/src/view.rs:305), one `ui.button` per entry row.
- [scout] AGENTS.md (project instructions): an `egui::Window` renders at its content's min size (`Area::end` → `content_ui.min_size()`), so `default_size` does NOT keep it small — a directly relevant layout gotcha for a window that "fills the complete visible area".
- [scout] The shared renderer `cli::render::render_result` decodes `tables` only for `cmd == "analyze"` (cli/src/render.rs:167-216, :171-174); under any other command a table is rendered via `value_text` as full compact JSON on ONE log line (cli/src/render.rs:256-265).
- [scout] `run_list_unclassified` (core/src/protocol/analysis_work.rs:1057+) emits `progress` frames (trimmed from the GUI log) plus ONE `result` carrying the FULL unclassified table; core-protocol.md:481-488 (fixed by issue #27, 2026-12-28) states frames carry no protocol maximum and `list-unclassified` answers every unclassified transaction in one `result` however large the store — the 64 KiB reader limit was removed (commit 5a6a866).
- [scout] TUI precedent: `TuiApp.log` capped at `LOG_MAX_LINES = 10_000` drop-oldest (tui/src/app.rs:185, :230-235) with PageUp/PageDown scrollback (tui/src/app.rs:118-120, :189-195); the GUI has no equivalent cap or scroll keys.
- [scout] Frozen spec `doc/specs/2026-12-25_gui-progress-bar.md:40` (D2-A): GUI drops ALL `Event::Progress` lines from the event log (status rewrite unchanged) — pinned by test gui/tests/model_headless.rs:353; architecture.md:244: interfaces "contain no financial logic; they only map user actions to commands and events to screen".
- [scout] Headless gate: `model_module_does_not_import_eframe` — gui/tests/model_headless.rs:1000-1030 forbids `egui`/`eframe`/I/O in gui/src/model.rs; existing log-line tests at :105 (`events_render_into_log`) and :353 (progress trim).
- [scout] Nothing in the last ~40 commits touches GUI log/navigation; sibling issue #35 (filed 2 min after #34, open) is the separate filter-entries task; no in-flight work on #34 besides this (empty) plan directory.
- UNVERIFIED — which area actually fills the viewport in the user's screenshot: the scout's map of gui/src/view.rs lists no "status window"; candidates are the floating `assign_window` (gui/src/view.rs:278-386) or another overlay. Would be verified by correlating the screenshot with the view/window stack and by reproducing the flow (the screenshot itself could not be machine-interpreted — no image-capable model configured).
- UNVERIFIED — the exact growth mechanism in the user's session (giant single result line vs. accumulation of many lines vs. uncapped window content): the issue has 0 comments and no repro; the giant-single-line mechanism (render_result for non-`analyze` commands) is plausible but unconfirmed against the user's build. SUPERSEDED IN PART by the user's addendum above: the observed content is a formatted multi-line table dump, which does not match the compact-JSON single-line rendering the scout attributed to non-`analyze` results — the actual GUI rendering path must be reconciled with cli/src/render.rs:171-174, :256-265.
- UNVERIFIED — whether the user ran current main when taking the screenshot (the issue's literal "no scrollbar / fills the window" does not match main's capped 320 px log ScrollArea).

## Open assumptions (for targeted research in /plan)
- The area filling the viewport is the topmost floating window after "assign categories" — prime candidate: the `assign_window` egui::Window (gui/src/view.rs:278-386), whose uncapped entries-list ScrollArea (view.rs:305) can grow the window to the content's min size per the AGENTS.md egui gotcha; the user's "status window?" guess is plausibly just the dump's first line (`status: done`, user addendum) rather than a distinct window — no such window appears in the scout's view.rs map. To confirm: identify which window/area renders the `status/affected/tables/...` result dump and reproduce the flow.
- The user's addendum shows a formatted multi-line table dump (status/affected/tables/unclassified/header/451 rows) — reconcile which renderer produces that exact output in the GUI (D4 shared renderer? a different path?) given the scout's finding that non-`analyze` tables render as compact JSON on one line (cli/src/render.rs:171-174, :256-265), and what `affected: 451` counts (e.g. `list-unclassified` rows after one assignment).
- "Fixed maximum height depending on the overall window height": whether "the overall window" means the floating window itself or the app's main window/viewport is not decided by the user; the plan must settle it (the user's observable requirement — other elements stay visible, scrollbar on overflow — is fixed either way).
- Whether the root cause is GUI-local (view.rs layout) or cross-cutting (shared renderer / protocol-level result size) determines the fix scope under the user's rule "fix entirely if cross-cutting"; the plan must identify the root cause first.
- Whether the giant-single-line JSON rendering of non-`analyze` table results (cli/src/render.rs:171-174, :256-265) is part of this bug or a separate concern.
- What test data shape reproduces the case (transaction count, store fixture location/conventions) — the repo's existing test fixtures and the headless-gate conventions must be checked.

## Clarifications
- "Symptom reality-check. Current main's log already sits in a capped scroll area ... Did you see this on the current build, and what is the real problem to fix — (a) unreadable giant single log lines, (b) unbounded total log growth, (c) both, or (d) something else you actually observed?" -> "I've made a screenshot directly after assigning one element to a category: /home/tom/Pictures/Screenshots/2026-12-31_phin.png . It seems it is actually not the log window but the top most window (status window?) that fills the complete visible area."
- "Desired behavior. After 'assign categories' with many transactions, what should the log do?" -> "The area should have a fixed maximum height depending on the overall window height, so that all other elements of the window are still visible. If the content is too much for that size there should be a scroll bar."
- "Acceptance direction. How will we know it's done?" -> "manua repro and headless model test. we should also create some test data that reproduces that case."
- "Non-goals. Sibling issue #35 ... confirmed out of scope?" -> "confirmed out of scope."
- "Constraints & tradeoff priorities. ... GUI-local fix only, or is a cross-cutting renderer/core change acceptable?" -> "If it is a cross-cutting bug, then it should be fixed entirely."

## Gate amendments

The decisions gate (02_decisions.md, D1-D6, all answered by the user) amended this spec as follows. These amendments are part of the frozen spec; it is never edited again.

- D1 (cap mechanism): "Desired behavior" is settled as a height-derived cap — the tables block's scroll area gets `max_height` as a fraction of the main window's available height at the block's position (default factor 0.35, floor 120 px), so the cap grows/shrinks with the window and oversized content scrolls. (Answer: A)
- D2 (`last_tables` capture): the every-result `last_tables` capture (gui/src/model.rs:450-457) is gated to `analyze` results. Behavior change beyond the size fix: after "assign categories" the tables block keeps showing the last analyze result (or stays empty) instead of being overwritten by the refreshed full unclassified table. Automatic re-analysis after a mutating action is a possible future extension and is OUT OF SCOPE for this plan. (Answer: B)
- D3 (companion scope): no companion hardening in this plan — the unbounded `UiModel.events` Vec (its DISPLAY is already capped at 320 px) and the shared renderer's one-line compact-JSON shape for non-`analyze` table results are NOT changed; if wanted they become separate issues. User rationale: the log window may be removed later anyway; it is not something the user needs to see by default. (Answer: A)
- D4 ("all other elements remain visible"): the guarantee holds whenever the window is tall enough for the fixed content (~610-650 px including the 320 px events log); the default 860x640 window is already tight with zero table rows — a pre-existing condition, out of scope (the panels will be reworked later). (Answer: A)
- D5 (headless test + test data): acceptance is met by in-test generated ~451-row wire data (via the existing `unclassified_result` helper; no fixture files) plus a pure cap-formula unit test; the real scroll-area wiring/pixels are verified by the post-merge manual repro, not headlessly. (Answer: A)
- D6 (checkpoint): no plan checkpoint — the plan runs fully unattended. The "Acceptance direction" manual repro is deferred to post-implementation (post-merge) user verification, not a pause inside the plan. (Answer: B)

## Assumption resolutions (settled by research)

The spec's "Open assumptions" and the three UNVERIFIED initial-scan items, resolved by 01_research.md (scouts S1-S7, HEAD `de48c71`); genuinely-unverified items stay marked.

- "The area filling the viewport is the topmost floating window — prime candidate: `assign_window`" → REFUTED. The filling area is the MAIN window's CentralPanel `draw_tables` block (gui/src/view.rs:434-533), fed by the every-result `last_tables` capture (gui/src/model.rs:450-457). The assign window is bounded per egui source and its desc-first entry labels do not match the screenshot's id-first header. (S1/S3/S4/S6)
- "Reconcile which renderer produces the formatted multi-line table dump" → the dump is the CentralPanel's own widgets, not one renderer output: `status: done` = status label (view.rs:25); `affected: 451` = affected label (view.rs:52-56, from the set-category result); `tables` / `unclassified` / header / rows = `draw_tables` (view.rs:446-470) with pipe-joined cells (gui/src/graph.rs:356-374). The compact-JSON single-line path (cli/src/render.rs:256-265) is only the events-log line, not the screenshot content. (S3)
- "What 'the overall window height' refers to" → the MAIN native window (the tables block lives in its CentralPanel); the cap is a fraction of `Ui::available_height()` at the block's position (D1). (S6)
- "Root cause GUI-local vs. cross-cutting" → GUI-LOCAL. The shared renderer and the protocol are pinned and are NOT the cause (core-protocol.md:481-488 — no frame maximum; cli/src/render.rs tests pin the output shapes). The user's "fix entirely if cross-cutting" rule is not triggered. (S4)
- "Whether the giant-single-line JSON rendering is part of this bug" → NO. The events-log display is already capped (320 px) and the JSON line is height-bounded with horizontal scroll; it is not the screenshot content. Excluded from this plan by D3-A. (S4)
- "What test data shape reproduces the case" → in-test generated ~451-row wire rows fed via the existing `unclassified_result(rows_json)` helper (gui/tests/model_headless.rs:728); no store/daemon/fixture needed (gui tests are strictly headless; testdata/ is generated, 22 rows, read-only). (S5; D5-A)
- UNVERIFIED (kept, non-blocking): the exact binary the user ran is unrecorded — but ANY build since 2026-12-04 reproduces via `draw_tables` (uncapped since introduction, 6e6440a), so the fix targets current main regardless. Also UNVERIFIED (non-blocking): assign_window runtime sizing at 451 entries (code path bounded per egui source; not the culprit); whether egui clips vs draws off-screen for CentralPanel overflow (moot once the block is capped).

## Handoff
Status: ready
Next: ./01_research.md
Open questions for planning: (1) identify the exact area/window that renders the `status: done / affected: 451 / tables / unclassified / ...` dump the user observed ("status window?" guess vs. `assign_window` candidate vs. log block) and confirm against current main; (2) root cause: GUI-local layout vs. cross-cutting renderer/protocol behavior, which decides fix scope under the user's "fix entirely" rule — including reconciling the observed formatted table dump with cli/src/render.rs:171-174, :256-265; (3) settle what "the overall window height" refers to for the fixed max height; (4) design the reproducing test data and where it lives per repo conventions.