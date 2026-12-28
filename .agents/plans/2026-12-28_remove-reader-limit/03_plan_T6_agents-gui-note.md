# T6 — Document the egui GUI layout gotchas in AGENTS.md (persistence reflection, user-accepted)

Source: the end-of-plan persistence reflection. The user explicitly accepted
documenting the egui 0.38 layout gotchas — learned the hard way across T4/T5 —
in `AGENTS.md` (permanent), rather than relying on the plan documents (which may
not be kept forever). This is a DOCS-ONLY change.

## Why it matters (the hard-won lesson)
T4's window-height fix was committed + reviewed but FAILED in the real app,
because of two non-obvious egui 0.38 behaviors that a simplified reproduction
missed (the faithful headless harness caught them; evidence in
03_plan_T5_assign-pane-height.md):
1. An `egui::Window` renders at its content's MIN size (`Area::end` →
   `content_ui.min_size()`), so `default_size` does NOT make it open tall.
2. `Ui::horizontal` allocates its child band only `spacing().interact_size.y`
   (20 px) tall, so a `ScrollArea` inside (auto_shrink default) collapses to its
   ~64 px floor no matter how tall the window is. `ui.horizontal_top` gives the
   band the full available height; `ui.set_max_width` on the wide column keeps
   the window inside the viewport.

## The change (docs-only, AGENTS.md)
Add a new section to `AGENTS.md` — suggest after the "Concurrency" section (both
are contributor gotchas). Suggested content (the developer may tighten the
wording but must keep both gotchas + the fixes accurate):

```markdown
## GUI layout (egui)

* An `egui::Window` renders at its content's min size (`Area::end` →
  `content_ui.min_size()`), so `default_size` does NOT make it open tall —
  floor the content height with `ui.set_min_height` instead.
* `Ui::horizontal` allocates its child band only `spacing().interact_size.y`
  (20 px in egui 0.38) tall, so a `ScrollArea` inside (auto_shrink default)
  collapses to its ~64 px floor no matter how tall the window is. Use
  `ui.horizontal_top` for two-column layouts (full available height), and cap
  the wide column with `ui.set_max_width` so the narrow column isn't starved.
* Verified against egui 0.38; re-check the egui registry source after an egui
  upgrade.
```

The note must STAND ALONE — do NOT reference the plan documents (that is the
whole point of putting it in AGENTS.md).

## Success check
- `git diff --name-only` → `AGENTS.md` only (docs-only; no code).
- The new section is well-formed markdown; both gotchas + the fixes are accurate
  (verified against egui 0.38 behavior; evidence in 03_plan_T5).
- `cargo fmt --all -- --check` clean (no Rust changed — expected trivially
  clean). The workspace test suite is UNAFFECTED (docs-only); a full `cargo
  test` run is NOT required for this task.
- Do NOT launch the GUI. Do NOT commit or stage.

## Boundaries
- `AGENTS.md` only. No code changes; no edits to other docs.