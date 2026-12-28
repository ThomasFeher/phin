# T4 — Assign-window height floor (follow-up to T3, user-reported)

Source: user post-commit visual check of T3 (9a77b6a): the description-leading
labels are confirmed working; the window is "still too shallow, it seems to not
have changed." Diagnosis (scout `scout-t4`, headless-verified against egui
0.38): the rendered window rect IS the content's min size (`Area::end` →
`state.size = Some(content_ui.min_size())`, egui `area.rs:739`), so
`Window::default_size` never reaches the rendered rect — the assign window
auto-sizes to its content's min height (~353 px measured), and the entries
`ScrollArea`'s `auto_shrink` keeps the content's min-height contribution
small. T3's cap removal was inert (the 240 px cap was never the binding
constraint) and `default_size` is height-inert.

## Goal
Make the assign-categories window open tall (≈589 px, filling the 860×640
viewport) with a tall entries pane (~500 px, ~20 rows) and working scrolling
for long lists.

## Change (one line, gui/src/view.rs)
In the assign window's content closure — first statement after
`.show(ui, |ui| {` (view.rs:288-289), before `ui.horizontal` — add:

```rust
ui.set_min_height(540.0);
```

Verified headless (egui 0.38, /tmp harness): window opens 873×589; entries
`ScrollArea` 846×500; content taller than 500 scrolls; 300 long-label entries
same 891×589 / 846×500. Equivalent variant: `set_min_height(520.0)` on the
left `ui.vertical` (view.rs:290) — same result; prefer the content-closure
form (a single floor for the whole window).

Keep `.default_size([800, 580])` (harmless; still seeds the ~800-px width fill
for short/empty content). Do NOT "fix" it via `ScrollArea::max_height` (a cap —
wrong direction; proven inert) or `auto_shrink([true, false])` (proven no-op for
this symptom).

Trade-off (note in the commit body): the window then cannot be dragged shorter
than ~589 px (content min-height floor); enlarging still works.

Width: content-driven (~873 px with description-leading rows); egui clamps to
the available area. Width is NOT the user's complaint — do not change it.

## Success check
- `cargo fmt --all -- --check` clean.
- `cargo test --workspace` serial: 785 passed / 0 failed / 4 ignored (count
  unchanged — no new tests; the fix is a one-line layout change verified by the
  scout's headless harness + the user's visual check, not a repo test).
- Diff confined to `gui/src/view.rs` (+1 line).
- Do NOT launch the GUI on DISPLAY=:1 (the user's live session); the user
  re-checks visually after commit.

## Boundaries
- No changes to model/wire/core/cli/proto; no refetch changes; no new tests.
- One-line change only.