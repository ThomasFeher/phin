---
type: plan-task
title: TUI gauge row from same latest-phase fraction
id: T3
---
Plan: [03_plan.md](./03_plan.md)
# T3 - TUI gauge row from same latest-phase fraction

**Depends on:** T2
**Provisional until:** B1
**Size:** 2 files, ~90-140 production LOC, ~1,100-token brief — one deliverable: comparable TUI bar.
**Why:** Gate D1=C includes the TUI: the Prompt screen shows the same honest latest-phase fraction instead of accumulating progress lines forever (built after B1 passes, cloning the user-approved GUI pattern).
**Current state (verified):**
- `TuiApp` fields `busy,in_flight,busy_verb,spinner,...` no fraction (`tui/src/app.rs:140-185`); spinner glyphs `:279`, increment `:971`, `draw_prompt` glyph `:1077`.
- Live path `apply_activity` (`:965-1032`): non-staged events incl. Progress -> `model.out.push(render_event(...))` (`:1003-1005`); outcome clears busy (`:1008-1014`). REPL path `SessionModel::apply_activity` (`tui/src/model.rs:228-234`) is a SEPARATE caller of render_event — legacy fallback keeps its lines; do not trim there.
- Prompt layout `Layout::vertical([Min(1),Length(1)])` log+input (`app.rs:1062-1065`); working row transient inside log Paragraph (`:1071-1085,1096`). Assign layout `:470-478`, busy static text `:537-549`. Purity gate: app.rs must not contain `crossterm|stdin|stdout` (`tui/tests/app_purity.rs:26-31`); ratatui imports today `Frame,layout::{Constraint,Layout},text::Text,widgets::Paragraph` (`:62-66`) — adding `Gauge` to widgets import is purity-safe.
- ratatui 0.30.2 `Gauge::percent(u16)` panics >100, `ratio(f64)` panics outside 0..1 (must clamp); `label()` centered (`ratatui-widgets-0.3.2/src/gauge.rs:45,73-95,111`). Gauge unused in tui/ today.
- Harness: `TestBackend` (`app.rs:1393,1582,1629`), `drawn_screen()`+`GatedRunner` (`tui/tests/tui_lifecycle.rs:518-562`). Pins: `t4_live_ui_draws_progress_and_working_before_the_result_frame` (`:574,611-650`) currently expects progress LOG line; `t5_scripted_import_session...` (`:235,257-265`) SessionModel path — must stay green unchanged.
- `page_height` (S7): written only by binary startup/resize (`tui/src/main.rs:402-405,435-437`), read only by PageUp/PageDown step (`app.rs:868-878`); draw never reads it. Dynamic gauge row costs exactly 1 visible log line, keeps bottom-alignment mechanically (`app.rs:1086-1095`), input stays last (index 2 — destructure change at `:1065`), and leaves `page_height` stale-by-1 while visible (PageUp/Down overshoot 1 row — accepted cosmetic side effect, pinned in step 4; refreshing it would need main.rs changes since `draw` takes `&self`).
- Sole `TuiApp{...}` literal is inside `new()` as `return Self{...}` (`app.rs:683-697`, S7); all other constructions use `TuiApp::new()`.
**Already done / do not redo:** spinner machinery + busy tick redraw (250ms, main.rs:442-446); worker/Client pattern; SessionModel REPL rendering; cli render_progress (pub after T2).
**Files:**
- Modify: `tui/src/app.rs` (`ProgressState` type + `TuiApp.progress` field ~:140-185, `new` :682-698, `apply_activity` Event/Outcome arms :1003-1014, `draw_prompt` layout :1062-1111, Assign status text :537-549)
- Modify: `tui/tests/tui_lifecycle.rs` (update `t4_live_ui...` expectations; add tests below). Fix any `TuiApp{...}` literal sites when adding the field (grep; S7 list appended to research)
- Read first: `tui/src/app.rs:62-66,140-185,682-698,965-1128`, `tui/tests/tui_lifecycle.rs:235-265,518-562,574-650`, `tui/tests/app_purity.rs`

**Interfaces:**
- Consumes: `Activity::Event(Event::Progress(cmd,done,total,file,unit))` via existing `apply_activity`; `cli::render::render_progress(...)` pub (T2) for label text.
- Produces (exact):
```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressState { pub cmd: String, pub done: i64, pub total: i64,
    pub file: Option<String>, pub unit: Option<String> }
// TuiApp gains: pub progress: Option<ProgressState>  (name/shape mirror GUI snapshot; separate crate-local type — gui is not a tui dep)
```

**Implementation brief:**
1. Add `ProgressState` + `TuiApp.progress` (None in `new`). Update any struct-literal constructions surfaced by the compiler/grep.
2. `apply_activity` Event arm: add explicit `Event::Progress(cmd,done,total,file,unit)` arm BEFORE the `_other` catch-all: total>0 -> `progress=Some(ProgressState{...cloned})`; total<=0 -> `progress=None`. Do NOT push progress lines into `model.out` on this live path (D2-A trim). All other events keep the existing push (`:1003-1005`); staged Result handling (`:981-1002`) untouched. `SessionModel`/`tui/src/model.rs` untouched.
3. Outcome arm: alongside busy clearing (`:1008-1014`) set `progress=None` for every outcome (Done/Error/Ended/Lost as TuiApp sees them).
4. `draw_prompt`: change layout to `[Min(1), Length(gauge_rows), Length(1)]` where gauge_rows = 1 when `progress.is_some()` (total>0 guaranteed by step 2) else 0; destructure `[log_area, gauge_area, input_area]` (replacing `:1065`). Render `Gauge::default().percent(pct_u16).label(label)` into gauge_area only when gauge_rows=1: pct = floor(done*100/total) clamped 0..=100 (u16; done<0 clamps 0); label = `format!("{pct}% {}", cli::render::render_progress(&p.cmd,p.done,p.total,&p.file,&p.unit))` mirroring GUI wording. Busy-no-fraction keeps today's transient spinner row exactly (it IS the TUI indeterminate). No `page_height`/main.rs changes: per S7 the stale-by-1 PageUp/Down step while the gauge is visible is accepted (step-size cosmetic only; draw cannot fix it as `draw` takes `&self`). The idle pinned draw test (`app.rs:1380-1417`) must pass unchanged (Length(0) when idle).
5. Assign screen (D4-A): when `progress.is_some()`, append ` · {pct}% {render_progress(...)}` to the existing busy status text (`:537-549`); no new Assign row, no layout change there. When None, text byte-identical to today.
6. Tests:
   - Update `t4_live_ui_draws_progress_and_working_before_the_result_frame`: after progress activity, drawn frame contains the gauge label text `40% progress import 12/30 bank_a.pdf` (12/30=40%) and `working…`; the log lines do NOT contain a `progress import...` entry; after outcome frame, gauge gone (no label text), result present, no `working…`. Keep its frame-sequence structure.
   - New `progress_then_error_clears_gauge_on_live_screen` (tui_lifecycle.rs, GatedRunner/TestBackend): busy drew spinner; progress frame -> gauge label visible; Error outcome -> gauge absent, busy cleared, error line present in log.
   - New unit test in app.rs (TestBackend, cf. `draw_renders_the_input_line_and_the_bottom_aligned_log` :1380): determinate gauge row renders, input row still last row, log bottom-aligns above gauge (assert exact rows 60x12-style consistent with existing helper patterns).
   - `t5_scripted_import_session_yields_the_expected_screen_model` UNCHANGED and green (REPL/SessionModel still logs progress lines — pins the trim is live-path-only).
   - Assign: one TestBackend assert that busy Assign status appends the fraction text when progress set (extend `t10_assign_draw_shows_the_three_regions_and_the_hints` pattern or new sibling test).

**Pinned decisions:** D1=C scope (TUI included), D2-A live-path trim, D4-A placement (Prompt Gauge + Assign status text), D3-A label reuse — gate-settled; this task remains provisional until B1 only.
**Edge cases / failure modes:** done>total/defensive clamps (Gauge panics — clamp is mandatory, test pct=100 path via done==total frame); total<=0 -> no gauge row (spinner only); progress in Assign-fetch kinds (status text appends, no Gauge — pinned behavior now, previously UNVERIFIED/no test); outcome with queued pump (`pump_queue` :918-943 starts next command same call — progress cleared then next command's frames refill; spinner continuity preserved).
**Tests / acceptance criteria:** named tests above; `cargo test -p tui` serially green incl. `app_purity` gate; `t5...` unchanged.
**Success check:** `cargo test -p tui`
**Review focus:** trim confined to TuiApp live arm (SessionModel diff empty); Gauge percent/ratio never out of range (no panic path); layout input row always bottom; spinner behavior byte-identical when progress None; no `crossterm/stdin/stdout` substrings introduced in app.rs.
**Out of scope:** GUI (T1/T2), CLI (T4 owns it under D1=C/D7-A), REPL fallback rendering, main.rs loop/tick, Assign layout restructure (D4-B rejected shape), wire/core.
**References:** `tui/src/app.rs:62-66,140-185,965-1128`; `tui/src/model.rs:222-256`; `tui/tests/tui_lifecycle.rs:518-650`; ratatui-widgets gauge.rs:45-111.
