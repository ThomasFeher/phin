---
type: spec
title: Progress for long-running commands (issue #21)
status: frozen
frozen: 2026-12-23 (gate resolved — see Gate amendments)
---

Promoted-from: .agents/plans/2026-12-22_progress-long-running-2/00_spec.md (local scratch; frozen original)

# Spec

## Request (verbatim)

Github issue #21 (repo ThomasFeher/phin, OPEN, label enhancement, no comments; fetched via `gh issue view 21`):

**Title:** Show progress for long-running commands (GUI/TUI/CLI): a running task looks like a hang

```
During the issue-#16 product test the GUI/TUI/CLI gave NO feedback while a
first classifier pass over 1068 real transactions ran for 32 minutes:
`analyze` emits a single `progress 0/1` line before the work and then
silence until the tables arrive (or the idle timeout kills the session).
The user cannot tell whether anything is happening.

The classifier's first model download (hundreds of MB) is likewise only a
single joined warn line after it already completed.

Wanted: visible activity for long-running commands -
- a progress/pulse stream while a command executes (e.g. per-text or
  timed `progress`/`log` events while the classifier scores a large
  corpus, or a spinner/"working…" state in the GUI and TUI panes),
- CLI: live progress lines (currently block-buffered to a pipe anyway),
- design consideration: the interface read timeout IS the daemon idle
  timeout, so long silences also risk session death - streaming
  progress doubles as liveness.

Related: #20 (make the slow thing fast), #15 UX lineage.
```

## Goal
A long-running command (notably `analyze` with a cold classifier) is visibly alive at every stage — model download, per-text scoring, table building — in all three interfaces (CLI, TUI, GUI), and the streaming doubles as a session liveness signal.

## Desired behavior
- All three interfaces show activity while a command runs (user: "1: all"):
  - CLI: live progress lines, flushed per event (also when stdout is a pipe);
  - TUI: a "working…"/spinner state in its panes while a command executes;
  - GUI: a "working…" state on the status line.
- Classifier scoring progress at **per-text granularity** (user: "2: per-text").
- Model download: **byte-level download progress (percent/bytes) streamed live**, milestone lines live, and the joined warn line dropped for progress-style content — kept only for genuine config problems/refusals (user: "B+C if that makes sense").
- Classifier tree-node encoding (session-load embedding of category nodes) also streams progress — gate decision D10-B (user chose to include; not in the original issue text).

## Acceptance direction
- Manual test (user: "5: manual test") — i.e. a product-style run of `analyze` on a realistic corpus shows continuous visible activity in CLI, TUI and GUI.

## Non-goals
- Making the analysis fast — issue #20 (batching + embedding cache) is CLOSED/merged and stays out (user: "6: yes, everything out of scope").
- Plugin-side vocabulary changes — plugin-protocol.md stays untouched (user confirmed out of scope).
- New CLI flags such as `--quiet` / `--no-progress` / `--json` — out of scope (user confirmed).

## Constraints & tradeoff priorities
- **Protocol compatibility is NOT required** — the interface protocol (core-protocol.md, `Event` enum, parser) may be amended; core-protocol.md must then be updated as source of truth (user: "protocol compatibility is not necessary").
- **Precision over simplicity**: per-text progress granularity is wanted even though it is noisier/harder (user: "precision has priority over simplicity").
- **TUI/GUI blocking-loop rework allowed** if needed to make UIs non-blocking during command execution (user: "TUI/GUI blocking rework can be performed if necessary").
- **Streaming progress is a liveness signal**: `progress`/`log` events (re-)arm the daemon idle clock — explicit protocol amendment wanted (user: "4: yes, streaming is a liveness signal").
- Formatting/test gates: `cargo fmt --all -- --check` clean; `cargo test --workspace` serially only (AGENTS.md).
- Sessions are single-threaded today (`Rc<RefCell>` clocks, e.g. CommandClock); any TUI/GUI rework interacts with this.

## Initial scan (facts that shaped the interview)
- [scout] `progress` events already exist end-to-end (emitted by import/analysis/report work, decoded in `proto`, rendered by the shared CLI renderer, folded into TUI `out` and GUI `events`) — issue #21 is a presentation/blocking problem, not a missing message type — proto/src/event.rs, cli/src/render.rs:1-10.
- [scout] The literal `progress 0/1`-before-work premise does not match current code: analysis_work.rs:674/:682 emits one `progress analyze 1/1` **after** the heavy work (`analyse_by_name` :651 runs first), right before `result` (:712); test pins analysis_work.rs:2058-2076.
- [scout] "the interface read timeout IS the daemon idle timeout" is already fixed by issue #20/T4: in-flight reads carry no read deadline (`set_untimed_read`, transport.rs:461-480, commit 0260bf6). Long silences no longer kill the session via read timeout; the daemon idle timeout (default 15 min, transport.rs:237) still applies.
- [scout] `progress`/`log` events currently do NOT re-arm the idle clock ("touch NOTHING") — transport.rs:640-649 (`note_delivered_line`).
- [scout] Scoring loops have **no progress sink/callback** today: view.rs:214-258 rules loop, single `scorer.score_batch` view.rs:241 → category_classifier.rs:318 with `misses.chunks(SCORE_BATCH_CHUNK)` (:369, chunk=64) → sentence_encoder.rs:259 — per-text progress needs a callback through this chain.
- [scout] Model download: `model_store::ensure_model` (:156-158) / `ensure_model_with` (:185) fires `on_progress("downloading classifier model file {name}…")` per file before fetch (:200) and "verified (sha256)" after (:248); no byte-level counters observed in this call chain; lines buffered into `ClassifierSlot.progress` via closure (analysis_work.rs:275/:345), joined `"; "` into ONE warn line after all work (:400-411, :675-680).
- [scout] CLI: `println!` only, explicit flush only at exit (cli/src/main.rs:92-94/:103); no tty detection or flush per event; std block-buffers piped stdout (UNVERIFIED runtime behaviour).
- [scout] TUI blocks in the key handler / event loop (tui/app.rs:754, main.rs:226-258); `AssignScreen.busy` is a dead field (app.rs:226); TUI status row exists at app.rs:451-458. No threads/timers in tui or gui sources.
- [scout] GUI blocks inside the `ui()` frame (gui/main.rs:78-143); status line concept exists: `UiModel.status` (gui/src/model.rs:284), drawn gui/src/view.rs:22. GUI toolkit: egui (gui/src/main.rs:3).
- [scout] No spinner/"working"/gauge infrastructure anywhere (grep zero hits).
- [scout] Progress counters are writer-owned (`done` monotonic, never caller-supplied; `total`=0 → no progress line) — writer.rs:262-303; this constrains per-text granularity design.
- [scout] Adding/changing event kinds is gated by: `Event` enum + parser (proto/src/event.rs:48/:218), codec round-trip tests (codec.rs:928-945), shared-renderer pins (cli/src/render.rs:326 etc.), and pinned e2e/TUI/GUI progress assertions (cli/tests/cli_lifecycle.rs:859, end_to_end.rs:842, tui/tests/tui_lifecycle.rs:204-228, gui/tests/model_headless.rs:111-129).
- [scout] Issue #20 fully merged (commit 0260bf6): batched encoding/scoring, embedding sidecar cache `state/classifier-cache.csv` (classifier_cache.rs), idle window survives a running command — do not redo.
- [scout] plugin-protocol.md defines no interface-side event kinds (:76-229) — it neither needs nor forbids core-side `progress`/`log` changes.
- [scout] Timeout tests exist and pin current behavior: transport_lifecycle.rs:473/:874/:917/:1484-1705 and in-process twins (transport.rs:6002-6267) — liveness changes must adjust these pins.
- UNVERIFIED: whether the fetch layer in model_store can expose byte-level progress (no HTTP-client chunk/progress hooks seen by scout) — verify in /plan.

## Open assumptions (for targeted research in /plan)
- The model-download fetch layer can be instrumented for byte-level progress (user chose B+C); if it cannot be done acceptably, downgrade to milestone lines (A+C) at the plan gate.
- Per-text `progress` granularity can coexist with the writer-owned monotonic counter design (writer.rs) — likely via total = number of texts to score; exact shape is a planning decision.
- Streaming `progress`/`log` re-arming the daemon idle clock is implementable within the single-threaded session model (transport.rs CommandClock).
- TUI/GUI de-blocking (threads or async event-loop rework) is compatible with the single-threaded core session rule; exact mechanism is a planning decision.
- Manual acceptance on the realistic corpus (issue #16 product test: ~1068 transactions) remains reproducible.

## Clarifications
- Q: Which interfaces, which visibility? -> A: "1: all" (CLI live lines, TUI working/spinner state, GUI working state — all three).
- Q: Progress granularity for a classifier pass? -> A: "2: per-text".
- Q: Model download visibility (A: per-file milestones live / A+C: drop joined warn / B: byte-level)? -> A: "B+C if that makes sense" (byte-level download progress streamed, joined warn dropped for progress content).
- Q: Should streaming progress re-arm the daemon idle clock (protocol amendment, liveness)? -> A: "4: yes, streaming is a liveness signal".
- Q: Acceptance direction? -> A: "5: manual test".
- Q: Non-goals — speed work (#20), plugin-protocol vocabulary, new CLI flags? -> A: "6: yes, everything out of scope".
- Q: Tradeoff priorities? -> A: "7: protocol compatibility is not necessary, precision has priority over simplicity, TUI/GUI blocking rework can be performed if necessary".

## Handoff
Status: ready
Next: ./01_research.md
Open questions for planning:
- Feasibility of byte-level download progress in the fetch layer (B) vs. fallback to milestone lines (A) — decide at plan gate.
- Exact event vocabulary for per-text scoring + download bytes: reuse `progress`/`log` shapes or new kinds; update core-protocol.md accordingly.
- How liveness re-arming interacts with the existing idle-window tests (transport_lifecycle.rs pins).
- Mechanism for non-blocking TUI/GUI (threads vs. event-loop rework) within single-threaded session constraint.
Note: an earlier scratch dir `../2026-12-22_progress-long-running/` exists (same issue, its `01_research.md` predates the #20 merge corrections); this spec supersedes it — the user chose a new directory.

## Gate amendments (2026-12-23, from 02_decisions.md; the frozen spec is not edited further after this)
- D12-A: research refuted two issue premises and they are recorded here — (1) "the interface read timeout IS the daemon idle timeout" was already fixed by #20/T4 (in-flight reads untimed, transport.rs:463-468); (2) "CLI block-buffered to a pipe" is wrong — Rust stdout is a LineWriter, line-buffered even to pipes (empirically verified). The liveness goal is therefore framed as: streamed progress/log re-arm the idle window during execution (D6-B), not "silence kills the session".
- D6-B: liveness rule pinned — outbound `progress`/`log` re-arm the idle clock ONLY while `in_flight` is true; quiet-session semantics unchanged; core-protocol.md Transport wording becomes "without commands or streamed events".
- D10-B (user override of recommendation): tree-node encode silence is IN SCOPE (added to Desired behavior above); it is not a non-goal.
- D2-B + D13-A: per-text and byte progress coexist with writer-owned counters via new per-phase progress sub-streams (`writer::stream_phase`); the wire `progress` event stays stateless per event; change is wire-compatible (D3-A).
- D3-A: byte download progress reuses `Event::Progress` with optional `unit:"bytes"` field (unknown fields ignored by old parsers); no new event kind.
- D14-A: download byte events throttled at the source (≈1% granularity); "per-text" granularity applies to SCORING, not bytes.
- D4-A / D5-A: TUI and GUI de-block via worker thread + `std::sync::mpsc` (allowed by constraint "TUI/GUI blocking rework can be performed").
- D7-A: implementation pauses for a user review barrier (B1) after the T4 TUI rework, before T5 (GUI).
- D11-A: manual acceptance runs on a COPY of the realistic store with caches deleted in the copy; original store caches untouched.
- D9-A: explicit per-event stdout flush added to the CLI despite the refuted premise (cheap certainty).

## Open assumptions — resolutions at freeze
- Byte-level fetch instrumentation: RESOLVED feasible — ureq 3.6.0 `Body::content_length()` exists (ureq-3.6.0/src/body/mod.rs:202); live HF value remains UNVERIFIED (verify via T7 product run; fallback to milestone lines if absent).
- Per-text granularity vs writer-owned counters: RESOLVED via phase sub-streams (D2-B/D13-A).
- Liveness re-arm within single-threaded session: RESOLVED implementable (D6-B, T3).
- TUI/GUI de-blocking mechanism: RESOLVED — worker threads in client apps only; core session stays single-threaded (D4-A/D5-A).
- Manual acceptance reproducibility: RESOLVED — realistic 1068-tx store exists at `/mnt/ssd/tom/src/phin_test/2025` (T7 uses a copy per D11-A).
