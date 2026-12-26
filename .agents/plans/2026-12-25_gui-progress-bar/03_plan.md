---
type: plan-overview
title: GUI progress bar for long-running commands (issue #22)
---
Spec: [00_spec.md](./00_spec.md)
Research: [01_research.md](./01_research.md) · Decisions: [02_decisions.md](./02_decisions.md)
# Plan
Date: 2026-12-25
Goal: Show a real progress bar for long-running commands, driven by the latest streamed phase fraction (GUI, TUI Prompt, and interactive CLI per gate D1=C), without inventing wire data.
Plan format: detailed-v4
Plan status: ready

## At a glance

**User-facing changes**
- GUI (`cargo run -p gui`, window): during a long command a progress bar appears directly under the `status:` line and above the event log. Before: only scrolling `progress …` text lines in the log + live status rewrites. After: bar filled to the latest phase fraction with label `42% progress import 12/30 bank_a.pdf` (MiB form for downloads, e.g. `42% progress analyze 211/470 MiB model.safetensors`); while busy before any fraction it animates with `working…`; on done/error/cancelled/lost it clears. Progress lines no longer flood the event log (status line behavior unchanged).
- TUI (`cargo run -p tui`, Prompt screen): gains the same honest fraction as a gauge row between the log and input line (label `42% progress import 12/30 bank_a.pdf`); before any fraction the existing spinner/`working…` row is the busy indicator. The live screen log stops accumulating progress lines; the Assign screen's busy text appends the fraction. The legacy REPL fallback is unchanged.
- CLI in a real terminal (`phin-cli import …` with stdout+stderr as terminals): a progress bar redraws on the stderr line at the bottom with the same label (`42% progress import 12/30 bank_a.pdf`); stdout progress lines no longer scroll past — other lines (log, result) still print. Before the first fraction there is no bar (no spinner). On done/error/lost the bar line clears. **Piped/redirected CLI output is byte-identical to today** (`phin import … | grep …` still gets its `progress …` lines); the interactive `assign` flow is unchanged.
- No commands, flags, wire formats, or data files change for the user.

**Architectural changes**
- `gui/src/model.rs`: new headless `ProgressSnapshot{cmd,done,total,file,unit}` + `UiModel.progress: Option<ProgressSnapshot>`; `apply_event` records latest frame (total<=0 -> None), stops logging progress lines (D2-A); `apply_outcome` clears it. No main.rs/worker changes (batch gating already in `drain_events`).
- `gui/src/view.rs`: renders egui `ProgressBar` (0.38.0, already a dep — no new dependency) between status label and pending row (D3-A label/indeterminate shape).
- `cli/src/render.rs`: `render_progress` becomes `pub` (one word) so GUI/TUI labels reuse the pinned MiB renderer instead of re-implementing it.
- TUI: `tui/src/app.rs` own `ProgressState` field + ratatui `Gauge` (already in ratatui 0.30.2, no new dep); live path trims progress log lines; REPL path untouched.
- CLI: new dependency `indicatif = "0.18"` in `cli/Cargo.toml` (D8=B; transitive `console/portable-atomic/once_cell/unit-prefix` expected in Cargo.lock) + `cli/src/main.rs` both-TTY/TERM gate, stderr bar, post-run clear for `Lost`. `cli/src/session.rs`/`assign.rs`/`render.rs` (beyond T2's `pub`) untouched; renderer contract preserved (no control codes in `render_event`).
- Breaking changes: none to wire/protocol/data (D5-A). Dependency change: CLI gains indicatif (above). Test-visible only: two existing pins change (GUI log no longer contains the progress line; TUI t4 live test redraws around a gauge row); CLI piped pins must pass UNEDITED.
- Docs: `doc/architecture/architecture.md` progress-rendering sentence updated in T5 (precedent: prior GUI feature).

**Estimated size**
- ~280-460 production LOC (medium confidence), 10 files (incl. generated Cargo.lock), 5 tasks; per-row detail in the Timeline. Test LOC additional (~290-440).

**User interactions**
- B1 review barrier after T2 (D6=A): manual GUI run, then T3/T4/T5 proceed. No second barrier (D9=B — CLI manual PTY run is in-task acceptance). Longest unattended stretch: T3..T5 (~170-280 LOC) after B1 passes; pre-B1 stretch T1..T2 (~110-180 LOC).

**Risks / UNVERIFIED**
- Visual look of the animated-0.0 indeterminate bar and label spacing cannot be verified headlessly — B1 manual run is the verification (D6). TUI gauge row leaves `page_height` stale-by-1 while visible (PageUp/Down step only, S7) — accepted in T3 brief. CLI: indicatif fetch UNVERIFIED in this environment (absent from Cargo.lock/cache, S8 §3) — T4 step 1 verifies the fetch and stops/logs if unavailable (D8=B stop rule); PTY manual run has no in-tree precedent (`script(1)` on host).

## Context (applies to every task)
- Goal / success shape: a user running a long command sees an honest latest-phase progress bar (GUI window; TUI Prompt gauge; interactive CLI stderr bar) that never fabricates a whole-command percentage, shows a busy state with no fraction (GUI animated `working…`, TUI spinner, CLI no bar yet), clears on every terminal kind, and coexists with today's live status line; the GUI event log / TUI live log / interactive-CLI stdout no longer flood with progress lines, while piped CLI output is byte-identical to today.
- Non-goals: no wire/protocol change, no phase ids/weights/global total (D5-A); no #23 scoring-granularity or #24 framing work; no CLI bar in the assign flow or when piped (D7-A); no CLI indeterminate spinner; no changes to producers (#21 done, do not redo); status-line rewriting behavior unchanged; renderer (`render_event`) gains no terminal control codes.
- Architecture / conventions: GUI model/view split — `gui/src/model.rs` imports no toolkit/I/O, enforced by substring gate test `gui/tests/model_headless.rs:808-838`; widgets only in `gui/src/view.rs`. GUI/TUI/CLI must reuse `cli::render` (`render_event`, and `render_progress` after T2 makes it pub) — never re-implement line rendering. `cli::session::Client` is not `Send` (worker thread + channels, already implemented, do not touch). Architecture docs are source of truth (`doc/architecture/`). egui 0.38.0 already a gui dep; ratatui 0.30.2 already a tui dep (both no-new-dep); CLI gains `indicatif = "0.18"` (D8=B) — the plan's only new dependency.
- Build / test / lint commands: `cargo fmt --all -- --check` clean (run `cargo fmt --all` before committing, reformat in its own commit); tests SERIAL, never two cargo-test invocations at once: `cargo test -p gui`, `cargo test -p tui`, `cargo test -p cli` per task, `cargo test --workspace` serially for the final gate (AGENTS.md:11-13).
- Environment facts: workspace members proto/core/cli/tui/gui/plugins/tests (root Cargo.toml:1-12); GUI tests headless by design (no window/dev-deps); TUI rendering tests use ratatui `TestBackend`.
- Global decisions (gate-settled, see Decision log): D1=C all three surfaces; D2=A trim progress lines where a bar shows (CLI: only both-TTY, D7=A); D3=A custom label via pub `render_progress`, GUI indeterminate = animated 0.0 + `working…`; D4=A TUI Prompt Gauge + Assign status text; D5=A wire unchanged, #23/#24 out; D6=A barrier B1 after T2; D7=A CLI stderr both-TTY gate, assign unchanged; D8=B indicatif (fetch stop-rule in T4); D9=B no B2 (CLI PTY run in-task).
- Definitions: "latest phase fraction" = most recent `Event::Progress` frame's done/total (wire carries no phase identity — research S3). "Snapshot" = the retained raw tuple in model state. Terminal kinds at model level: `Outcome::{Done,Error,Ended,Lost}` (Cancelled folds to Done upstream, session.rs:246-248).

## Timeline
One row per task and review barrier, in execution order (row order IS the schedule). The review row sits immediately after its anchored task; `notes` names only the later tasks the checkpoint makes provisional.
| id | kind | title | depends on | files | success check / user test | size | notes |
|----|------|-------|------------|-------|---------------------------|------|-------|
| T1 | task | [T1 - GUI structured progress snapshot + log trim](./03_plan_T1_gui-progress-model.md) | - | gui/src/model.rs, gui/tests/model_headless.rs | `cargo test -p gui` | 2 files / ~70-110 prod LOC / ~900 tok | - |
| T2 | task | [T2 - GUI ProgressBar widget + shared label renderer](./03_plan_T2_gui-progress-bar-view.md) | T1 | gui/src/view.rs, cli/src/render.rs | `cargo test -p gui -p cli` + B1 manual script | 2 files / ~40-70 prod LOC / ~800 tok | - |
| B1 | review | User review barrier - manual GUI run (bar fill/label, indeterminate `working…`, clear-on-terminal, log no longer floods) | T2 | - | user test: manual GUI run per T2 user-test script — bar behaves per spec on a real window | - | D6; makes T3, T4, T5 provisional |
| T3 | task | [T3 - TUI gauge row from same fraction](./03_plan_T3_tui-progress-gauge.md) | T2 | tui/src/app.rs, tui/tests/tui_lifecycle.rs | `cargo test -p tui` | 2 files / ~90-140 prod LOC / ~1,100 tok | Provisional until: B1 |
| T4 | task | [T4 - CLI indicatif progress bar (stderr, both-TTY gate)](./03_plan_T4_cli-indicatif-bar.md) | T2 (scheduled after T3) | cli/Cargo.toml, Cargo.lock, cli/src/main.rs | `cargo test -p cli` + manual PTY/piped record | 3 files / ~70-110 prod LOC / ~1,150 tok | Provisional until: B1 |
| T5 | task | [T5 - Architecture doc update + final serial verification](./03_plan_T5_docs-final-verification.md) | T4 | doc/architecture/architecture.md | `cargo fmt --all -- --check` + `cargo test --workspace` (serial) | 1 file / ~10-30 LOC / ~650 tok | Provisional until: B1 |

## Findings log (planning)
- [scout S1] GUI model discards raw progress tuple, logs every event, outcome clears busy only — gui/src/model.rs:337-359,468-492
- [scout S1] Batch gating (outcome only at pending==0) already in main.rs drain:290-295; worker sequential, latest frame wins by overwrite
- [scout S2] egui ProgressBar: no indeterminate mode; text()/show_percentage() mutually exclusive; animate+0.0 is the busy shape — vendored egui-0.38.0 progress_bar.rs:27-37,62-85,111
- [scout S3] Wire: no phase id/weights/global total; total==0 emits nothing; scoring can end done<total — proto/src/event.rs:46-54, writer.rs:396-475, core-protocol.md:255-268
- [scout S3] render_progress private, MiB shape pinned by cli tests — cli/src/render.rs:97-127
- [scout S4] TUI logs progress lines, spinner only, no Gauge used, TestBackend harness exists — tui/src/app.rs:965-1032, tui/tests/tui_lifecycle.rs:518-562,574
- [scout S5] CLI stdout is line-contract, no TTY detection, no progress crate — cli/src/main.rs:92-107, cli/tests/cli_lifecycle.rs:708-887
- [scout S6] egui accepted, UI-renders-progress already architectural; no duplicate #22 plan; #23 producers / #24 transport.rs:257 cap are separate issues
- [scout S7] page_height draw-exempt (PageUp/Down only); dynamic gauge row = -1 visible log line, alignment preserved; sole UiModel/TuiApp literals inside new(); manual run = build workspace first, `cargo run -p gui -- --data-dir=PATH` — tui/src/app.rs:153-156,868-878,1062-1115; gui/src/main.rs:482-548
- [scout S8] CLI hooks: generic closure prints every event, no kind branching (`cli/src/main.rs:92-107`); post-run match is the only `Lost` point (`:108-115`); `session::Client::run` callback-before-classify (`cli/src/session.rs:191,240-251`); assign loop separate + prompt-interleaved (`cli/src/assign.rs:436-473`)
- [scout S8] `std::io::IsTerminal` available (toolchain 1.100.1); workspace precedent gates stdin+stdout (`tui/src/main.rs:301-304`); zero ANSI/`\r` writes and zero width sources in cli
- [scout S8] indicatif absent from Cargo.lock + local cache (fetch UNVERIFIED); 0.18.6 API: `new(len)` stderr default, template `{percent}% {msg} {wide_bar}`, `finish_and_clear`/`suspend`, TERM-unset/dumb auto-hide — docs.rs (01_research.md S8)
- [scout S8] Piped CLI pins forbid any piped-path change (`cli_lifecycle.rs:708-887,1041-1051`); no PTY harness in-tree; host `script(1)` available without precedent

## Decision log (planning)
Finalized at the gate from 02_decisions.md (canonical record there; D7-D9 appended in Part B after D1=C contradicted the B-shaped draft, then answered interactively):
| # | decision | rationale | decider | status |
|---|----------|-----------|---------|--------|
| D1 | C: GUI + TUI + CLI (user over the B recommendation) | Recorded interview choice kept in full; CLI cost accepted and pinned by D7/D8/D9 | user | JUSTIFIED |
| D2 | A: drop all `Event::Progress` lines from GUI log + TUI live log (CLI: only both-TTY, per D7) | "trim log" intent / #22 not-a-wall-of-text; total==0 case unreachable on today's wire | user | JUSTIFIED |
| D3 | A: custom `"{pct}% {render_progress}"` text (render_progress made pub); indeterminate = `new(0.0).animate(true)` + `working…` | egui text()/show_percentage() mutually exclusive, no indeterminate mode (S2); reuse pinned MiB renderer | user | JUSTIFIED |
| D4 | A: TUI Prompt-mode Gauge row + Assign busy-text append | Long commands live in Prompt; Assign layout untouched | user | JUSTIFIED |
| D5 | A: wire unchanged; #23/#24/core producers out | No phase identity/weights on wire — whole-command % would be invented; separate issues own #23/#24 | user | JUSTIFIED |
| D6 | A: review barrier B1 after T2 | Visuals unverifiable headlessly; pattern user-approved before TUI/CLI clone it | user | JUSTIFIED |
| D7 | A: CLI bar on stderr, both-TTY + TERM-usable gate (suppress stdout progress lines only then, generic path only, assign unchanged); clear also post-run for `Lost` | Workspace both-streams TTY precedent; piped contract provably untouched; assign prompts dominate its UX | user | JUSTIFIED |
| D8 | B: indicatif crate for the CLI bar (user over the hand-rolled recommendation) | Width-adaptive template, 20 Hz throttle, TERM auto-hide valued over dep-free determinism; fetch risk mitigated by T4 step-1 stop-rule | user | JUSTIFIED |
| D9 | B: no B2 barrier — CLI manual PTY run is in-task acceptance | B1 already gates the cloned pattern; only docs follow CLI and can record observed behaviour | user | JUSTIFIED |

## Coverage check
| requirement / user goal | task(s) | how verified |
|-------------------------|---------|--------------|
| Bar shows latest phase fraction (done/total of most recent frame), resets/jumps honestly between phases | T1 (+T2 view, T3 TUI, T4 CLI) | T1 headless snapshot tests (interleave/reset); B1 manual run; T4 unit clamp tests + PTY run |
| Label: percentage + fraction + context (cmd, file, MiB for bytes) | T2 (T3/T4 labels) | label built from cli::render::render_progress (shape pinned by cli tests); B1 visual; T4 template `{percent}% {msg}` |
| Bar below status line, above event log | T2 | view.rs insertion after status label (line 22); B1 visual |
| Indeterminate while busy w/o fraction; clears on done/error/cancelled/lost | T1+T2 (T3 spinner/Gauge; T4 hidden-until-fraction + post-run clear) | T1 outcome/total<=0 tests; B1 manual incl. error path; T4 terminal + Lost clear paths |
| Tolerates interleaving, done<total scoring end, progress-then-error; never assumes done==total | T1 (+T3, T4 clamps) | named headless tests in T1/T3/T4 briefs |
| Status line keeps behaving as today | T1 | existing pin live_status_and_busy_track_a_running_command stays green (status asserts unchanged) |
| Event log trimmed of progress flooding | T1 (T3 live path; T4 stdout only both-TTY) | updated events_render_into_log pin (D2-A); B1 visual; T4 PTY transcript |
| Comparable display beyond GUI (D1=C) | T3 (TUI), T4 (CLI) | TUI TestBackend tests; CLI unit tests + unedited piped lifecycle pins + manual PTY/piped record |
| Piped CLI output byte-identical | T4 | zero-edit cli_lifecycle pins (`t6`, stderr-empty) green under `cargo test -p cli`; piped control run in T4 step 8 |
| Headless tests + manual GUI run acceptance | T1,T2,T3 tests; B1; T4 in-task PTY (D9=B) | cargo test -p gui/-p tui/-p cli; B1 script; PTY record in 04_impl.md |
| Wire unchanged; #23/#24/core producers untouched | all (Out of scope) | D5-A; no proto/core files in any task (cli dep is not a wire change) |
| Architecture docs current | T5 | doc paragraph names all shipped surfaces; fmt + serial workspace test green |

## Handoff
Status: ready
Next: ./04_impl.md
