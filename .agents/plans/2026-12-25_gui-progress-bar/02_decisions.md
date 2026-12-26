---
type: decisions-gate
title: GUI progress bar for long-running commands — decisions
status: resolved
---
Spec: [00_spec.md](./00_spec.md)
Research: [01_research.md](./01_research.md)
Draft plan: [03_plan.md](./03_plan.md)

# Decisions gate

Answer each entry: set `Status: answered` and fill `Answer` (option letter or
your own decision) plus `Rationale` if you want it on record. Then re-run
`/plan` on this directory. Or resume `/plan` and walk the queue interactively —
answers are written here immediately; this file is canonical.

## Queue

### D1 - What does "Expand beyond GUI" cover? [kind: scope]
Question: The interview selected expanding a comparable progress display beyond the GUI, unspecified. Which surface(s) get a bar in this plan?
Context: GUI bar is spec-pinned (00_spec.md Desired behavior). TUI today logs every progress frame as text, has a TestBackend harness and unused ratatui Gauge (research S4). CLI prints one line per event to stdout unconditionally — no TTY detection, no progress crate, line-wise pipe consumption pinned by tests (S5); a CLI bar needs TTY gating + likely a new dependency (indicatif absent everywhere, S6).
Options:
- A: GUI only — treat "Expand beyond GUI" as superseded on reflection; TUI/CLI keep today's text progress lines. Smallest plan (T1,T2,T4).
- B: GUI + TUI (Prompt mode) — TUI gains a Gauge row driven by the same latest-phase fraction; CLI unchanged (its progress lines already show the honest fraction). Wire unchanged.
- C: GUI + TUI + CLI — also a TTY-gated CLI bar (new dependency + stdout-contract risk; piped output must stay byte-identical lines).
- D: GUI + CLI only — TUI keeps spinner+log lines; CLI gains TTY bar as in C.
Recommendation: B — TUI has the harness and widget ready with no new dependency; CLI's existing lines already are its comparable display, and a CLI bar is the only option that touches the stdout/pipe contract (S5). A discards the recorded interview choice for no saving beyond dropping T3.
Affects: spec Desired behavior/Non-goals (scope of #22 "gui only" supersession); T3 (TUI Gauge) included/excluded; T4 docs wording; D2/D4 only bite if TUI included.
Status: answered
Answer: C
Rationale:

### D2 - Exactly which log lines does "trim log" drop? [kind: design]
Question: With a bar (and status line) showing progress, which event-log lines are removed, in the GUI (and in TUI if D1 includes it)?
Context: Today GUI `apply_event` pushes EVERY event incl. progress into `events` and rewrites status (model.rs:347-352, S1); TUI live path likewise logs progress lines (app.rs:1003-1005, S4). Spec: "Keep status, trim log" — status behavior unchanged.
Options:
- A: Drop all `Event::Progress` lines from the GUI log (keep status rewrite; keep `log`/milestone, result/error/cancelled lines). If TUI in scope (D1=B/C): same drop in the live TUI screen path only; TUI legacy REPL fallback and CLI keep their lines (they have no bar).
- B: Drop progress lines only when a fraction is showing (total>0); keep total==0/milestone-adjacent progress lines (wire emits nothing for total==0, S3, so near-identical to A but a special case).
- C: Keep all lines, collapse consecutive duplicates (new collapsing state; status+bar still added — log still grows during download phases, partially defeating the interview choice).
Recommendation: A — matches "trim log" intent and the Issue #22 "not a wall of text"; B's kept-lines case is unreachable on today's wire (total==0 emits nothing).
Affects: T1 (GUI model push rule + updated pin `events_render_into_log`), T3 if TUI included (live-path trim, t4 test update); spec Desired behavior log-trim bullet.
Status: answered
Answer: A
Rationale:

### D3 - Bar label + indeterminate rendering shape (egui constraints) [kind: design]
Question: egui 0.38 `ProgressBar` has NO true indeterminate mode, and `text()`/`show_percentage()` overwrite the same field (mutually exclusive). How are the spec's label (percentage + fraction + context, MiB for bytes) and busy-no-fraction state rendered?
Context: S2/S3: only constructor `new(f32)` clamped; `animate(true)&&progress<1` pulses + repaints; `render_progress` (MiB shape) is private in cli (render.rs:97). Status line keeps today's full progress line.
Options:
- A: Custom text always: determinate label `"{pct}% {render_progress(...)}"` (pct = floor(done*100/total) clamped 0..100 on raw counters; render_progress made `pub` — one-word cli change, existing unit tests already pin its shape); busy-no-fraction = `ProgressBar::new(0.0).animate(true).text("working…")`. `show_percentage()` never used.
- B: `show_percentage()` for determinate + a separate caption label under the bar with fraction/context; indeterminate = `new(0.0).animate(true)` with no text. Two widgets to keep in sync; percentage style is egui's truncation, caption duplicates render_progress logic unless made pub anyway.
- C: No bar widget until first fraction (busy shows status only) — contradicts spec "indeterminate while busy".
Recommendation: A — one widget, label carries exactly the spec'd triple, reuses the pinned MiB renderer instead of re-implementing it (spec constraint). `new(0.0).animate(true)` is the closest honest busy shape; it is NOT a fake fraction because label says `working…`, not `0%`.
Affects: T1 (snapshot fields model must retain), T2 (view widget + cli render_progress pub), spec Desired behavior indeterminate bullet (wording "indeterminate" = animated-0.0 shape).
Status: answered
Answer: A
Rationale:

### D4 - TUI placement/detail (only if D1 includes TUI) [kind: design]
Question: Where does the TUI fraction display live — Prompt mode only, or also Assign screen? Rendered how?
Context: S4: Prompt layout is log+input with transient `working…` row inside the log Paragraph; Assign busy is static text in its last row; `page_height` accounting assumes exactly one non-log row (exact knock-ons: research S7 pending). ratatui `Gauge` panics out of range — clamp required. Spinner already serves as TUI indeterminate.
Options:
- A: Prompt-mode Gauge row (dynamic row present only while a fraction snapshot exists; busy-no-fraction keeps existing spinner row) + Assign status row appends latest `"{pct}% {render_progress}"` text when a snapshot exists (no new Assign row). Live-path log trim per D2-A.
- B: Gauge rows in both Prompt and Assign (Assign layout gains a row; its queued fetch/set commands are short-lived, so the row would mostly show during list-unclassified scoring).
- C: Text-bar line appended to the transient working row (no Gauge widget, no layout change): `"████ 42% progress import 12/30 bank_a.pdf"`. Cheapest, but not a real widget and hand-rolled width math.
Recommendation: A — Prompt is where long commands (import/analyze/report) run; Assign gets the same honest text without layout surgery. C is the fallback if S7 shows Gauge-row layout/page_height costs more than expected.
Affects: T3 (tui/src/app.rs layout/draw, TuiApp progress field, tests); spec Desired behavior beyond-GUI bullet.
Status: answered
Answer: A
Rationale:

### D5 - Wire / core boundary: #23, #24, phase identity [kind: spec-amendment]
Question: Does this plan stay wire-unchanged with #23/#24/core producers out of scope (Issue #22's original boundary), or absorb any of them?
Context: S3/S6: wire has no phase id/name/weights/global total (core-protocol.md:255-268) — any whole-command % is invented (spec tradeoff "Honest fraction first"). #23 (scoring granularity) touches the same scoring producers; #24 (64KB framing) is the shared transport cap — both are separate filed issues with their own acceptance.
Options:
- A: Wire unchanged; no proto/core changes; #23/#24 stay separate follow-ups. Bar consumes existing frames only (GUI per spec; TUI/CLI per D1).
- B: Add phase id/name to the wire (protocol doc + producer + all consumers change; enables phase-stable bars) — larger, breaking-ish, needs its own spec reasoning about weights.
- C: A + pull #23 scoring granularity into this plan so scoring phases emit more frequent frames (producer change, no wire change).
Recommendation: A — the spec's interview already superseded "gui only" for surfaces, not for wire honesty; B/C each deserve their own plan. Note A still permits the one-word `cli::render_progress` pub change (D3) — that is not a wire change.
Affects: spec Non-goals/Constraints (freeze wording); all tasks' Out of scope; T4 docs (no protocol doc change under A).
Status: answered
Answer: A
Rationale:

### D6 - Checkpoint: manual GUI acceptance barrier after the GUI bar [kind: checkpoint]
Question: Visual rendering cannot be verified headlessly (spec). Accept a review barrier B1 after T2 (GUI bar task): implementation pauses for your manual GUI run — long command on screen, bar/label/indeterminate/clear-on-terminal behavior — before T3 (TUI pattern repeat) and T4 proceed?
Context: Review-barrier criteria fit: first implementation of a new pattern (structured snapshot -> bar) that T3 would repeat; user-facing milestone whose taste (label wording, animated-0.0 indeterminate look, placement vs pending/tables rows) should shape the rest. Cost: one manual run (minutes) + your feedback; no prototype file (the T1+T2 slice itself is the testable artifact, a throwaway prototype would duplicate it). B1 makes T3/T4 provisional until you pass it.
Options:
- A: Accept B1 after T2 (recommended) — T3, T4 marked Provisional until B1.
- B: No checkpoint — manual GUI run is just T2's acceptance criteria inside the task; T3 proceeds on the pattern sight-unseen.
- C: Prototype P1 before T1 instead (throwaway GUI slice to settle label/indeterminate look first) — settles D3's visual questions earlier at the cost of building the bar twice.
Recommendation: A — cheapest point where reality (a real window) can veto wording/placement before it's cloned into the TUI; C duplicates T2 work for a widget-grade unknown already narrowed by S2.
Affects: 03_plan.md ## Checkpoints (new B1 row); T3/T4 Provisional-until-B1; T2 acceptance (manual script becomes B1's user test).
Status: answered
Answer: A
Rationale:

## Validation notes (Part B, fail-closed — not yet resolved)

- D2=A, D3=A, D4=A, D5=A, D6=A are all consistent with the draft tasks as written.
- D1=C (GUI + TUI + CLI) CONTRADICTS the draft plan: the draft was built for
  recommendation B, so `03_plan.md` says "CLI unchanged on the recommended
  path", T3's Out of scope excludes CLI, and no CLI task/brief exists.
  Research S5 shows a CLI bar is the only option touching the stdout/pipe
  contract (no TTY detection, no progress crate today). Finalizing as-is
  would freeze a plan that does not implement the recorded answer.
- Therefore the plan CANNOT be finalized yet. Missing before freeze:
  (a) scouted CLI implementation facts (exact event-loop hook points in
  `cli/src/main.rs` + `cli/src/assign.rs`, TTY-detection idiom available in
  this workspace/toolchain, dependency situation in manifests/lockfile);
  (b) new gate entries for the CLI bar's output channel + piped-output rule
  and its dependency choice — neither was specified by D1-C beyond
  "TTY-gated CLI bar (new dependency + stdout-contract risk; piped output
  must stay byte-identical lines)".
- Status remains `awaiting-user`. No spec freeze, no plan finalize, until
  the CLI task exists in the draft and (a)+(b) are answered in this file.
- Note also: D1=C makes the draft `## At a glance` size/scope and the T4
  (docs) surface list stale; both must be reconciled at finalize.
- RESOLVED (Part B walkthrough): S8 facts added to 01_research.md; D7=A,
  D8=B, D9=B answered interactively and written above immediately. The
  draft gained a CLI task (new T4, indicatif, stderr both-TTY gate,
  assign unchanged, post-run `Lost` clear, PTY acceptance per D9=B),
  docs renumbered to T5, At-a-glance/task index/checkpoints/decision log
  reconciled, and the spec frozen. Queue fully answered — no open or
  contradictory entries remain. D8=B's fetch risk is encoded as T4
  step 1's stop-rule (verify fetch, else stop/log — no silent hand-roll).
- S8 scout facts added to 01_research.md (Part B). The CLI sub-decisions
  below (D7 channel/suppression, D8 mechanism/dependency, D9 checkpoint)
  are appended OPEN; walk them interactively — answers are written here
  immediately and this file stays canonical.

### D7 - CLI bar: output channel + when stdout progress lines are suppressed [kind: design]
Question: A CLI bar must draw somewhere and must not corrupt the piped stdout contract (existing tests pin: piped stdout delivers the first progress line *while running*, S8 §6). Where does the bar draw, under what gate is it shown, and when (if ever) are `progress` lines suppressed from stdout? Does the assign branch get a bar?
Context: Generic loop prints EVERY event to stdout (`cli/src/main.rs:92-107`, closure has no kind branching); renderer contract forbids terminal codes in `render_event` (`cli/src/render.rs:5-6,11-12`). Workspace TTY precedent gates on BOTH streams (`tui/src/main.rs:301-304`). `Lost` emits no terminal event — clearing must also happen in the post-run match (`main.rs:108-115`, S8 §1/§7). Assign prompts interleave stdout/stdin and suppress terminals (`cli/src/assign.rs:436-473`).
Options:
- A: Bar on **stderr**, shown only when BOTH stdout and stderr are TTYs (`std::io::IsTerminal`, idiom at `tui/src/main.rs:304`). Only in that both-TTY case are `progress` lines suppressed from stdout (the bar replaces them; all other lines unchanged). In every other case (piped/redirected either stream) no bar, stdout lines byte-identical. Generic verb path only; **assign branch unchanged** (prompts dominate; its progress lines keep printing). Clear/finish in the post-run outcome match so `Lost` clears too.
- B: Bar on stderr whenever *stderr* is a TTY; stdout progress lines ALWAYS printed unchanged (even interactively). Purest stdout contract, but on a real terminal the scrolling stdout lines + stderr bar fight (wall of text remains on TTY use — the thing #22 complains about).
- C: Bar on **stdout** itself when stdout is a TTY (in-place `\r` redraw of the progress line position), suppressing progress lines only then; piped stdout byte-identical. One-stream gate, but the bar then shares the data stream — any TTY consumer capturing stdout terminal-style sees control codes, and clearing/ordering vs the next `println!` is fiddlier.
- D: As A, but ALSO a per-`run_command` bar in the assign branch (`cli/src/assign.rs:436-473`, cleared before reprompt/summary). Consistent surface, most moving parts (S8 §7 prompt interleaving), for the surface whose commands are mostly short listings.
Recommendation: A — both-TTY gate is the workspace's own precedent; piped output (the tested contract, incl. `phin import | grep`) is provably untouched; interactive terminals get exactly the GUI/TUI behaviour (bar replaces progress flood). Assign stays as today because its prompt loop, not progress volume, is the UX there.
Affects: new CLI task (main.rs closure branch + post-run clear; assign.rs untouched under A); spec Desired-behavior beyond-GUI bullet; D2-A trim wording extended to "trim where/when a bar shows; piped CLI keeps lines".
Status: answered
Answer: A
Rationale: Answered interactively in the Part B walkthrough (stderr bar, both-TTY gate, assign unchanged).

### D8 - CLI bar mechanism: new dependency vs hand-rolled [kind: design]
Question: With the channel settled in D7, what draws the bar? (Label is pinned by D3-A either way: `"{pct}% {render_progress}"`.)
Context: S8 §3/§4/§5: `indicatif` 0.18.6 is absent from Cargo.lock AND the local registry cache (new fetch UNVERIFIED); it auto-hides off-TTY/dumb-TERM, throttles (20 Hz), adapts to terminal width, and offers `finish_and_clear()`/`suspend()`. Hand-rolled has no width source in cli today (only tui-internal size calls), no `\r`/ANSI precedent anywhere in workspace Rust, and must live in the bin layer (renderer contract) — but a pure format function is unit-testable headlessly, unlike a hidden-when-piped widget. cli deps today are only `proto,core,serde_json` (lean by design, S8 §3).
Options:
- A: **Hand-rolled ANSI bar in the cli bin layer, no new dependency.** Format function (pure, unit-tested): `\r` + fixed-format bar segment + `"{pct}% {render_progress}"` + clear-to-EOL, to stderr, flushed per redraw; redraw only when the displayed counters change; gate additionally off when `TERM` is unset/`dumb`. Width problem pinned in the brief: bar segment fixed (e.g. 30 cells) and label truncated to a conservative total line length (env `COLUMNS` if set & sane, else 80-class default) so it cannot wrap on typical terminals. Clear line (`\r`+clear-EOL) on terminal event AND in post-run match (`Lost`). ~60-110 LOC, zero supply-chain/network risk, deterministic headless unit tests for pct/format/truncation/clear-string.
- B: **indicatif crate** (new direct dep of cli; pulls `console,portable-atomic,once_cell,unit-prefix`). Battle-tested: width-adaptive template (`{percent}% {msg}`, `wide_bar`), 20 Hz throttle, TERM/attended auto-hide, `finish_and_clear()`, `suspend()` if other stderr appears. Costs: network fetch unverified in this environment (absent from cache/lock — implement session could block), widest dep surface in cli, bar rendering not headless-testable (hidden when piped; only piped-path regression tests + manual PTY run cover it).
Recommendation: A — the redraw trigger here is per-event (not a hot loop), so indicatif's throttle/width machinery buys little, while its fetch risk and headless-untestability are real; fixed-width + truncation is an acceptable cosmetic constraint already documented as such. B is the right pick only if you value width-adaptation over dep-free determinism.
Affects: new CLI task (cli/Cargo.toml + Cargo.lock churn under B, none under A); At-a-glance dependency block; T5(docs) dependency sentence if B.
Status: answered
Answer: B
Rationale: Answered interactively in the Part B walkthrough — indicatif chosen over the recommendation (width-adaptive template, throttle, TERM auto-hide valued over dep-free determinism). Consequence accepted: new cli dependency + lockfile churn; fetch was UNVERIFIED (absent from cache/lock, S8 §3), so the CLI task's first step must verify the fetch works and stop/log if it cannot rather than silently hand-rolling.

### D9 - Checkpoint for the CLI bar (manual PTY barrier?) [kind: checkpoint]
Question: The CLI bar's TTY branch cannot be exercised by the existing piped tests (no PTY harness exists in-tree, S8 §6). Accept a second review barrier after the CLI task, or is the in-task manual PTY run enough?
Context: B1 (D6=A) already pauses after T2 so you see the GUI pattern before it is cloned to TUI/CLI — the CLI bar would only be built *after* B1 passes, cloning an approved pattern. Downstream of the CLI task is only the docs/final-verification task, whose sentence can simply record observed behaviour. Host has `script(1)` for a manual PTY run (no in-tree precedent; automated PTY testing not proposed — UNVERIFIED robustness, S8 §6). Cost of a barrier: one manual `script -qec` run (minutes) + your feedback.
Options:
- A: Accept barrier B2 after the CLI task (manual PTY run: bar draws/clears, piped run byte-identical, `Lost`-clear if triggerable); docs task marked Provisional until B2.
- B: No B2 — the manual PTY script is mandatory acceptance criteria *inside* the CLI task (outcome recorded in `04_impl.md`, like T2's script under D6-B logic), docs task proceeds on that record. Saves one pause; the pattern it clones was already user-approved at B1.
Recommendation: B — B1 is the taste gate for the pattern; CLI is a clone of an approved design and only docs follow it, which can be written from the in-task observation. A is preferable only if you want eyes on terminal-specific rendering (ANSI clearing, truncation) before the plan closes.
Affects: 03_plan.md ## Checkpoints (B1 row stays; B2 row only under A); CLI task + docs task provisional marking; At-a-glance User interactions.
Status: answered
Answer: B
Rationale: Answered interactively in the Part B walkthrough — no B2 barrier; manual PTY run is mandatory in-task acceptance for the CLI task, outcome recorded in 04_impl.md. B1 remains the only checkpoint (D6=A).
