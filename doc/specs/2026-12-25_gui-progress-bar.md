---
type: spec
title: GUI progress bar for long-running commands (issue #22)
status: frozen
---

Promoted-from: .agents/plans/2026-12-25_gui-progress-bar/00_spec.md (local scratch; frozen original)

# Spec

## Request (verbatim)

Session instruction:

> Load the spec skill (skill tool: `spec`) and follow it exactly for Github issue #22. When the spec is settled, tell the user to start a new session and run /plan with the plan directory.

GitHub issue #22 — https://github.com/ThomasFeher/phin/issues/22
Title: `GUI: show a real progress bar for long-running commands (not a wall of text)`

> Follow-up to #21 (product acceptance feedback from the implement run, 2026-12-23).
>
> The GUI now streams live progress on the status line (`status: working: analyze…` → progress lines, T5/8c8e65a), and the window stays responsive. But the user experience during a long command is a scrolling wall of text events. Expected: an actual progress bar (percentage/fraction widget) driven by the streamed progress phases (download bytes, tree encode, scoring, tables) that exists in addition to (not instead of) the event log.
>
> Facts from the acceptance run: progress frames carry explicit (done,total) per phase (PhaseStream, D13-A); scoring can end with done < total (blank texts unresolved) and phases can be interleaved per verb — a progress-bar design must tolerate that (never assume done==total) and progress can precede an `error` terminal.
>
> Scope: gui only; wire unchanged.

## Goal

Show a real progress bar for long-running commands, driven by the streamed per-phase progress. The interview additionally selected expanding a comparable progress display beyond the GUI (see Clarifications); the gate settled the surfaces as GUI + TUI Prompt (+ Assign status text) + interactive CLI (D1=C, D4=A, D7=A).

## Desired behavior

- One progress bar showing the latest phase's fraction (`done/total` of the most recent progress frame), not an invented whole-command percentage.
- Bar label carries percentage + fraction + context (cmd, `done/total`, file where present, with the existing MiB rendering for byte-counted phases).
- Bar sits below the status line and above the event log.
- While busy with no fraction yet available (before the first progress frame, `total==0`, or milestone-only `log` phases) the bar is indeterminate; on a terminal outcome (`done`/`error`/`cancelled`/`lost`, incl. `Ended`, and on CLI also when no terminal event exists after `Lost`) it clears. Gate-settled shapes (D3-A/D4-A/D7-A): GUI indeterminate = egui `ProgressBar::new(0.0).animate(true)` with label `working…` (egui 0.38 has no true indeterminate mode); TUI keeps its existing spinner row; CLI shows no bar until the first fraction frame.
- Tolerates the facts pinned in the issue: phases interleaved per verb, `done` resetting between phases, scoring legitimately ending with `done < total`, and progress frames preceding an `error` terminal. Never assume `done == total`.
- The live status line keeps behaving as today (still rewrites with progress detail, per the interview choice "Keep status, trim log").
- The event log is trimmed so progress lines no longer flood it (interview choice "Keep status, trim log"). Gate-settled rule (D2-A, extended by D7-A): GUI drops ALL `Event::Progress` lines (status rewrite unchanged); TUI Prompt live path drops them (REPL fallback unchanged); CLI suppresses stdout progress lines ONLY in the both-TTY interactive case — piped/redirected CLI output keeps its lines byte-identical.
- A comparable progress display beyond the GUI (interview choice "Expand beyond GUI"). Gate-settled surfaces (D1=C, D4=A, D7=A, D8=B): TUI Prompt-mode ratatui `Gauge` row + Assign busy-text append; CLI indicatif bar on stderr shown only when stdout+stderr are terminals and `TERM` is usable (generic verb path; `assign` flow unchanged).

## Acceptance direction

- Headless tests plus a manual GUI run: `cargo test -p gui` pins the model's structured progress state through interleaved phases, `done < total`, and progress-then-error; plus a manual long-command run where the user sees the bar behave.
- Visual rendering cannot be verified headlessly (see Initial scan), so the manual run is part of acceptance, not optional garnish.
- Acceptance for beyond-GUI surfaces (gate-settled D6=A/D9=B): TUI via existing headless `TestBackend` tests; CLI via new unit tests for the gate/clamp helpers + ALL existing piped-output lifecycle tests passing unedited + a mandatory manual PTY run (`script(1)`) with a piped control run, recorded in `04_impl.md`. The GUI manual run sits behind review barrier B1 after the GUI-bar task (D6=A); no second barrier for CLI (D9=B).

## Non-goals

- none stated by the user beyond the scope choices recorded in Clarifications. In particular, the issue's "gui only; wire unchanged" boundary was superseded in part by the interview selection "Expand beyond GUI" and gate D1=C (GUI+TUI+CLI surfaces), while the wire itself stays unchanged: #23 (scoring granularity), #24 (64KB framing cap), phase identity/weights, and core producer changes remain OUT of scope (D5=A). The one dependency addition is the CLI's `indicatif` crate (D8=B); it is not a wire/protocol change.

## Constraints & tradeoff priorities

- Tradeoff priority (user): "Honest fraction first" — never invent a total/percentage the wire does not support, even if the bar resets or jumps between phases.
- Bar meaning (user): latest phase fraction only, per Clarifications.
- The wire carries no phase id/name, no phase weights, and no global total; totals are learned per phase — scan facts below, not user preference.
- Existing architecture constraints from the scan (planner must preserve): GUI model/view split (`gui/src/model.rs` imports no toolkit/I/O, enforced by a headless test); GUI must not re-implement the shared line renderer (`cli::render`); `cli::session::Client` is not `Send` (worker-thread + channel pattern); architecture docs in `doc/architecture/` are the source of truth; `cargo fmt --all -- --check` clean and cargo tests run serially, never two at once.

## Initial scan (facts that shaped the interview)

- [scout] Issue #22 is OPEN, label `enhancement`, 0 comments; title/body as quoted above — https://github.com/ThomasFeher/phin/issues/22
- [scout] Entry point/touchpoints: `gui/src/main.rs:409,458-462` (`main()` → `eframe::run_native`), `Gui` struct `gui/src/main.rs:58-93`, `eframe::App::ui` at `gui/src/main.rs:315-346`, worker thread owning `cli::session::Client` at `gui/src/main.rs:178-269`.
- [scout] No structured progress state exists today: `UiModel { status: String, busy: bool, events: Vec<String>, … }` at `gui/src/model.rs:279-314`; `apply_event` at `gui/src/model.rs:337-359` folds every event into a rendered log line and, for `Event::Progress`, rewrites `status`, discarding the raw `cmd/done/total/file/unit`.
- [scout] Terminal handling: `apply_outcome` at `gui/src/model.rs:468-492` clears `busy` and sets `status` to `done`/`error`/`ended: …`/`lost: …`; while `busy`, submits are ignored (`model.rs:615-630`).
- [scout] Rendering today: `view::draw` at `gui/src/view.rs:20-95` shows the status label `status: {}` (`view.rs:22`), verb rows, and the scrollable `events` log (`view.rs:86-93`); no progress-bar widget anywhere in `gui/` (only hit is a "spinner-free" comment, `gui/src/main.rs:340`).
- [scout] Wire type: `Event::Progress(String, i64, i64, Option<String>, Option<String>)` = `(cmd, done, total, file, unit)` at `proto/src/event.rs:46-54`; `unit: Some("bytes")` means byte-counted, `None` means items; phases are independent with their own `total`.
- [scout] Producer side (#21, already done — do not redo): `PhaseStream`/`stream_phase` at `core/src/protocol/writer.rs:372-475`; per-phase producers (per-file download, tree encode, scoring, tables) at `core/src/protocol/analysis_work.rs:332-341,389-427,468-474,739-747,841-850`. #21 T1–T8 merged at HEAD `9e90450`, whose merge message cites follow-ups #22–#24.
- [scout] Within one `PhaseStream`, `done` is strictly greater than the last value and never past that call's `total`; `total==0` writes nothing (`writer.rs:384-389,451-463`). Phase totals are known only when the phase begins (`writer.rs:372-377`); `PhaseStream` carries only `cmd` and `last_done`, no phase name/id (`writer.rs:396-413`).
- [scout] Download is one phase per model file, distinguished on the wire only by `file` + `unit:"bytes"`; when no size is promised, milestone-only fallback emits `log` lines instead of progress (`analysis_work.rs:333-335,387-397`).
- [scout] Shared text shape: `render_progress` at `cli/src/render.rs:86-105` renders `progress [<cmd> ]<done>/<total>[ <file>]`, with a MiB pair for `unit=="bytes"`; the GUI reuses it and must not re-implement it (`model.rs:6,30-33,331-338`).
- [scout] GUI may forward batches of 2–3 commands; only the last batch outcome ends live state (`gui/src/main.rs:83-88,290-294`; `model.rs:671-676,694-699`), and the live status names only the first verb of a batch (`main.rs:242,266-268`).
- [scout] Model/view split is a gate: `gui/src/model.rs` has no toolkit/I/O imports (`model.rs:1-33`), enforced by `model_module_does_not_import_eframe` at `gui/tests/model_headless.rs:808`; widgets belong in `gui/src/view.rs` only (`view.rs:1-6,20`).
- [scout] Protocol contract: exactly one terminal (`result`/`error`/`cancelled`) per command, `progress`/`log` any number between (`doc/architecture/core-protocol.md:240-242`); counters never continue across phases (`core-protocol.md:255-268`); GUI-is-egui/no-financial-logic decision at `doc/architecture/architecture.md:242-244,416-420`.
- [scout] Tests today: headless pins for event-log lines and live `status`/`busy` strings at `gui/tests/model_headless.rs:104-185`; GUI tests are headless/no-window by design (`model.rs:1-2,27-29`; `main.rs:552-557`).
- [scout] TUI already has a `working…`/spinner pattern (`tui/src/app.rs:175,971,1077`) — a different crate from the issue's GUI scope; relevant now only because the interview selected expanding beyond the GUI.
- [scout] egui 0.38.0 (already a `gui` dependency, `gui/Cargo.toml:8-17`) exposes `ProgressBar::new(f32)` clamped to `[0,1]`, `show_percentage()`, and `animate(bool)` in the vendored crate (`~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/egui-0.38.0/src/widgets/progress_bar.rs:27,70,78`); no new dependency is needed for the widget type itself.

- UNVERIFIED: what "Expand beyond GUI" covers (TUI, CLI, or both) and what "comparable" means on each — would be verified by the user at the plan decisions gate.
- UNVERIFIED: exactly which log lines "trim log" drops or keeps (all `Event::Progress` lines? milestones? collapsed duplicates?) — would be verified by the user at the plan decisions gate.
- UNVERIFIED: whether the beyond-GUI expansion and log trimming change the issue's "wire unchanged" boundary, and whether #23/#24/core producers stay out of scope — would be verified by the user at the plan decisions gate.
- UNVERIFIED: visual appearance of any bar in a real window (GUI tests are headless by design) — would be verified by the manual acceptance run named under Acceptance direction.
- UNVERIFIED: whether some other plan directory already covers issue #22 — listing `.agents/plans/` was permission-denied to the specifier; the chosen directory `.agents/plans/2026-12-25_gui-progress-bar/` read as not existing, and no writes were attempted outside it.

## Open assumptions (for targeted research in /plan)

- "Latest phase" under interleaving and GUI batches of 2–3 commands means the most recently arrived progress frame wins (one bar, per the interview), even though it may flip between verbs/phases; research must confirm no ordering/threading subtlety breaks that reading (`owned_event` at `gui/src/main.rs:378-393`, `drain_events` at `gui/src/main.rs:280-294`).
- A structured, headless-testable progress state can live in `UiModel` alongside `status`/`busy`/`events` without breaking the model/view split or the existing headless pins (`model.rs:279-359,468-492`; `model_headless.rs:104-185,808`).
- The indeterminate busy window (no frame yet, `total==0`, milestone-only phases) is distinguishable in model state from a real fraction, given `total==0` emits no frames at all (`writer.rs:388-389,451-454`).
- "Clear on terminal" covers every terminal kind (`done`/`error`/`cancelled`/`lost`) and, for batches, happens only when the last outcome ends live state (`model.rs:468-492,671-699`; `main.rs:290-294`).
- Byte-counted phases can reuse the existing MiB rendering shape for the bar label without re-implementing `cli::render` (`cli/src/render.rs:86-105`; `model.rs:331-338`).
- The beyond-GUI surfaces already receive the same `Event::Progress` frames, so expansion might need no wire change — research must confirm what TUI (`tui/src/app.rs:175,971,1077`) and CLI (`cli/src/render.rs:86-105`) currently do with them before assuming anything.
- Trimming progress lines from the GUI log does not break pinned log-line expectations beyond the specific lines the user agrees to drop (`model_headless.rs:104-136`).

## Clarifications

- What should the bar represent? -> "Latest phase fraction (Recommended)"
- What text should accompany the bar (issue says 'percentage/fraction widget')? -> "Percentage + fraction + context (Recommended)"
- Lifecycle while busy with no fraction yet, and after a terminal outcome (noting scoring can end `done<total`)? -> "Indeterminate busy, clear on terminal (Recommended)"
- How should the existing live status line and event log behave alongside the bar? -> "Keep status, trim log"
- Where should the bar sit in the window? -> "Below status, above log (Recommended)"
- Is the issue's "gui only; wire unchanged" boundary the scope, including leaving #21's producers, the TUI/CLI, and follow-ups #23/#24 untouched? -> "Expand beyond GUI"
- How will 'done' be judged for this task? -> "Headless tests + manual GUI run (Recommended)"
- Tradeoff priority if honest wire data and a polished-looking bar conflict? -> "Honest fraction first (Recommended)"

## Gate amendments

Applied at the plan gate (decisions queue: 02_decisions.md, canonical). One line per affecting decision:

- D1=C — "Expand beyond GUI" covers GUI + TUI + CLI (not GUI+TUI only as first recommended); supersedes the issue's "gui only" surface boundary, not its wire boundary.
- D2=A — "trim log" = drop ALL `Event::Progress` lines from the GUI log and the TUI live (Prompt) log; status-line rewrites and all other lines unchanged; REPL fallback keeps its lines.
- D3=A — Label is custom text `"{pct}% {render_progress(...)}"` (`render_progress` made `pub` in cli; MiB shape reused, not re-implemented); GUI indeterminate = egui `new(0.0).animate(true)` labelled `working…` (no true indeterminate widget exists in egui 0.38; `show_percentage()` unused).
- D4=A — TUI: Prompt-mode dynamic `Gauge` row (present only with a fraction snapshot; spinner row otherwise) + Assign busy-status text append; no Assign layout change.
- D5=A — Wire/protocol unchanged; no phase id/name/weights/global total; #23, #24, and core producer changes stay out of scope as separate follow-ups.
- D6=A — Review barrier B1 after the GUI-bar task: manual GUI run gates TUI/CLI/docs tasks (they are provisional until B1).
- D7=A — CLI: indicatif bar on **stderr**, shown only when BOTH stdout and stderr are TTYs and `TERM` is usable; stdout progress lines suppressed only in that case (piped output byte-identical, existing lifecycle pins unedited); generic verb path only, `assign` unchanged; bar also cleared in post-run handling so `Lost` (no terminal event) clears.
- D8=B — CLI bar mechanism is the `indicatif` crate (new cli dependency, chosen over a hand-rolled ANSI bar); its absence from the local registry cache at plan time is UNVERIFIED for the implementation environment — the CLI task's first step verifies the fetch and stops/logs if unavailable rather than substituting silently.
- D9=B — No second (CLI) barrier: the manual PTY run is mandatory in-task CLI acceptance recorded in `04_impl.md`; B1 is the only checkpoint.

Research (01_research.md S1-S8) settled the spec's open assumptions as follows: latest-frame-wins needs no ordering fix (worker sequential, batch outcome gating already in `gui/src/main.rs`); the structured snapshot lives headlessly in `UiModel` without breaking the model/view split; `total==0` emits no frames so indeterminate is "no snapshot while busy"; the TUI gauge row costs one visible log line and leaves `page_height` stale-by-1 for PageUp/Down only (accepted); CLI piped output is test-pinned and must not change. Still genuinely UNVERIFIED (execution-time verifications, named in the plan): real-window visual appearance (B1), warm-store manual-run timing (harmless — bar is frame-driven), indicatif fetch availability + PTY-manual precedent (T4 step 1 / step 8), GitHub bodies of #23/#24 beyond in-repo refs (not needed under D5=A).

## Handoff

Status: ready
Next: ./01_research.md
Open questions for planning:
- None — all four gate questions resolved at the gate (see Gate amendments above; remaining UNVERIFIED items are execution-time verifications named there, not planning questions).




