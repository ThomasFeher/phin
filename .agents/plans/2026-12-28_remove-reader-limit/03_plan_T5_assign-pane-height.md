# T5 — Actually make the entries pane tall (follow-up to T4; faithful-harness-verified)

Source: the user re-checked T4 (71b2d0c) with a FRESHLY REBUILT binary — the
entries pane is STILL 3-4 rows (~64 px). T4's `ui.set_min_height(540.0)` floor
raised the window (~588 px, the user's "a bit higher") but did NOT make the pane
tall. A faithful headless harness on the REAL code (scout-t5) reproduced the bug
and found the root cause + a verified fix.

## Root cause (egui 0.38 — scout-t5, faithful harness on the real code)
`Ui::horizontal` allocates its child band only `spacing().interact_size.y` =
**20 px tall** (egui `ui.rs:2638-2641`; `interact_size = vec2(40,20)` at
`style/spacing.rs:122`). The entries `ScrollArea` lives inside that 20 px band;
with `auto_shrink` default `[true,true]` it shrinks to its ~64 px floor
(available ≈ 0) and never requests more. T4's content min-height floor raises
the WINDOW (`Area::end` → `state.size = content_ui.min_size()`, `area.rs:739`)
but NOT the band — the extra ~480 px is empty space BELOW the 20 px band. Stable
equilibrium; the pane never grows. (Secondary: the left ScrollArea's
auto_shrink WIDTH starves the detail column, ballooning the window past the
viewport — the extract harness measured 1014×989/3277.)

## The fix (verified headlessly by scout-t5 on the REAL code; two edits, gui/src/view.rs)
1. **view.rs:290** — change `ui.horizontal(|ui| {` to `ui.horizontal_top(|ui| {`.
   `horizontal_top` gives the child band the FULL available height (egui
   `ui.rs:2601` `initial_size = available_size_before_wrap()`), so the entries
   `ScrollArea` gets the window's vertical space instead of a 20 px band.
2. Add **`ui.set_max_width(400.0);`** as the FIRST statement inside the left
   `ui.vertical(|ui| {` (view.rs:291), before `ui.label("unclassified entries");`.
   This caps the entries-pane width so the detail column is not width-starved
   (which would balloon the window past the 860 px viewport).

Keep `ui.set_min_height(540.0)` (view.rs:289) — near-redundant now but harmless
(minimal diff). Keep `.default_size([800.0, 580.0])`.

## Verified result (scout-t5 headless harness, real code, 400 entries, 860×640)
- Window **828×589** — fits the 860×640 viewport (was 959.8+ wide, clipped),
  stable from frame 0.
- Entries pane **400×520** (was 846×64): ~9-13 entries visible (was 2-3); long
  lists scroll (verified: wheel events scroll 22396 px of content through the
  520 px viewport).
- Detail pane unchanged.
- (cap=412 also measured: window 846×589 = exactly 860, pane 412×520. Use 400 —
  the verified primary value, with viewport margin.)

## Trade-offs (note in the commit body + tell the user)
- **~9-13 rows, not ~20:** a single-line row needs ~627-835 px (data-dependent)
  + the detail column + margins, which exceeds the 860 px viewport — so with the
  detail pane present, rows wrap to 2-3 lines and ~9-13 fit in the 520 px pane.
  (If the user's real labels are narrower than the harness's, rows may stay
  single-line → more rows.)
- The 400 cap is a tuned constant: keep `cap + detail column + margins ≤ 860`
  (≲400-416 measured). Narrower real labels → more rows at the same cap.
- The window still cannot be dragged shorter than ~589 px (T4's 540 floor —
  pre-existing).
- `horizontal_top` top-aligns the two columns (vs `horizontal`'s centered) —
  appropriate here.

## Success check
- `cargo fmt --all -- --check` clean.
- `cargo test --workspace` serial: 785 passed / 0 failed / 4 ignored (count
  unchanged — no new tests; rendering is verified by the scout's faithful harness
  + the user's visual check, not a repo test).
- Diff confined to `gui/src/view.rs` (two edits: `horizontal`→`horizontal_top`,
  +1 `set_max_width` line).
- Do NOT launch the GUI on DISPLAY=:1; the user re-checks visually after commit.

## Boundaries
- No changes to model/wire/core/cli/proto; no refetch changes; no new tests.
- Exactly the two edits above; do not "improve" anything else.