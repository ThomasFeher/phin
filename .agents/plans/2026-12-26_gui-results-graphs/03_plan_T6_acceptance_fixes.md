# T6 - acceptance fixes: bar/legend order, vertical date text, reset-view button, fresh view on analysis switch

Plan: [2026-12-26_gui-results-graphs](./03_plan.md) · Issue: #18 · Amendment: C5 (after T5 checkpoint) · Status: ready

## User feedback (verbatim, T5 acceptance run)

> changes: 1. In the cashflow bargraph the sequence of the bars for each table row and the sequence of the legend entries differ, but they should be equal. Looks like that is an issue for all bargraphs. 2. In the vertical bars graph "biggest spendings" the date is not visible. 3. We need a button to reset the scaling to the default, otherwise you can get lost when scrolling inside the graph and no bars or lines are visible anymore. Then the user has no clue where to scroll to. 4. When switching to a different analysis type the position in the graph is not reset but stays as it was in the previous analysis, which can lead to empty graphs.

The user's feedback overrides the frozen spec where they conflict (item 2 supersedes the T3 brief's "date text belongs to the default horizontal variant only" note; item 3 adds a control that was not in the plan). Decider: user (C5).

## Current state (verified facts — re-verify before relying on them)

- egui_plot 0.39.0 source: `/home/tom/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/egui_plot-0.39.0/src/`.
- Legend ordering: `overlays/legend.rs:289-291` sorts entries alphabetically **unless** `config.follow_insertion_order` — `if !config.follow_insertion_order { entries.sort_by(|a, b| a.name.cmp(&b.name)); }`. The builder `Legend::follow_insertion_order(bool)` exists at `overlays/legend.rs:128`.
- Grouped bars are placed in series (wire-column) order via offsets in `draw_line_or_grouped_bars` (gui/src/graph.rs ~500-520) → visual left-to-right bar order = series order, but the legend renders alphabetical → mismatch (user item 1).
- Date text is drawn in the horizontal branch of `draw_biggest_spendings` only (gui/src/graph.rs:787-810: `.horizontal()` chart + the `Text::new("", PlotPoint::new(amount / 2.0, row as f64), date)` loop). The vertical branch (`BarChart::new` at gui/src/graph.rs:748, no `.horizontal()`) has NO date text (user item 2).
- `Plot::reset()` exists (`plot.rs:706-707`, sets `reset: true`); `load_or_init_memory` (`plot.rs:908` `if self.reset {`) rebuilds `PlotMemory` with `default_auto_bounds` + a fresh transform. Double-click reset already exists by default (`allow_double_click_reset` default true, `plot.rs:156,333,1034-1035`) — the user asked for a discoverable BUTTON.
- Plot ids are positional: `format!("graph-{index}")` (gui/src/view.rs:457). egui_plot stores the transform per plot id in egui memory (`memory.rs:69-73` load/store) → the transform survives analysis switches → stale view on new data (user item 4).
- `GraphKind` derives `Debug` (gui/src/graph.rs:47) → usable in `format!("{:?}")`.
- View state split: `gui/src/model.rs` holds `Inputs` (hygiene gate forbids eframe/egui/std::* substrings in model.rs); `gui/src/view.rs` is immediate-mode UI. The mode toggle button and the `draw_graph` call are in the SAME closure/frame (view.rs:440-460) → a frame-local variable can carry a one-shot flag without touching `Inputs`.

## Required changes

### 1. Bar order == legend order (all grouped-bar variants)

Root cause: alphabetical legend sort vs series-order bars (see Current state).

Fix: `Legend::default().follow_insertion_order(true)` at ALL FOUR `Legend::default()` sites in gui/src/graph.rs (~459, ~572, ~724, ~762 — the line and bar variants). Result: legend = insertion order = series order = bar left-to-right order, preserving the table-column correspondence (income, expense, net[, balance]).

Side effect (intended, note it in the handoff): line-chart legends also switch from alphabetical to series order — consistent with the bars and with the table columns; the user did not complain about lines, but one consistent rule is the sane outcome.

Acceptance: for every bar variant, the left-to-right bar order within a slot equals the legend entry order (series order). Verify against the egui_plot source (legend.rs:128, :289-291), not from memory.

### 2. Date text in biggest-spendings vertical mode

The vertical (alternate) branch of `draw_biggest_spendings` (gui/src/graph.rs:748, no `.horizontal()`) must show each kept row's date as text, mirroring the horizontal construction transposed:

- vertical bar spans y ∈ `[amount, 0]` at x = row → midpoint text at `PlotPoint::new(row as f64, amount / 2.0)`.
- Same pattern as the horizontal loop: `Text::new("", point, date.as_str()).anchor(Align2::CENTER_CENTER).id(format!("date-{row}"))` — EMPTY name (legend filters empty names) + explicit id (unique within the plot).
- A row WITHOUT a plottable amount gets no bar and NO text (module value semantics — never a 0 point).
- Text wider than a bar may visually overflow — accepted edge case (T3 brief).

This supersedes the T3 brief's "date text belongs to the default horizontal variant only" note per the user's feedback (C5). Update the T5 checklist's variant-8 expectation accordingly (see Checklist update).

Acceptance: vertical mode shows each kept row's date as text at the bar midpoint; the empty-name + `.id` pattern keeps them out of the legend.

### 3. Reset-view button

The user gets lost after scroll/zoom and needs a visible way back to default framing.

Fix:
- gui/src/view.rs, graph column (next to the mode toggle, ~440-460): a frame-local `let mut reset_view = false;`; `if ui.small_button("reset view").clicked() { reset_view = true; }`; pass the flag to `graph::draw_graph(ui, id, &spec, toggled, reset_view)`.
- gui/src/graph.rs `draw_graph`: add a `reset: bool` parameter; when true, append `.reset()` to the `Plot` builder chain (plot.rs:706-707 → :908 rebuilds memory with default bounds + fresh transform). One frame with `reset=true` → default view; subsequent frames persist from there (immediate-mode one-shot, same rule as the toggle button — never per frame without a click).
- Do NOT add an `Inputs` field unless genuinely unavoidable — the button and `draw_graph` are in the same closure/frame, so a local variable suffices. If you do touch model.rs, the substring hygiene gate applies (no eframe/egui/std::* substrings).
- Leave the built-in double-click reset alone (it exists, default on); the button adds discoverability — that is the user's explicit ask.

Acceptance: after zooming/panning a graph (scroll wheel), clicking "reset view" returns that graph to default framing. The button appears next to the mode toggle for every known table with a graph; clicking it does not change the mode toggle state.

### 4. Fresh view when switching analysis type

Root cause: positional plot ids (`graph-{index}`) → egui_plot memory (transform) keyed by id survives the analysis switch → new data renders under the previous analysis's view → can look empty.

Fix: include a stable per-table identity in the plot id: `format!("graph-{index}-{:?}", spec.kind)` (GraphKind derives Debug, graph.rs:47). Different analysis → different kind → different id → fresh memory → default view.

- Mode toggle keeps the SAME id (view persists across line↔bar within a table — intended; the user's complaint was about switching analyses).
- `inputs.graph_toggles` stays POSITIONAL (unchanged — the user did not ask to change toggle semantics).
- Index still disambiguates same-kind tables at different positions.
- Note in the handoff: switching back to a previous analysis may restore that table's OWN previous view (per-id memory) — acceptable; the reset button covers manual recovery.

Acceptance: analyze cashflow → zoom/pan → switch the drop-down to another analysis → analyze → the graph shows default framing (no stale position). The mode toggle still preserves the view within a table.

## Checklist update (05_acceptance.md — part of this task)

Update the acceptance checklist to match the new behavior so the user's re-run does not flag stale expectations:

- Bar variants (2, 4, 6, 10): legend entries appear in TABLE-COLUMN order (income, expense, net[, balance]) — not alphabetical; bar order within a slot equals the legend order.
- Variant 8 (biggest spendings vertical): date text is now VISIBLE (replace the current "no date text" expectation with the actual placement: text at the bar midpoint).
- Add a reset-view check: per variant or as a cross-cutting check — zoom/pan a graph, click "reset view", verify default framing returns.
- Cross-cutting: switching to a different analysis and re-analyzing shows the graph in default framing (no stale position from the previous analysis).
- Keep the three "axes as in variant N" pointers axes-ONLY with explicit hover clauses (review cycles 1-2 requirement); if you touch those lines, preserve that rule.

Report the exact checklist changes in your handoff.

## Files

- gui/src/graph.rs (legend order, vertical date text, `draw_graph` reset parameter)
- gui/src/view.rs (reset-view button, plot id with kind)
- 05_acceptance.md (checklist update — you MAY edit this plan-dir file for this task only)
- gui/tests/graph_headless.rs (only if you factor a pure helper worth pinning, e.g. the plot-id construction)

## Success check

- `cargo test --workspace` (SERIAL — never two cargo-test invocations at once) green
- `cargo build` green; `cargo fmt --all -- --check` clean
- All four user items implemented per the acceptance criteria above
- 05_acceptance.md updated to match the new behavior; handoff reports the exact changes
- Visual confirmation is the user's T5 re-run — NOT this task's gate

## Review focus

- Bar order == legend order in ALL grouped-bar variants (verify against egui_plot source: legend.rs:128 `follow_insertion_order`, :289-291 conditional sort)
- Date text in vertical mode: empty name + `.id` (legend-excluded), midpoint placement, no-text-for-missing-value
- Reset button: frame-local one-shot (no per-frame state), `.reset()` applied only when clicked, toggle state untouched, double-click reset untouched
- Plot id includes the kind; mode toggle preserves the view; `graph_toggles` unchanged
- model.rs substring-safe (hygiene gate) if touched at all
- Checklist updated consistently; no stale expectations left; the three axes-only pointers preserved
- No scope creep: no new graph kinds, no protocol changes, no CLI/TUI changes, no raw-minor-unit table fixes

## Out of scope

- Raw minor-unit table display (known, out of scope)
- Graph persistence/export, new graph kinds, protocol changes
- Fixing anything the user's re-run surfaces (that would be a further cycle)

## Handoff

Report exactly:

```
## Done
<every path you changed/created, one per line>
## Notes
<contradictions between this brief and reality, decisions made, deviations — report, never adapt silently>
## Test evidence
<exact commands run + results (pass/fail counts)>
```