---
type: plan-task
title: Real ratatui TUI replacing the line REPL (phin-tui)
id: T9
---
Plan: [02_plan.md](./02_plan.md)
# T9 - Real ratatui TUI shell replacing REPL

**Depends on:** T6 (new verbs usable in input line)
**Provisional until:** -
**Size:** ~600 production LOC + ~250 test LOC, 4-5 files; one dependency addition (`ratatui`+`crossterm` in `tui` only) + one new pure module.
**Why:** D27 — the user's ticket: `phin-tui` must be a real TUI, not a stdin REPL.
**Current state (verified):**
- `tui/src/model.rs`: `CommandRunner:58`, `SessionModel { out: Vec<String> }:70`, `handle_line:77` (parses via `cli::args::parse_verb:91`, sends `:104-106`, `quit/exit` local `:84-89`), `split_words:136`. `tui/src/main.rs:238 L`: hand-rolled flags `:59-97` (`Daemon` impl of CommandRunner, re-open on `Lost/Ended`), stdin line loop `:120-145`, println per entry.
- Scripted tests drive `SessionModel` directly (`tui/tests/tui_lifecycle.rs:203,243,273,296,319,357,406,425`) and one REAL process REPL fed by a script file (`t5_process_repl_imports_and_ends_the_daemon:817`, stdin script, asserts lock gone after `shutdown`).
- No TTY framework anywhere in the workspace today (verified grep for crossterm/ratatui).
- T6 added protocol verbs `list-categories`, `list-unclassified`, `add-category` — they flow through `parse_verb` automatically into the TUI input line.
**Already done / do not redo:** `SessionModel`/`CommandRunner` API + scripted tests — MUST keep compiling and green; the daemon runner `main.rs:59-97`; scratch hygiene helpers in tui tests.
**Files:**
- Create: `tui/src/app.rs` (pure app state + render fn)
- Modify: `tui/Cargo.toml` (add `ratatui`, `crossterm` — current majors via cargo add), `tui/src/lib.rs` (module), `tui/src/main.rs` (TTY gate + event loop), `tui/tests/tui_lifecycle.rs` (only if process test needs the fallback assertion — see brief)
- Read first: full `tui/src/main.rs`, `tui/src/model.rs`, `tui/tests/tui_lifecycle.rs:817-903`.

**Interfaces:**
- Produces:
  - `tui::app::TuiApp` — pure state: `pub input: Vec<char>`, `pub cursor: usize`, `pub log: Vec<String>`, `pub mode: Mode` (`pub enum Mode { Prompt }` — T10 will add `Assign`); `pub fn handle_key(&mut self, key: crossterm::event::KeyEvent) -> Control` where `pub enum Control { Continue, Break }` — but keep `app.rs` free of the `crossterm` runtime: accept `(KeyCode, char)` pairs via a small local `pub enum KeyInfo` (app decides; main translates crossterm events) so `app.rs` imports NOTHING from crossterm (hygiene test below).
  - `pub fn draw(&self, frame: &mut ratatui::Frame)` — two panes: scrollable log + input line (`phin>` prompt + text + cursor via ratatui `SetCursorStyle`/positioned).
  - main: `fn run_terminal(...)` (ratatui `Terminal::new(CrosstermBackend)`, raw+alt-screen, `crossterm::event::read()`) and `fn repl_loop(...)` — the EXISTING stdin-REPL behavior extracted verbatim (print one entry per event).
- Consumes: `SessionModel`, `CommandRunner`, `Daemon` (unchanged).

**Implementation brief:**
1. TTY gate in main: `if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() { run_terminal(...) } else { repl_loop(...) }` — piped/scripted stdin keeps the legacy REPL path ⇒ the existing real-process test (`:817`) stays green UNCHANGED (this is the compatibility story; document it in lib.rs doc).
2. `run_terminal`: enter raw mode + alternate screen; loop `crossterm::event::read()`; map `Event::Key` → `KeyInfo`; `TuiApp::handle_key`:
   - Enter ⇒ flush `input` into a line, call `model.handle_line(line, &mut daemon)`; append drained `model.out` entries to `app.log`; `Control::Break` on local quit/exit ⇒ exit loop (NEVER send `shutdown` from keys — D9 semantics preserved).
   - Ctrl-C or Ctrl-D with empty input ⇒ Break (raw-mode/alt-screen unwrapped in every path — put a `guard`-style cleanup or explicit leave before any return/panic).
   - printable char inserts at cursor; Backspace/Delete/Left/Right/Home/End edit; PageUp/PageDown scroll `log`.
3. `draw`: log pane (smart scroll to bottom unless scrolled back), input row; on first start of the TUI print a banner line in the log ("phin-tui — `quit` to leave").
4. Keep `SessionModel` semantics EXACTLY (quit local, split_words); `handle_line` reused; no new model API in this task.
5. Hygiene test (mirror of the GUI gate `model_headless.rs:412`): new `tui/tests/app_purity.rs`: reads `tui/src/app.rs` and asserts it contains no `crossterm` and no `main` I/O (`stdin`/`stdout`) imports.
**Pinned decisions:** D27, D9 (quit ≠ shutdown), TTY-gate fallback (JUSTIFIED: keeps the scripted process test as compatibility net).
**Edge cases / failure modes:** panic inside render ⇒ leave raw mode (catch-and-leave or Drop guard); daemon `Lost` outcome — Daemon runner re-opens transparently (existing behavior, keep); terminal resize → ratatui draws on next tick (loop redraw after any event); huge logs — cap `log` at 10k lines (drop oldest, document constant).
**Tests / acceptance criteria:**
- existing `tui/tests/tui_lifecycle.rs` green WITHOUT edits except any needed scratch-fixture tweaks (state that in the commit message).
- `tui/tests/app_purity.rs` (above).
- `app.rs` unit tests: editing (insert/backspace/cursor), Enter flush + Break mapping, log cap; one `ratatui::backend::TestBackend` draw test asserting the input line renders `phin> type` text and log lines bottom-aligned.
- process test `:817` stays green via the non-TTY fallback.
**Success check:** `cargo test --workspace` green; `cargo fmt --all -- --check` clean; `cargo tree -p phin-tui` (bin tui) lists ratatui+crossterm and NOT elsewhere.
**Review focus:** every raw-mode exit path unwinds cleanly; fallback gate correct (is_terminal on BOTH); zero behavioral change to SessionModel; dependency confined to tui crate.
**Out of scope:** the category-assignment SCREEN (T10), mouse support, theming.
**References:** `tui/src/main.rs:59-145`; `tui/tests/tui_lifecycle.rs:817-903`; `gui/tests/model_headless.rs:412` (gate pattern).
