---
type: plan-task
title: TUI non-blocking command execution + live progress/working state
id: T4
---
Plan: [03_plan.md](./03_plan.md)
# T4 - TUI non-blocking command execution + live progress/working state

**Depends on:** - (import progress already streams live; T1/T2 add content for the manual pass only)
**Provisional until:** -
**Size:** 4-6 files, ~200-400 LOC — the dominant rework; within one-context budget.
**Why:** The TUI blocks inside the key handler: `handle_key` (tui/src/app.rs:739-752) → `Client::run` blocking socket read loop (cli/src/session.rs:213); `app_loop` (tui/src/main.rs:226-258) draws, does BLOCKING `event::read()` (:237), then redraws (:255) — events land in `model.out` as they arrive (model.rs:75-127) but NOTHING draws until the command completes. Spec: TUI shows a "working…"/spinner state and live progress while executing.

**Current state (verified):**
- `app_loop` tui/src/main.rs:226-258: draw → `event::read()` (:237) → `handle_key` (:245) → draw (:255). No poll, no thread, no timer anywhere in tui/src (grep zero).
- `Daemon: CommandRunner` main.rs:59-114: holds `Option<session::Client>`, lazy open, drop-on-Lost/Ended (:100-107).
- `trait CommandRunner { fn run(&mut self, command: Command, on_event: &mut dyn FnMut(&Event)) -> Outcome }` tui/src/model.rs:57-63 (command by VALUE — frames not Clone).
- Purity gate tui/tests/app_purity.rs: app.rs imports NO terminal-event crate; main.rs translates crossterm keys → KeyInfo (:262+). Threads/channels must live main.rs side (or model seam), not app.rs.
- crossterm 0.29.0: `event::poll(Duration)` available, used nowhere; ratatui 0.30.2.
- `AssignScreen.busy: bool` app.rs:226 dead field (init false :240; never read); status row app.rs:449-457 (assign screen; prompt screen has no row, :839-880).
- Test pins: tui/tests/tui_lifecycle.rs:203-238 (doc-example events via FakeRunner, progress renders as one log entry `"progress import 12/30 bank_a.pdf"` :228; FakeRunner hands whole list at once); :425-470 (progress line before `lost:` line); assign_screen_state_machine.rs, app_purity.rs, main_open_assign.rs exist.
- Thread/channel precedent: core/src/technical/plugin_proc.rs:270-277, :586-605 (`std::thread` + `std::sync::mpsc`).

**Already done / do not redo:** cli::session decoding (Client::run's read loop — reuse, don't re-implement framing); the shared renderer (TUI folds via `cli::render::render_event`); `AssignScreen.busy` — repurpose, don't add a parallel flag.

**Files:**
- Modify: tui/src/main.rs (`Daemon` seam: worker thread + `mpsc` receiver; app_loop becomes poll-driven: `event::poll(250ms)` instead of blocking read)
- Modify: tui/src/model.rs (`CommandRunner` seam split: `start(command)` + `poll_activity()`; SessionModel busy state)
- Modify: tui/src/app.rs (handle_key calls start + sets busy; draw busy/spinner + live entries; wire `AssignScreen.busy` or app-level busy on status row :449-457)
- Tests: tui/tests/tui_lifecycle.rs (FakeRunner becomes pull-based: hands events one poll at a time), app_purity unchanged rule.

**Interfaces:**
- Consumes: `cli::session::Client::run` (unchanged, but called ON the worker thread), `cli::render::render_event`.
- Produces: `trait CommandRunner { fn start(&mut self, command: Command) -> Result<(), TuiError>; fn poll(&mut self) -> Option<Activity>; }` with `enum Activity { Event(Event), Outcome(Outcome) }` (pinned by D4-A); `TuiApp::apply_activity(&mut Activity)`; busy flag read by draw.

**Implementation brief (gate-finalized per D4-A):**
1. `Daemon::start(command)`: move/keep `Client` inside; spawn one worker thread per command (join-handle stored) executing `client.run(command, |e| tx.send(Activity::Event(e)))`, then sends `Activity::Outcome(outcome)`; thread lives entirely in main.rs (purity gate respected).
2. `Daemon::poll()`: drain `mpsc::Receiver<Activity>` non-blocking; on first `Lost/Ended` outcome keep existing drop-and-reopen behavior (main.rs:100-107).
3. `app_loop`: after draw, `event::poll(Duration::from_millis(250))`; if key ready → handle_key (now non-blocking: builds Command, calls `start`, sets `busy = true` on the active screen incl. AssignScreen); ALWAYS drain `poll()` into `app.apply_activity` (events → same fold as handle_line into `out`; Outcome → busy=false + status line); redraw whenever any activity arrived.
4. Busy rendering: status row (app.rs:449-457) shows `working…` while busy (extend with the in-flight verb name if cheap); spinner char rotation keyed off activity arrival (no timer needed — event-driven; optional 250 ms tick from poll timeout).
5. Keep REPL fallback path (main.rs non-TTY) — route through the same seam, pumping poll between key reads.
6. Update FakeRunner in tui tests to the new seam; ADD pin: progress entry visible in `out` and busy `working…` drawn in a frame BEFORE the result frame (scripted multi-poll sequence), preserving the existing render-shape pins :228.

**Pinned decisions:** D4-A (answered: worker thread + mpsc in main.rs); B1 review barrier follows this task (D7-A accepted) — T5 waits for the user's TUI inspection.

**Edge cases / failure modes:**
- Session lost mid-stream: events before `lost:` line keep today's ordering pin (:425-470); next command reopens lazily.
- Two commands cannot overlap (single Client): while busy, input other than quit/interrupt is ignored or queued — pin choice: IGNORE new submits while busy, status shows `working…` (no cancel exists).
- Worker thread panic/socket close: Client::run returns Lost/Ended as today; outcome path identical.
- Ctrl-C / quit while busy: quit exits process; thread abandoned is fine (process exit). Do not add cross-thread cleanup beyond Drop.
- Purity gate: app.rs must not import crossterm/mpsc — verify via app_purity test stays green.

**Tests / acceptance criteria:**
- tui_lifecycle scripted: doc-example progress event draws as one log entry (existing shape pins :228 preserved) AND appears in a frame preceding the result frame (multi-poll FakeRunner).
- Busy-state test: after start, before outcome, status row contains `working…`; after result, busy cleared.
- Lost-mid-command scripted test keeps :425-470 semantics (progress line before `lost:` line).
- `cargo test -p tui` green (serially).

**Success check:** `cargo test -p tui` (serially) green; manual spot: `./target/debug/phin-tui --data-dir=/mnt/ssd/tom/src/phin_test/2025` then `import`/`analyze` redraws live (also the B1 review).

**Review focus:** thread only owns Client (no Rc leaks across threads — Client is not Clone; move not share); channel drain never blocks UI; busy flag cannot deadlock input; purity gate; quit paths (existing convention: interface exit never sends `shutdown`).

**Out of scope:** GUI (T5), cancel command plumbing (deferred upstream), mouse/bracketed paste, new CLI flags.

**References:** 01_research.md §TUI, §Concurrency; tui/src/main.rs:59-114,226-258; tui/src/model.rs:57-127; tui/src/app.rs:219-227,449-457,739-752.
