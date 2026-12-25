---
type: plan-task
title: GUI non-blocking command execution + working status
id: T5
---
Plan: [03_plan.md](./03_plan.md)
# T5 - GUI non-blocking command execution + working status

**Depends on:** - (pattern input: T4's seam shape; content streams arrive via T1/T2)
**Provisional until:** B1 (review barrier after T4 — D7-A accepted)
**Size:** 3-5 files, ~150-350 LOC.
**Why:** `run_command` → `client.run(...)` (gui/src/main.rs:79-103) blocks INSIDE `eframe::App::ui` (:135-143): no repaint happens during a command; the window freezes and `request_repaint()` (:142) fires only after. `UiModel.status` (gui/src/model.rs:284, drawn gui/src/view.rs:22) is set only at command end (:105-121). Spec: GUI shows a "working…" state on the status line with live activity.

**Current state (verified):**
- eframe/egui 0.38.0 (gui/Cargo.toml; Cargo.lock pins 0.38.0); `App::ui(&mut self, ui, frame)` (eframe epi.rs:197); NO `logic_update`/`paint` split; `egui::CtxReq` does not exist in 0.38.
- Repaint control (vendored sources): `Context::request_repaint` egui context.rs:2147, `request_repaint_after(Duration)` :2198, `set_request_repaint_callback` :2287. GUI uses only `ui.ctx().request_repaint()` (main.rs:142).
- `run_native` with NativeOptions (main.rs:176-182); startup `open_at_startup()` + `fetch_analyses()` block BEFORE run (:161-167) — pinned decision "one blocking round-trip, no retry loop and no timer" (:65-77) — DO NOT change.
- `UiModel::apply_event` folds every event into `events: Vec<String>` via `cli::render::render_event` (model.rs:325-329); status set only by run_command outcomes (:105-121) and startup failure (:57).
- Headless gates: gui/tests/model_headless.rs:699 `model_module_does_not_import_eframe` (model.rs no eframe/IO); :104-136 `events_render_into_log` (one line per event; non-result events grow NO structured field).
- Model/view split: view writes `Inputs` only; `UiModel::dispatch_requests` (model.rs:557) is sole reader; GUI never sends shutdown (existing convention); lost → drop client, reopen next submit.
- `Command::Cancel` + `Outcome::Done(Cancelled)` exist (proto/command.rs:84-85; session.rs:247-249) but GUI never wires them (out of scope).

**Already done / do not redo:** T4's thread+channel pattern (mirror the shape, not the code); the shared renderer; startup fetch pin; do not import eframe into model.

**Files:**
- Modify: gui/src/main.rs (`Gui`: worker thread owns `Client`; command channel in, event/outcome channel out; frame drains receiver; timed repaint while busy)
- Modify: gui/src/model.rs (`UiModel` live status fields; `apply_event` updates status on Progress/Log; busy flag set by outcome receipt — no eframe import)
- Modify: gui/src/view.rs (minor: status label unchanged draws new status text; optionally spinner glyph while busy)
- Tests: gui/tests/model_headless.rs new status-busy pins; existing :104-136, :699 preserved.

**Interfaces:**
- Consumes: `cli::session::Client` (moved onto thread), `cli::render::render_event`; `UiModel::dispatch_requests -> Vec<Command>` (unchanged).
- Produces: `UiModel::{status: String, busy: bool}` semantics pinned: `start` → `status = "working: <verb>…"` + `busy = true`; each `Progress` → `status = render_progress line`; each `Log` → status unchanged (log only appends to events); `Outcome` → status as today (done/error/ended/lost) + `busy = false`. `Gui::drain_events(&mut UiModelCtx)` internal.

**Implementation brief (gate-finalized per D5-A):**
1. `Gui` struct: spawn ONE worker thread at startup (after existing startup blocking phase — keep :161-167 pinned behavior); thread owns `Client` and loops: recv `Command` from `mpsc::Receiver` (thread-side, blocking recv) → `client.run(cmd, |e| tx_event.send(e)...)` → send `Outcome`.
2. `App::ui`: after `dispatch_requests`, forward returned Commands to the command channel (set `model.busy = true`, `model.status = "working: …"` immediately); then NON-blocking drain `rx_event`: each `Event` → `model.apply_event` (status rules above); each `Outcome` → busy false + outcome status (existing :105-121 mapping) + session Lost/Ended reopen semantics unchanged.
3. While `model.busy`: `ui.ctx().request_repaint_after(Duration::from_millis(250))` so spinner/progress animate without event spam.
4. view.rs:22 already draws `status: {}` — no layout change; (optional) spinner char prefix while busy — skip unless trivial.
5. model.rs additions keep headless-testable: status/busy are plain fields; add unit pins: apply_event(Progress) rewrites status; busy only toggles via explicit start/outcome.

**Pinned decisions:** D5-A (answered: worker thread owns Client; model stays headless), B1 (D7-A accepted: this task starts only after the user's T4 review).

**Edge cases / failure modes:**
- Window closed while busy: eframe exits; worker thread blocked on recv — must die with process (thread blocking on channel recv is process-exit-safe; no cleanup required — same rationale as T4).
- Lost session mid-stream: Outcome(Lost) clears busy and status shows `lost: …`; next submit reopens (existing behavior).
- Two dispatches while busy: view buttons remain but commands while busy are IGNORED (no cancel plumbing) — pin: dispatch_requests short-circuits while `model.busy`.
- Startup failures leave status as today (:57).
- `events` Vec unbounded — bounded-log trim explicitly OUT (not this task).

**Tests / acceptance criteria:**
- model_headless: new test — feeding Progress event via apply_event after a simulated start sets `status == "progress …"` line and busy stays true; Outcome clears busy and sets done status (exact strings pinned in test).
- Existing `events_render_into_log` (:104-136) green unchanged; `model_module_does_not_import_eframe` (:699) green.
- `cargo test -p gui` green (serially).

**Success check:** `cargo test -p gui` (serially) green; manual: `./target/debug/phin-gui --data-dir=/mnt/ssd/tom/src/phin_test/2025`, submit `analyze`, status line moves through working/progress lines live.

**Review focus:** thread never touches UiModel directly (channel only — headless gate); no busy-never-clears path (outcome send cannot be skipped — catch thread panics → send Outcome(Error) or treat disconnected channel as Lost); startup block order unchanged.

**Out of scope:** cancel wiring, unbounded events trim, startup retry, view redesign.

**References:** 01_research.md §GUI; gui/src/main.rs:79-143,161-182; gui/src/model.rs:284,325-329,557; egui context.rs:2147-2287.
