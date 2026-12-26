---
type: plan-task
title: GUI structured progress snapshot + log trim
id: T1
---
Plan: [03_plan.md](./03_plan.md)
# T1 - GUI structured progress snapshot + log trim

**Depends on:** -
**Provisional until:** -
**Size:** 2 files, ~70-110 production LOC, ~900-token brief — within budget (one deliverable: headless progress state).
**Why:** The GUI discards the raw progress tuple today (`gui/src/model.rs:347-349`), so no bar can exist. This task retains the latest frame as structured, headless-testable state and stops progress lines flooding the log, without touching the worker/batch plumbing.
**Current state (verified):**
- `UiModel` 8 pub fields, no progress field (`gui/src/model.rs:278-314`); `UiModel::new` defaults (`:318-329`).
- `apply_event` (`:337-359`): `line = cli::render::render_event(event)` (`:338`); Progress arm discards `(cmd,done,total,file,unit)` and sets `status=line` (`:347-349`); unconditional `events.push(line)` (`:352`).
- `apply_outcome` (`:468-492`): `busy=false` first, then status per Outcome kind; no other field mutated.
- Batch gating lives in `main.rs:290-295` (apply_outcome only when pending hits 0) — do not redo. Worker sequential, latest frame wins by overwrite (`main.rs:187,205-222,286-294`).
- Headless pins to preserve/update: `live_status_and_busy_track_a_running_command` (`gui/tests/model_headless.rs:145-185`), `events_render_into_log` (`:104-136`, asserts progress line at `:129`), gate test (`:808-838`).
**Already done / do not redo:** `owned_event` Progress copy (`main.rs:383-385`); shared renderer + MiB shape (cli); PhaseStream producers (#21); worker/channel/batch plumbing; `working: {verb}…` first-verb naming (`main.rs:266-268`).
**Files:**
- Modify: `gui/src/model.rs` (snapshot type + field ~:278-329, `apply_event` Progress arm `:347-349` + push rule `:352`, `apply_outcome` `:468-469`)
- Modify: `gui/tests/model_headless.rs` (update `events_render_into_log` expectation; add tests below). Sole `UiModel{...}` literal is inside `new()` itself (`gui/src/model.rs:319-328`, S7) — every other construction already uses `UiModel::new()` (main.rs:432 + 14 test sites), so the field addition touches only `new()`.
- Read first: `gui/src/model.rs:1-38,278-359,468-492`, `gui/tests/model_headless.rs:81-185,808-838`

**Interfaces:**
- Consumes: `Event::Progress(cmd:String, done:i64, total:i64, file:Option<String>, unit:Option<String>)` (`proto/src/event.rs:54`); `cli::session::Outcome` kinds Done/Error/Ended/Lost (`cli/src/session.rs:69-86`).
- Produces (exact, T2/T3 consume shapes from this):
```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressSnapshot {
    pub cmd: String,
    pub done: i64,
    pub total: i64,
    pub file: Option<String>,
    pub unit: Option<String>,
}
// UiModel gains: pub progress: Option<ProgressSnapshot>
```

**Implementation brief:**
1. Add `ProgressSnapshot` (above) immediately before `UiModel`; add field `pub progress: Option<ProgressSnapshot>` to `UiModel` with a doc comment stating: latest wire progress frame, `None` = no fraction available (never started, total<=0 frame, or terminal reached); fields are raw wire values, no percentage computed in model.
2. `UiModel::new`: `progress: None`.
3. `apply_event` Progress arm: bind real values (no `_` discards). If `total > 0`: `self.progress = Some(ProgressSnapshot{cmd: cmd.clone(), done: *done, total: *total, file: file.clone(), unit: unit.clone()})` — latest frame always replaces, even across cmd/phase changes and done resets (no monotonicity check in model; honesty over smoothness). If `total <= 0`: `self.progress = None` (indeterminate; wire normally emits nothing here — `writer.rs:451-455` — this is defensive pinned behavior). Keep the existing `self.status = line.to_string()` rewrite unchanged.
4. Log trim (D2-A, gate-settled): change the unconditional push at `:352` so `Event::Progress` is NOT pushed to `events`; all other variants push exactly as today. `Result`-arm structured handling (`:353-458`) untouched.
5. `apply_outcome`: after `self.busy = false;` add `self.progress = None;` — unconditional for every Outcome kind (Done incl. folded Cancelled, Error, Ended, Lost). No other status text changes.
6. Model purity: no new imports; no forbidden substrings (`eframe,egui,std::fs,...` gate list) anywhere in model.rs including comments — word comments accordingly (e.g. say "toolkit widget" not the crate name... avoid the literal forbidden tokens entirely).
7. Tests (all in `gui/tests/model_headless.rs`, constructing `Event::Progress("import".into(),12,30,Some("bank_a.pdf".into()),None)` directly — no helper needed):
   - `progress_snapshot_tracks_latest_frame_across_phase_reset`: frame1 import 25/30 -> snapshot == 25/30; frame2 analyze 1/40 (done reset, cmd change) -> snapshot == analyze 1/40. Assert status still equals rendered progress line after each.
   - `progress_then_error_clears_snapshot_and_busy`: busy model + progress frame -> Some; `apply_outcome(Error)` -> progress None, busy false, status "error". Repeat-shape asserts for Done ("done"), Ended ("ended: daemon shut down"), Lost("the connection broke") in same test or sibling tests — each outcome kind clears (loop over kinds with fresh models).
   - `scoring_phase_ending_below_total_keeps_snapshot`: frame analyze 3/10 -> Some(3/10); a following `log` event leaves snapshot standing (also covers milestone-log-does-not-clear).
   - `progress_with_zero_total_is_indeterminate`: total=0 frame on fresh model -> None; real frame then total=0 frame -> None. (Use total=0, done=0 and a negative-total frame.)
   - `progress_lines_are_not_logged_but_status_rewrites`: after progress frame, `model.events` contains no progress line, `model.status == "progress import 12/30 bank_a.pdf"`; subsequent log+result events still pushed. Update `events_render_into_log` expected vec accordingly (drop the progress entry; keep its other assertions).
   - Keep `live_status_and_busy_track_a_running_command` passing unchanged (its status/busy asserts are the regression pin).

**Pinned decisions:** D2-A (drop all `Event::Progress` lines from the GUI log; status rewrite unchanged) — gate-settled.
**Edge cases / failure modes:** interleaved cmd flips (latest wins, no error); done>total or done<0 frames (stored raw — view clamps; model never panics, never computes fraction); total<=0 -> None; progress immediately before Error outcome (cleared by outcome); mid-batch outcomes never reach model (main.rs gating) so snapshot survives until last outcome — correct per spec.
**Tests / acceptance criteria:** the five named tests above + updated `events_render_into_log`; `cargo test -p gui` serially, all green incl. gate test `model_module_does_not_import_eframe`.
**Success check:** `cargo test -p gui`
**Review focus:** no forbidden substrings/imports in model.rs; status rewrite byte-identical to before; trim applies only to Progress (Result tables/pending/analyses side effects intact); snapshot replaced unconditionally (no hidden monotonicity).
**Out of scope:** view/widget rendering (T2), `cli::render_progress` visibility (T2), main.rs worker/batch code, TUI/CLI, wire/proto/core.
**References:** `gui/src/model.rs:278-359,468-492`; `gui/tests/model_headless.rs:104-185,808-838`; `proto/src/event.rs:46-54`; `core-protocol.md:240-268`.
