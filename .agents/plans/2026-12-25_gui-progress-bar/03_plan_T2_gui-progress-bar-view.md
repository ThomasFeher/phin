---
type: plan-task
title: GUI ProgressBar widget + shared label renderer
id: T2
---
Plan: [03_plan.md](./03_plan.md)
# T2 - GUI ProgressBar widget + shared label renderer

**Depends on:** T1
**Provisional until:** - (the B1 review barrier sits *after* this task — see `## Timeline` in 03_plan.md; it does not make T2 provisional)
**Size:** 2 files, ~40-70 production LOC, ~800-token brief — one deliverable: the visible bar.
**Why:** T1 retains the fraction headlessly; this puts the real egui widget on screen below the status line with the spec'd label, reusing the pinned MiB renderer instead of re-implementing it.
**Current state (verified):**
- `view::draw(ui,&UiModel,&mut Inputs,&str)` (`gui/src/view.rs:20`): status label `status: {}` at `:22`, then pending (`:23-25`), affected, tables, verb rows, `events` ScrollArea (`:86-93`). `model.busy` currently unused in view.
- egui 0.38.0 `ProgressBar` (vendored `progress_bar.rs:15-208`): `new(f32)` clamped (`:27-37`); `text()` (`:62-65`) and `show_percentage()` (`:69-72`) overwrite the same field — mutually exclusive, never both; `animate(bool)` effective only when progress<1 (`:111`), pulses+repaints; NO indeterminate mode; `new(0.0).animate(true)` = animated 0% bar, min-width cap (`:141-145`). Full width by default (min 96, `:113-114`), interact height (`:115`). Used via `ui.add(...)`.
- `render_progress` private (`cli/src/render.rs:97-127`), MiB shape pinned by tests (`:351-369,595-644`); GUI depends on cli crate (`gui/Cargo.toml:12-17`, egui/eframe 0.38.0, no dev-deps).
- Busy repaint already exists: 250ms `request_repaint_after` while `model.busy` (`main.rs:338-344,351`) — animate() adds its own repaint while visible; do not add timers.
**Already done / do not redo:** T1 snapshot+trim; status rewrite; render shapes; busy repaint cadence.
**Files:**
- Modify: `gui/src/view.rs` (insert bar rendering immediately after status label `:22`, before pending `:23`; imports as needed — fully-qualified `egui::ProgressBar` inline matches local style, cf. `egui::ScrollArea` `:87`)
- Modify: `cli/src/render.rs:97` — `fn render_progress` -> `pub fn render_progress` (nothing else; doc comment may note GUI/TUI bar labels are second callers)
- Read first: `gui/src/view.rs:1-95`, `cli/src/render.rs:54-127,351-369`, vendored progress_bar.rs:27-96,111-145

**Interfaces:**
- Consumes: `UiModel.progress: Option<ProgressSnapshot{cmd,done,total,file,unit}>` + `UiModel.busy/status` (T1); `cli::render::render_progress(&str,i64,i64,&Option<String>,&Option<String>)->String` (made pub here).
- Produces: no new public API. Rendering rule (exact, D3-A):
```rust
// determinate (Some(p), p.total > 0):
let frac = (p.done as f32 / p.total as f32).clamp(0.0, 1.0);
let pct = ((p.done as f64 / p.total as f64) * 100.0) as i64 clamp 0..=100; // floor-truncation for >=0
let label = format!("{pct}% {}", cli::render::render_progress(&p.cmd, p.done, p.total, &p.file, &p.unit));
ui.add(egui::ProgressBar::new(frac).text(label));
// busy, no fraction (progress None && model.busy):
ui.add(egui::ProgressBar::new(0.0).animate(true).text("working…"));
// otherwise (not busy, no snapshot): render nothing
```
Negative done/total defensive: snapshot with total<=0 cannot occur via T1 (None instead); if encountered, fall through to busy/nothing branch — never divide.

**Implementation brief:**
1. `cli/src/render.rs:97`: add `pub` to `render_progress`. No signature/shape change (existing cli unit tests must pass unmodified).
2. In `view::draw`, directly after the status label (line 22) and before the pending label, add the three-branch rendering rule above. Determinate branch requires `total > 0` guard before fraction/pct math.
3. Label examples that MUST result: import 12/30 -> `40% progress import 12/30 bank_a.pdf`; bytes 211/470 MiB-unit -> pct from raw bytes (44%) + `progress analyze 211/470 MiB model.safetensors`; empty file -> no trailing space (inherited from render_progress).
4. Do NOT call `show_percentage()` (mutually exclusive with `text()` — calling both silently drops one). Do NOT set desired_width/height (defaults: full width, interact height). Do NOT custom corner_radius (suppresses animate arc, S2).
5. No model changes (model.rs untouched in this task — gate test safety), no main.rs changes.
6. Manual acceptance script (also B1's user test — D6=A gate-accepted; run it here as T2 acceptance and again as the B1 pause), exact commands (S7): first `cargo build --workspace` (so sibling `phin-core` exists — `cargo run -p gui` alone does not build it, gui/src/main.rs:527-548), then `cargo run -p gui -- --data-dir=<populated store>` (`--flag=value` form only, gui/src/main.rs:482-521; bin `phin-gui`). Trigger a long progress-emitting command: select `categories` in the analyze combo and click analyze (view.rs:336-364), or import a folder via the import field (`testdata/` is an import source, README demo: empty dir + `import "$PWD/testdata"`; a ready warm store exists at `/mnt/ssd/tom/src/phin_test/2025`, cold-copy procedure in `.agents/plans/2026-12-22_progress-long-running-2/03_plan_T7_manual-acceptance.md:14-32`). Observe: indeterminate animated bar + `working…` before first frame; determinate bar follows phases (download bytes with MiB label -> tree -> scoring -> tables) resetting honestly; status line rewrites; event log has log/result lines but no progress flood; bar clears on completion; if a failing path is handy, progress-then-clear-on-error. Record observed behavior in 04_impl.md (implementer).

**Pinned decisions:** D3-A (custom text + animate-0.0 indeterminate + pub render_progress) — gate-settled; placement "below status, above log" = directly under status label at view.rs:22 (spec interview choice).
**Edge cases / failure modes:** done==total mid-command (bar full 100%, animate auto-off for that frame — correct, next phase resets); done<total scoring end then terminal (clears via T1); pct rounding: floor (42.9% -> 42) matching egui's own truncation; huge byte counts (i64->f32 fraction precision acceptable for display; pct computed in f64).
**Tests / acceptance criteria:** `cargo test -p gui -p cli` serially green (cli render pins unchanged prove pub change is behavior-neutral; gui headless pins unchanged — view code is not covered headlessly by design); manual script step 6 executed and its outcome recorded. No new headless widget test (inventing an egui test harness is out of scope).
**Success check:** `cargo test -p gui -p cli` AND the step-6 manual observations recorded (bar behaves per above on a real window).
**Review focus:** show_percentage() absent; render_progress shape untouched (diff = one `pub`); placement directly under status; busy branch reachable only when snapshot None; no division by total<=0.
**Out of scope:** model semantics (T1), TUI (T3), CLI (T4), docs (T5), any styling pass beyond defaults (B1 may request wording tweaks via logged amendment — not pre-emptive polish here).
**References:** `gui/src/view.rs:20-95`; `cli/src/render.rs:97-127`; egui-0.38.0 `progress_bar.rs:27-96,111-145`; `gui/src/main.rs:338-351`.
