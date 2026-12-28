---
type: plan-task
title: Make the assign-window entries human-readable and the pane usable
id: T3
---
Plan: [03_plan.md](./03_plan.md)
# T3 - Make the assign-window entries human-readable and the pane usable

**Depends on:** - (independent rendering fix; the data it renders arrives thanks to T1)
**Provisional until:** -
**Size:** 1 file (gui/src/view.rs); ~5-15 LOC; no new tests (the user's visual acceptance is the gate).
**Why:** User acceptance feedback after T1/T2 (with screenshot 2026-12-28_phin.png): in the GUI assign-categories window the ~400 unclassified entries are "shown as hashes only, which is not discoverable at all for a human user", and "the window is very shallow, it should be higher for so many entries". Scout recon (run 01MAYK81DM4NGHMWKA4RTXDTBG/scout-gui2) established both are pure rendering issues in ONE file — the description data is fully available; the list pane is hard-capped at 240 px. The user approved folding this into the plan as T3 (decision I4); the frozen spec carries no GUI goal, so this approval is the scope authorization (amendment C3).
**Current state (verified at e72970f; scout cites):**
- Row label: each entry is one button labeled `"{id} | {date} | {amount} {currency} | {counterparty}"` — gui/src/view.rs:289-299 (`format!` :289-295, `ui.button(label)` :297). The `id` is a content hash: first 10 hex chars of SHA-256 (core/src/technical/id.rs:38-40) — hence the "hashes". The `description` is NOT in the row label; it is rendered only in the picked-entry detail pane (`ui.label(format!("description: {}", entry.description))` @ view.rs:313, pane view.rs:307-320).
- Data availability: the daemon emits all 6 columns incl. description (core/src/protocol/analysis_work.rs:1112-1128; doc/architecture/core-protocol.md:347-365); the GUI parses and stores it — `UnclassifiedRow.description` @ gui/src/model.rs:98-99 (struct :89-102), parsed from wire cell 4 in `unclassified_rows()` @ model.rs:153-200 (description :182-185), folded in `apply_event` @ model.rs:499-514, replaced via `set_unclassified_entries` @ model.rs:563-583. The id is used for picked-entry re-anchoring in `set_unclassified_entries` (:563-583) — the id MUST stay in the model/data; only the LABEL changes.
- Entries pane: wrapped in `egui::ScrollArea::vertical().max_height(240.0)` @ view.rs:285-286 — a hard 240 px cap for ~400 rows, independent of window resizing. The Window itself (`egui::Window::new("assign categories")` @ view.rs:272-275) has NO size constraints (no min/default/max size; resizable). Whole-GUI viewport is 860×640 px (gui/src/main.rs:453). `assign_window` spans view.rs:270-352.
**Already done / do not redo:** T1 (cap removal — the data now arrives), T2 (O(n) scan — the refetch per assignment is now cheap). Do not touch core/, cli/, tui/, proto/.
**Files:**
- Modify: gui/src/view.rs (row-label format :289-299, ScrollArea cap :285-286, Window builder :272-275 if sizing is set there)
- Read first: gui/src/view.rs:270-352 (assign_window); gui/src/model.rs:89-102 (UnclassifiedRow) + :563-583 (set_unclassified_entries — id anchoring, do not break); gui/src/main.rs:453 (viewport)
**Interfaces:**
- Consumes: nothing new (the description is already in `UnclassifiedRow`).
- Produces: nothing new public. No model/wire/protocol change; the id stays in the data (anchoring depends on it).
**Implementation brief:**
1. Row label: make each entry human-discoverable — show the description prominently (e.g. first, followed by the existing date/amount/currency/counterparty context). Drop the hash id from the LABEL (it is the "not discoverable" part; the id stays in the model for anchoring and in the detail pane). Descriptions run 150-300 chars: truncate the label's description to a sane width with an ellipsis so buttons stay reasonable — the FULL description remains visible in the picked-entry detail pane (view.rs:313). Exact format/truncation length is the developer's choice; keep it a single-line button label.
2. Entries pane height: remove or raise the hard 240 px cap so the list uses the window's available vertical space (egui available-height or a generous value); give the Window a sensible default size so it opens tall enough for many entries. Constraints: the window must fit the 860×640 viewport (do not exceed the screen); stay resizable; stay scrollable. Exact sizing is the developer's choice.
3. Do NOT change the model, the wire data, the id, or the picked-entry anchoring (`set_unclassified_entries` must keep working). The detail pane keeps showing the full description (layout consistency only if the height change requires it).
4. Do NOT launch the GUI on the user's live display (DISPLAY=:1) to verify — that is intrusive; rely on `cargo test --workspace` (the headless model tests must pass) + code soundness. If an existing headless render pattern (e.g. gui/tests/graph_headless.rs) trivially covers a smoke render, you may use it; otherwise do not build new render infrastructure.
5. ADD NO new tests — the label format is asserted nowhere (scout-gui2 grepped gui/tests); the user's visual acceptance is the gate (same pattern as T1's GUI acceptance).
6. Gates: `cargo fmt --all` (then `--check` clean); `cargo test --workspace` SERIALLY (never two cargo-test invocations at once — AGENTS.md); expect the test count UNCHANGED (785 passed / 0 failed — no new tests).
7. Commit (the ORCHESTRATOR does it, not you): heading `fix(gui): T3: show row descriptions and enlarge the entries pane` (≤72 chars); body notes the user's acceptance feedback (screenshot), the scout recon (rendering choice, not a data problem), and that the user's visual check follows the commit.
**Pinned decisions:** I4 (user approved T3 in-plan); the two issues are pure rendering (scout-gui2) — no data/protocol work; the per-assignment refetch (gui/src/model.rs:763-770) is OUT of scope (harmless post-T2; a candidate for a future GUI task).
**Edge cases / failure modes:**
- Long descriptions (150-300 chars) vs button width: truncation keeps the label single-line and reasonable; the full text lives in the detail pane.
- The window must not open larger than the 640 px-tall viewport; the entries pane + detail pane layout must stay coherent at the new height.
- `set_unclassified_entries` re-anchors the picked entry BY ID — the id field and its parsing must remain untouched (a model change here is scope creep).
- egui ScrollArea with the new height: vertical scrolling must still work for 400+ rows; no horizontal overflow from long labels (truncate).
- The model_headless / graph_headless tests must pass unchanged (no model change expected).
**Tests / acceptance criteria:**
- `cargo fmt --all -- --check` → clean.
- `cargo test --workspace` (serial) → all pass, count unchanged (785 / 0).
- User visual acceptance (post-commit, same as T1's GUI acceptance): open the assign-categories window on a multi-hundred-entry store — rows show human-readable descriptions (not hashes) and the entries pane is tall enough to be usable; the full description shows in the detail pane on pick.
**Success check:** `cargo fmt --all -- --check` clean AND `cargo test --workspace` passing (serial, count unchanged) AND the diff confined to gui/src/view.rs with the label + sizing changes above.
**Review focus:** (1) the label shows the description (human-discoverable) and drops the hash from the label only; (2) the id + model + anchoring untouched; (3) the 240 px cap removed/raised and the window sized sensibly within the 860×640 viewport; (4) long-description truncation (single-line, no horizontal overflow); (5) no new tests, no model/wire/core/cli/tui/proto changes, no GUI launched on the user's display; (6) fmt + workspace tests green.
**Out of scope:** the per-assignment full refetch (gui/src/model.rs:763-770, :776-795 — candidate for a future GUI task); model/wire/protocol changes; removing the id from the data; detail-pane behavior changes beyond layout consistency; any core/cli/tui/proto change; new render-test infrastructure.
**References:** scout run 01MAYK81DM4NGHMWKA4RTXDTBG/scout-gui2 (cites + scope estimates); user acceptance feedback + screenshot 2026-12-28_phin.png (2026-12-28); 04_impl.md decision I4 + amendment C3.