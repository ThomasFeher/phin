# T7 - biggest-spendings categorical-axis labels: all 10 visible (horizontal), truncated (vertical)

Plan: [2026-12-26_gui-results-graphs](./03_plan.md) · Issue: #18 · Amendment: C6 (post-completion defect) · Status: ready

## User feedback (verbatim, post-acceptance defect report)

> In the biggest-spendings graph (both variants), only the first value — or the first 3 or 4 values — are labeled on the corresponding categorical axis; all the remaining axis labels are missing.

The user chose fix option **(b)** when offered: truncate the vertical-axis descriptions to a short form (full text stays in the hover). The horizontal variant needs no truncation (its labels fit vertically) — it only needs the thinning threshold lowered so all 10 paint. Decider: user (C6).

## Root cause (orchestrator diagnosis — verified against the egui_plot 0.39.0 source)

Two egui_plot behaviors combine against the biggest-spendings categorical axis (10 categories, `TOP_DEFAULT = 10`, core/src/technical/analyse_stats.rs:77):

1. **Mark de-duplication keeps the LARGEST step size** (`grid.rs:125-126`, inside `generate_marks`). The default spacer is `log_grid_spacer(10)` (`plot.rs:190`), which emits marks at three step sizes `[S, 10·S, 100·S]` (S = 1 for these ranges). The mark at **row 0** is a multiple of 1, 10 AND 100, so after de-dup it keeps `step_size = 100`. Rows 1–9 are produced only by the step-1 loop, so they keep `step_size = 1`.

2. **Label thinning** (`add_tick_labels`, `axis.rs:274-315`): a tick label is skipped when `spacing_in_points = dpos_dvalue × step.step_size` is `≤ label_spacing.min` (**20px on Y, 60px on X** — `axis.rs:91-94`), OR when `spacing_in_points < galley_size[axis]` (the label's own rendered width on X / height on Y — `axis.rs:308-310`).
   - Row 0: `step_size = 100` → enormous computed spacing → **always painted**. This is the user's "first value".
   - Rows 1–9: `step_size = 1` → spacing = the true category pitch ≈ 20px (horizontal Y) / ≈ 40–55px (vertical X, window-size dependent) → at or below the minimum → **hidden**.

Why only biggest-spendings shows this: it has the most categories (10), hence the tightest pitch. Cash flow (4 months) and the smaller category tables have a looser pitch and clear the threshold. (The exact count the user sees wobbles with window size — the "or 3 or 4" — but the mechanism is the same.)

## Current state (verified facts — re-verify before relying on them)

- egui_plot 0.39.0 source: `/home/tom/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/egui_plot-0.39.0/src/`.
- `draw_biggest_spendings` (gui/src/graph.rs:746):
  - **vertical** branch (`if toggled`, :760): categorical **x**-axis via `.x_axis_formatter(...)` (:769), money **y**-axis via `.y_axis_formatter(money_text)` (:780).
  - **horizontal** branch (`else`, :819): money **x**-axis via `.x_axis_formatter(money_text)` (:829), categorical **y**-axis via `.y_axis_formatter(...)` (:830).
  - Both categorical formatters use the same whole-in-range-coordinate guard: `coord.fract() == 0.0 && coord >= 0.0 && (coord as usize) < labels.len()` → `labels[coord]`, else empty string.
- `AxisHints` is ALREADY imported (gui/src/graph.rs:25) and `custom_y_axes` is ALREADY used by monthly-stats (gui/src/graph.rs:619-621, the D3=A dual axes) — this fix follows that established in-repo precedent.
- Axis-customization levers (Plot API): `custom_x_axes(Vec<AxisHints>)` (plot.rs:801), `custom_y_axes(Vec<AxisHints>)` (plot.rs:811); `AxisHints::new_x()` / `new_y()` (axis.rs:72,77), `.formatter(...)` (axis.rs:106), `.label_spacing(Rangef)` (axis.rs:161), `.tick_label_font(FontId)` (axis.rs:175). Default `label_spacing`: X `Rangef::new(60.0, 80.0)`, Y `Rangef::new(20.0, 30.0)` (axis.rs:91-94).
- The FULL description already appears in the bar hover (`biggest_spendings_hover`, via the element_formatter's cloned `hover_labels` Vec) — truncating the AXIS labels does not touch the hover.
- `GraphSpec.x_labels` carries the full descriptions (1:1 with kept rows). Truncation is a RENDERING concern only — do NOT change the spec extraction (`graph_spec_for`), the row order, or `date_labels`.

## Required changes

### 1. Horizontal variant (default): show all 10 description labels

The 10 descriptions fit vertically (~15px tall at a ~20px pitch); they are hidden only by the Y `label_spacing` threshold (rows 1–9 compute a ~20px spacing vs the 20px minimum).

Fix: replace the horizontal branch's `.y_axis_formatter(categorical)` (:830) with `.custom_y_axes(vec![AxisHints::new_y().label_spacing(<lowered Rangef>).formatter(categorical)])` so the thinning threshold drops below the ~20px pitch. Leave the money x-axis (`.x_axis_formatter(money_text)`, :829) untouched.

- Choose the `label_spacing` Rangef so the ~20px pitch is ABOVE `.min` (labels paint) and at/above `.max` (full opacity, `strength = remap_clamp(spacing, label_spacing, 0..=1)`). Starting point `Rangef::new(8.0, 16.0)` — TUNE against the measured pitch and justify the chosen values in the handoff.
- The labels must NOT overlap: ~20px pitch vs ~15px label height leaves a ~5px gap — verify visually.

Acceptance: horizontal mode shows all 10 descriptions on the y-axis, no overlap; the money x-axis is unchanged.

### 2. Vertical variant (alternate): truncate descriptions + show all 10

The ~130px-wide descriptions cannot fit the ~40–55px category pitch — egui_plot's galley check (`spacing < galley_size[X]`, axis.rs:308-310) hides them to prevent overlap, and tick labels cannot be rotated. Per the user's choice (b), truncate the axis descriptions.

Fix:
- Replace the vertical branch's `.x_axis_formatter(categorical)` (:769) with `.custom_x_axes(vec![AxisHints::new_x().label_spacing(<lowered Rangef>).formatter(truncated_categorical)])`. Leave the money y-axis (`.y_axis_formatter(money_text)`, :780) untouched.
- The truncated formatter: for each in-range whole coordinate, render the description truncated to a short form (first N `chars` + `…`); **UTF-8-safe** (`chars().count()` / `chars().take(n)` — never byte slicing; descriptions contain multi-byte chars like "ä"/"ü"). Fractional / out-of-range marks → empty string (keep the existing guard's else-branch).
- Choose N so the truncated label (INCLUDING the ellipsis) is NARROWER than the category pitch at the acceptance window size (860×640) — otherwise the galley check still hides it. Measure/verify empirically; report the final N and the measured pitch.
- Lower the X `label_spacing` so the pitch is above `.min` (the default 60px min hides a ~40–55px pitch). Starting point `Rangef::new(20.0, 40.0)` — tune + justify.
- The FULL descriptions stay in the hover (unchanged) and the in-bar date text (unchanged).

Acceptance: vertical mode shows all 10 (truncated) descriptions on the x-axis, no overlap; hovering a bar still shows the FULL description + money.

### 3. Truncation helper (testable)

Factor the truncation as a pure GUI-internal helper (e.g. `fn truncate_label(label: &str, max_chars: usize) -> String`) and pin it with a graph_headless test: UTF-8 multi-byte safety (a label of multi-byte chars truncates by char count, not bytes), no-op when the label is already short enough, ellipsis appended only when actually truncated. No public API change (the helper stays private to graph.rs / the test module).

### 4. Checklist (05_acceptance.md) — only if affected

If the variant-7 (horizontal) / variant-8 (vertical) expectations in 05_acceptance.md are contradicted by the new behavior (e.g. variant 8 now shows TRUNCATED axis descriptions), update just those lines to match + report the exact changes. You MAY edit this plan-dir file for this task only. If the checklist text remains accurate, leave it untouched and say so.

## Files

- gui/src/graph.rs (the two categorical-axis setups in `draw_biggest_spendings`; the truncation helper)
- gui/tests/graph_headless.rs (the truncation-helper test)
- 05_acceptance.md (ONLY if a variant-7/8 expectation changes)

## Success check

- `cargo test --workspace` (SERIAL — never two cargo-test invocations at once) green
- `cargo build` green; `cargo fmt --all -- --check` clean
- Both user-facing outcomes hold: horizontal shows all 10 FULL descriptions; vertical shows all 10 TRUNCATED descriptions; the bar hover still shows the full description + money in both modes
- **Visual verification:** launch `target/debug/phin-gui --data-dir=/tmp/phin-acceptance` (860×640), analyze "biggest spendings", capture BOTH variants (grim → plan-dir `shots/`, PrintScreen fallback). Drive the GUI with whatever input injection is available (check for ydotool/xdotool/hyprctl FIRST). If you cannot drive the GUI, say so explicitly in the handoff — the visual check is then deferred to the user. Do NOT claim a visual confirmation you did not perform.

## Review focus

- The root cause is correctly addressed (the `label_spacing` threshold for horizontal; the galley-width constraint + truncation for vertical), not merely papered over
- Horizontal: all 10 labels paint, no overlap, money axis untouched
- Vertical: truncation is UTF-8-safe; the truncated label fits the pitch (galley check passes); all 10 paint; hover still full
- No change to `GraphSpec` extraction / row order / the in-bar date text / the legend / plot ids / `graph_toggles`
- model.rs untouched (hygiene gate); no new dependencies; no protocol/CLI/TUI changes
- The checklist (if touched) matches the new behavior; no stale expectations left

## Out of scope

- Rotating the vertical x-axis labels (egui_plot does not support rotated tick labels; that would need custom rendering — not chosen)
- Truncating the horizontal variant (its labels fit — keep full descriptions)
- Raw minor-unit table display, graph persistence/export, new graph kinds, protocol changes
- Fixing anything a later visual run surfaces (that would be a further cycle)

## Handoff

Report exactly:

```
## Done
<every path you changed/created, one per line>
## Notes
<contradictions between this brief and reality, decisions made (ESPECIALLY the chosen label_spacing Rangef values, the truncation length N, and the measured category pitch), deviations — report, never adapt silently>
## Test evidence
<exact commands run + results (pass/fail counts); visual-verification status (screenshots captured, whether you drove the GUI, or explicitly deferred to the user)>
```