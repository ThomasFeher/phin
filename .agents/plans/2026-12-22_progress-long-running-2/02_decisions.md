---
type: decisions-gate
title: Progress for long-running commands (issue #21) — decisions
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

Validation (Part B, 2026-12-23): all 14 entries received answers via file edit;
no contradictions found. D10 was answered B (against recommendation A) — user
expanded scope: tree-node encode progress included (research S12 added).
B1 review barrier accepted (D7-A). Queue closed; see decision log in 03_plan.md.

## Queue

### D1 - How to expose per-text scoring progress in the scoring chain [kind: design]
Question: Per-text scoring progress needs a progress callback threaded where?
Context: All scoring happens in exactly ONE `scorer.score_batch` call inside `view::read_view_with` (view.rs:241), which has no EventSink in scope. Threading a callback through `CategoryScorer::score_batch` + `read_view_with` changes 3 signatures + ~30 test call sites (research S3). Wire `Event::Progress(cmd,done,total,file)` already fits per-text counters; writer counters are writer-owned monotonic (writer.rs:292).
Options:
- A: Thread a progress callback through `read_view_with` → `CategoryScorer::score_batch` (trait + Classifier impl + test stubs updated); per-text events as texts resolve (cache hits immediate, encode chunks burst per 64).
- B: Leave the trait frozen; emit per-encode-chunk progress from a side channel — contradicts the per-text decision but coarser plumbing.
- C: Move scoring out of view.rs into a new analysis_work-local scoring driver that owns the sink.
Recommendation: A — spec pins per-text granularity ("precision over simplicity"); A is the smallest honest shape; the ~30 test-site update is mechanical.
Affects: T1; spec "Classifier scoring progress at per-text granularity".
Status: answered
Answer: A
Rationale:

### D2 - Shape of the analyze event stream when scoring becomes live [kind: design]
Question: Today `analyze` starts its CommandStream AFTER all work (`writer::start(verb, tables.len())` at analysis_work.rs:674, one progress per table). With per-text scoring progress, what stream shape?
Context: Writer enforces ONE monotonic done≤total per command stream (writer.rs:292, `TotalPassed`); text count is known only after view pass A (inside `read_view_with`), table count after classification — so a single pre-started total is awkward. The WIRE already carries explicit (done,total) per progress event; only the writer owns counters. Clients render numbers as-is.
Options:
- A: Keep single CommandStream: restructure analyze so pass A runs before `writer::start`, total = texts-to-score + tables; scoring then tables on one monotonic stream.
- B: Extend the writer with caller-pinned progress sub-streams (one per phase: scoring texts, then tables): new writer API (e.g. `start_phase`/`progress_at`) that emits wire progress events with explicit (done,total); each phase monotonic; wire unchanged.
- C: Score-phase visibility as free-text `log` lines only; keep existing table progress unchanged; no per-text counters.
Recommendation: B — matches the wire as already specified (progress is stateless numbers), avoids lying single-total acrobatics, keeps per-phase monotonicity, and phases render as today.
Affects: T1, T2 (download phase streams inside the same command — same sub-stream mechanism), core-protocol.md prose (progress may carry independent phases); spec "per-text" + liveness.
Status: answered
Answer: B
Rationale:

### D3 - Wire representation of byte-level model-download progress [kind: design]
Question: How do download bytes travel on the interface wire?
Context: ureq 3.6.0 exposes `Body::content_length()` (None for gzip/chunked; HF resolve endpoints non-gzip ⇒ present, UNVERIFIED probe); current seam drops it (model_store.rs:146). `Event::Progress` has two i64 counters + optional file; byte counters fit if done/total carry bytes, but the file-per-file byte stream resets per file (per-command monotonic counter clashes — D2 mechanism helps). Unknown wire FIELDS are ignored by old parsers (codec.rs:145); unknown event NAMES are hard errors (:66).
Options:
- A: Reuse `Event::Progress(cmd,done,total,file)` with done/total = cumulative bytes of the named model file, one sub-stream per file, plus an optional `unit:"bytes"` field (old parsers ignore it).
- B: New event kind (e.g. `transfer`/`download` with file, bytes_done, bytes_total) — explicit vocabulary; requires Event enum + codec + doc example + renderer + all client pins updated.
- C: `log` lines carrying "downloading X 45% (211 MB / 480 MB)" — no protocol change, no structured counters for clients.
Recommendation: A — zero new vocabulary (spec allows changes but none is forced), byte counters plus the optional `unit` field give clients structure; renderer can print bytes human-readably.
Affects: T2; core-protocol.md Events section; cli/render.rs; TUI/GUI fold lines; spec "byte-level download progress streamed live".
Status: answered
Answer: A
Rationale:

### D4 - TUI de-blocking mechanism [kind: design]
Question: How does the TUI stop freezing while a command runs?
Context: Blocking point is singular: `Client::run`'s read loop inside `handle_key` (session.rs:213 via app.rs:739-752); redraw only after return (main.rs:255). `app_purity.rs` gate: any pump/timer must live in main.rs side. `event::poll` (crossterm 0.29) available but unused. Thread precedent exists (plugin_proc mpsc). Dead `AssignScreen.busy` field (app.rs:226) awaits wiring.
Options:
- A: Reader thread in tui/src/main.rs (`Daemon` seam) + `std::sync::mpsc`: run() hands the command to the thread, app loop polls channel + `event::poll`, redraws per event; busy state flips `AssignScreen.busy` (or app-level busy).
- B: No thread: make the TUI read the socket non-blocking itself (session framing duplicated in the loop) + `event::poll(Duration)` as the pump.
- C: Keep blocking; only draw a static "working…" line before the call (no live progress in TUI; contradicts "all three interfaces show activity while a command runs" at per-text granularity).
Recommendation: A — reuses `Client::run`'s decoding, one small thread + channel, keeps session logic in cli::session; purity gate respected.
Affects: T4; spec "TUI: a working…/spinner state in its panes".
Status: answered
Answer: A
Rationale:

### D5 - GUI de-blocking mechanism [kind: design]
Question: How does the GUI (eframe 0.38) show live activity while `Client::run` blocks inside `App::ui`?
Context: Blocking inside `App::ui` (gui/main.rs:135-143) freezes paint; no repaint until terminal event. egui 0.38 has `request_repaint_after(Duration)` etc. No `logic_update`/`paint` split in 0.38. Headless gate: model.rs must not import eframe/IO (model_headless.rs:699).
Options:
- A: Worker thread owns the `Client`; `App::ui` drains an `mpsc::Receiver<Event>` every frame, folds into `UiModel` (status "working… " + progress lines), and schedules a timed repaint while busy; commands dispatched from thread receipt.
- B: Keep the blocking call but spawn only the READ side on a thread while the command send stays inline (hybrid of A).
- C: No rework; repaint timer only — cannot happen while blocked (does not solve).
Recommendation: A — canonical worker-thread pattern; headless model stays testable; `UiModel.status` becomes the live status line the view already draws.
Affects: T5; spec "GUI: a working… state on the status line".
Status: answered
Answer: A
Rationale:

### D6 - Exact liveness rule for progress/log re-arming the idle clock [kind: design]
Question: Which clock rule implements "streaming progress doubles as liveness"?
Context: Today outbound progress/log touch NOTHING (LatchSink::note_delivered_line, transport.rs:644-649); interface read side already re-arms on ANY line (:567). No test pins the non-re-arm (doc-comment only) — change is low-risk; docs say "15 minutes WITHOUT commands" (core-protocol.md Transport row).
Options:
- A: Daemon write side re-arms `last_command` on every delivered outbound event (progress/log included), in addition to inbound command + terminal; doc wording changes to "without commands or streamed events"; keep post-completion idle-out behavior.
- B: Re-arm only when in_flight is true (pure streaming-liveness: activity during a running command extends the window, quiet sessions unchanged).
- C: New keepalive/heartbeat event instead of overloading progress/log.
Recommendation: B — precisely targets the spec sentence ("while a command executes"), leaves the documented quiet-session semantics intact, minimizes idle-pin churn (:1538-style tests keep their shape).
Affects: T3; core-protocol.md idle wording; transport.rs doc comment; possibly new test.
Status: answered
Answer: B
Rationale:

### D7 - Checkpoint: pause after the first non-blocking UI rework [kind: checkpoint]
Question: Should implementation pause for user review after the TUI rework (T4) before the GUI rework (T5)?
Context: TUI and GUI de-blocking are the riskiest reworks and share the pattern (worker thread + channel + live fold). First pattern should be seen before repeating it (checkpoint assessment). Rough cost: one manual `phin-tui` session with an import/analyze, ~2 minutes. Without the barrier, T5 is implemented blind on a possibly-wrong pattern.
Options:
- A: Review barrier B1 after T4 (before T5): user runs the TUI live, inspects spinner/progress behavior; T5 provisional until B1.
- B: Prototype P1 before both (throwaway thread+channel slice in TUI, then user review) — more upfront work, both tasks provisional.
- C: No checkpoint — fully unattended.
Recommendation: A — T4 is already a small vertical slice of the pattern; a throwaway prototype would duplicate it.
Affects: T5 provisional until B1; spec "TUI/GUI blocking rework allowed".
Status: answered
Answer: A
Rationale:

### D8 - Which verbs get live per-text scoring progress [kind: scope]
Question: `read_view_with` with a scorer serves analyze (:599), list-unclassified (:903) and report (:1036). Live scoring progress for all three or analyze only?
Context: The plumbing (D1/D2 mechanism) lands in shared code; all three verbs currently run heavy scoring with zero events (list-* emit none; report retroactive). Clarification (scout, on user question): `list-unclassified` lists rows still `Unknown` AFTER the model layer — model verdicts are never persisted ("Classification is Derived, never Stored"; transactions.csv has no category column, store_transactions.rs:241), so the list can only be computed by scoring every rules/overrides-unknown row (analysis_work.rs:900-913 → view.rs:205-252 gate `score >= threshold`). A model-free `view::read_view` exists in code but no wire verb exposes it. Cold classifier ⇒ same ~480 MB download + full encode as analyze; warm cache ⇒ embedding dots only (fast).
Options:
- A: All three verbs (consistent liveness everywhere; near-zero extra cost once plumbing exists).
- B: analyze only (smallest surface; list-unclassified/report keep their silent/retroactive shape).
Recommendation: A — the spec goal is "a long-running command is visibly alive at every stage"; the same scoring silence exists in all three.
Affects: T1; analysis_work.rs event sequences for list-unclassified/report tests.
Status: answered
Answer: A
Rationale:

### D9 - CLI per-event flush despite the refuted premise [kind: preference]
Question: The issue claims CLI stdout is "block-buffered to a pipe anyway"; research refutes this (Rust stdout is LineWriter; empirically verified live even piped). Still add an explicit per-event `flush()` at cli/main.rs:93?
Options:
- A: Add the explicit flush per event anyway (3 lines; makes liveness explicit regardless of future stdout buffering changes).
- B: Do nothing; record the refutation in research only.
Recommendation: A — zero-cost certainty for a spec'd behavior.
Affects: T6; spec "CLI: live progress lines, flushed per event".
Status: answered
Answer: A
Rationale:

### D10 - Tree-node encode silence at session load [kind: scope]
Question: `Classifier::assemble` encodes tree nodes ONE at a time per session load (category_classifier.rs:245) — another silent heavy phase (large trees slow). In scope?
Context: Not named in issue #21's chain (which names scoring + download); same callback machinery as D1 could cover it.
Options:
- A: Out of scope now (issue #21 names model download, per-text scoring, table building only).
- B: Include: tree-node encoding also emits progress events.
Recommendation: A — keep task surface small; add a follow-up issue if the user wants it.
Affects: scope of T1 — INCLUDED (answer B); spec non-goals amended at freeze.
Status: answered
Answer: B
Rationale:

### D11 - Cost and shape of the manual acceptance test [kind: scope]
Question: The full product test needs cold model download (~480 MB re-download) AND cold embedding cache (full encode of 1068 texts, several minutes). Where/how?
Context: The 1068-tx store exists at `/mnt/ssd/tom/src/phin_test/2025` with WARM model cache (470 MB safetensors present) and warm `state/classifier-cache.csv` (1009 embeddings). Byte-progress can only be seen with a cold model cache. Deleting caches in the real store destroys reusable caches; a copy costs one extra 480 MB download either way.
Options:
- A: Copy the store to a scratch dir, delete model + sidecar caches there, run full cold: download byte progress + full encode + live UI observation in CLI/TUI/GUI; original store untouched.
- B: Delete caches in the real store (re-download later anyway), run once.
- C: Split: byte-progress verified only via the ignored `#[ignore]` real-download unit test (network) + cache-cleared encode run; UI observation warm only.
Recommendation: A — acceptance stays faithful ("continuous visible activity in CLI, TUI and GUI" incl. download stage) and preserves the expensive caches.
Affects: T7; spec acceptance "manual test".
Status: answered
Answer: A
Rationale:

### D12 - Spec amendments recording research-refuted premises [kind: spec-amendment]
Question: Freeze-time wording: the spec/issue premises "read timeout IS the idle timeout" (fixed by #20/T4) and "block-buffered to a pipe" (LineWriter refutation) are contradicted by research. Amend the frozen spec's Gate amendments to record both and re-frame the liveness goal as "progress/log re-arm the idle window during execution" (D6) rather than "silence kills the session"?
Options:
- A: Yes — record both amendments at freeze (goals unchanged).
- B: No — keep the provisional wording verbatim in the frozen spec.
Recommendation: A — the frozen spec should reflect verified behavior; goal and acceptance are unchanged.
Affects: 00_spec.md Gate amendments; T3, T6 framing.
Status: answered
Answer: A
Rationale:

### D13 - Writer sub-stream API shape [kind: design]
Question: If D2-B is chosen, what writer API exposes the phases? (Needed as a pinned interface before implementation.)
Context: Current writer: `start(cmd,total)` once, monotonic `progress()`, `TotalPassed` refuses overshoot; `run()`/`CommandWork` test-only. Phases need independent (done,total) pairs per command (scoring, tables, download-bytes-per-file).
Options:
- A: `start(cmd, total)` unchanged for simple verbs + new `stream_phase(cmd) -> PhaseStream { progress(explicit_done, total, file), log(...) }` phases; terminal events unchanged.
- B: Widen `progress` to take explicit (done,total) (bypasses writer ownership — loses invariant).
- C: Keep one CommandStream per command but allow `reinitialize(new_total)` (resets — muddies client counters).
Recommendation: A — keeps writer-owned monotonicity per phase, explicit totals per phase, minimal wire impact.
Affects: T1, T2 interfaces; pinned decisions of both tasks.
Status: answered
Answer: A
Rationale:

### D14 - Do download byte events also re-arm the idle clock and count as liveness [kind: design]
Question: Download progress events are emitted from deep work inside a command; D6's rule covers any outbound progress/log — confirm download-byte events (potentially one per 8 KiB chunk if unthrottled!) are subject to the same liveness AND throttled. 60 000+ events per download at chunk rate would flood the socket/log panes.
Context: Un-throttled per-8KiB progress = ~60k lines for 480 MB; wire has 65 536-byte frame bound (not line count) but log panes are unbounded Vec<String>.
Options:
- A: Throttle emission at the source: percent-granularity (e.g., emit when done% advances ≥1% or every ~2 MB) — coarse on wire, live enough for UIs; per-UI smoothing left to renderers.
- B: Emit per chunk; clients coalesce.
- C: Daemon emits per chunk; wire carries all — stress test risk.
Recommendation: A — per-text granularity decision applies to SCORING, not bytes; 1% byte events still satisfy "percent/bytes streamed live".
Affects: T2 rate; T3 test volume; spec "byte-level download progress streamed live".
Status: answered
Answer: A
Rationale:
