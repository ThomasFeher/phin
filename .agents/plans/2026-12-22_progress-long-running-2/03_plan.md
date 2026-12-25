---
type: plan-overview
title: Progress for long-running commands (issue #21)
---
Spec: [00_spec.md](./00_spec.md)
Research: [01_research.md](./01_research.md) · Decisions: [02_decisions.md](./02_decisions.md)
# Plan
Date: 2026-12-22 (finalized at gate 2026-12-23)
Goal: Every long-running command (model download, tree-node encode, per-text scoring, table building) is visibly alive in CLI, TUI and GUI, and streaming doubles as session liveness.
Plan format: detailed-v3
Plan status: ready

## At a glance

**User-facing changes**
- `analyze` / `report` / `list-unclassified` with a cold classifier: instead of silence then one joined warning, the CLI prints live `progress` lines at every stage — model-download percent/bytes per file ("progress analyze 211/470 …model.safetensors"-style, ~1% granularity), then category-tree encoding progress, then one progress line per scored text, then table lines; TUI redraws during a command with a "working…" state; GUI status line shows "working: <verb>…" plus live progress lines and the window stays responsive.
- The joined single warn line after a cold classifier is dropped for progress-style content (kept only for genuine config problems/refusals).
- Daemon idle window: streaming progress/log during a running command keeps the session alive (protocol wording changes from "without commands" to "without commands or streamed events").
- Entry points unchanged: same verbs/panes; `phin-cli analyze categories`, `phin-tui`, `phin-gui`.

**Architectural changes**
- `Event::Progress` wire shape gains an optional `unit` field (old parsers ignore unknown fields) and may carry independent per-phase counters (download-bytes, tree nodes, scoring, tables); exactly-one-terminal-event rule unchanged; no new event kinds; wire change is additive (no breaking change despite spec allowing one).
- `core/src/protocol/writer.rs`: new per-phase progress sub-stream API `stream_phase(cmd) -> PhaseStream` (caller-pinned explicit (done,total), monotonic per phase); `start`/`progress` unchanged for simple verbs (import).
- Scoring/encode chain gains progress callbacks: `view::read_view_with` and `CategoryScorer::score_batch` gain a report callback; `Classifier::load/with_encoder/with_encoder_cached/assemble` gain an `on_node` callback (~28 mechanical test-site updates); `classifier_for` gains command-name + sink params.
- `model_store::ensure_model_with` fetch seam surfaces `content_length` + byte counts; throttled (≈1%) byte events (D14-A).
- `transport.rs` LatchSink: outbound progress/log while `in_flight` re-arm the idle clock (D6-B); `core-protocol.md` updated as source of truth (doc-as-test pins included).
- TUI: worker thread + mpsc in `tui/src/main.rs` (purity gate respected); GUI: worker thread owns `Client`, `UiModel` gains `busy`/live `status` fields (headless gate respected).
- No new dependencies; no data-file/schema migrations; no changed CLI flags or entry points.

**Estimated size**
- ~800–1,800 production LOC (medium confidence; TUI/GUI rework dominates, plus ~60 mechanical test-site updates), 15–20 files, 7 tasks; per-task detail in the Task index.

**User interactions**
- B1 review barrier after T4 (TUI rework), before T5 (GUI) — accepted D7-A. Longest unattended stretch: T1..T4 (~650–1,400 LOC); then T5..T7 (~155–370 LOC + manual).

**Risks / UNVERIFIED**
- HuggingFace `resolve/main` responses carrying `Content-Length` (ureq `content_length()`) is UNVERIFIED live — T2 briefs a milestone-lines fallback; T7 product run observes it.
- Post-#20 cold-encode wall time for 1068 texts is an extrapolation (~minutes) — T7 measures it.

## Context (applies to every task)
- Goal / success shape: a product-style cold run (`analyze` on the 1068-tx store copy: cold model download + cold encode) shows continuous visible activity in CLI/TUI/GUI at every stage (download bytes, tree-node encode, per-text scoring, tables); the daemon session survives because streamed events count as liveness; all existing test gates green (`cargo fmt --all -- --check`; `cargo test --workspace` SERIALLY only, never parallel — AGENTS.md).
- Non-goals: speed work (#20 done — batched encoding + `state/classifier-cache.csv`; do not re-implement or re-measure); plugin-protocol.md untouched; no new CLI flags (`--quiet`/`--no-progress`/`--json` out); cancel-during-command out (structurally unreachable today, transport.rs:169-171 Deferred). Tree-node encode silence is IN scope (D10-B) — part of T1.
- Architecture / conventions (from research, file:line):
  - Progress exists end-to-end: wire `Event::Progress(cmd,done,total,file)` proto/src/event.rs:48; doc example `core-event-progress` core-protocol.md:250-252; writer emits + per-line flush (writer.rs, transport LatchSink:679-700); client loop hands each event to `on_event` (cli/src/session.rs:212-247); shared renderer `render_event`/`render_progress` (cli/src/render.rs:54,86) used by TUI (app.rs:512-528) and GUI (model.rs:325-329).
  - Writer counters writer-owned: `start(cmd,total)` once (writer.rs:237), `progress()` monotonic (writer.rs:292), `total=0` → no progress lines, overshoot → `TotalPassed` (:166).
  - analyze today: `analyse_by_name` completes BEFORE `writer::start(verb, tables.len())` (analysis_work.rs:674/:682); pin analysis_work.rs:2058-2076 (`["progress","result"]`, `progress_of == [(1,1,"")]`).
  - Scoring: one `score_batch` (view.rs:241); `Classifier::score_batch` cache-split + `misses.chunks(64)` (category_classifier.rs:318-371); `read_view_with` called at analysis_work.rs:599/:903/:1036.
  - Tree encode: `Classifier::assemble` category_classifier.rs:244-275 — private; `every_path(tree)` full Vec materialized at :251 before the loop ⇒ total (`paths.len()`) known before first encode; one `encode_text` per node (:253); nodes NOT cached (:166-168), re-encoded every load; session memo via OnceLock (analysis_work.rs:245,321); `classifier_for` :314-322 has no sink/callback; only production `Classifier::load` call analysis_work.rs:374.
  - Download: `ensure_model(_with)` text-only `on_progress: &mut dyn FnMut(&str)` (model_store.rs:153/:182); `ureq_fetch` drops headers/body parts (:134,146); ureq 3.6.0 `Body::content_length()` exists (ureq-3.6.0/src/body/mod.rs:202); buffered to `ClassifierSlot.progress`, joined `"; "` into ONE warn after work (analysis_work.rs:340-345, 396-413).
  - Idle clock: re-arm on inbound command + terminal event only (LatchSink::note_delivered_line transport.rs:650-671; doc "progress/log touch NOTHING" :644-647); in-flight reads untimed (:463-468); idle default 15 min (:237).
  - TUI: blocks in `handle_key` → `Client::run` read loop (session.rs:213); redraw only after (main.rs:226-258); purity gate tui/tests/app_purity.rs; dead `AssignScreen.busy` (app.rs:226); status row app.rs:449-457.
  - GUI: blocks inside `App::ui` (main.rs:135-143); egui 0.38 `request_repaint*` (context.rs:2147-2287); `UiModel.status` (model.rs:284, drawn view.rs:22); headless gate model_headless.rs:699.
  - CLI: `println!` per event (main.rs:92-94); Rust stdout is LineWriter — live even piped (refutes issue premise); no per-event flush today.
  - Threads: production precedent `std::thread` + `std::sync::mpsc` in plugin_proc.rs:270-277,586-605; no async runtime anywhere.
- Build / test / lint commands: `cargo build --workspace`; `cargo test --workspace` (SERIALLY only, never two cargo-test invocations at once — AGENTS.md); `cargo fmt --all -- --check`. Doc-as-test: every `<!-- test-example id=... -->` line in core-protocol.md is decoded by codec.rs:988 — doc edits change pins.
- Environment facts: bins `target/debug/phin-{cli,tui,gui,core}`; rebuild core before manual runs (stale core → "reports no store identity"); realistic store `/mnt/ssd/tom/src/phin_test/2025` (1068 tx, warm model cache 480 MB + warm `state/classifier-cache.csv`); stale `state/core.lock` must be removed before use.
- Global decisions (gate-answered, binding all tasks; full text in [02_decisions.md](./02_decisions.md)):
  - D1-A: per-text scoring progress via callback threaded through `read_view_with` → `CategoryScorer::score_batch`.
  - D2-B + D13-A: writer gets per-phase progress sub-streams (`stream_phase(cmd) -> PhaseStream` with explicit caller-pinned (done,total) per phase, monotonic per phase); `start`/`progress` unchanged for simple verbs; wire unchanged.
  - D3-A: download bytes ride `Event::Progress` with optional `unit:"bytes"` field; no new event kind.
  - D14-A: byte events throttled at source to ≈1% granularity (plus final event).
  - D6-B: outbound progress/log re-arm the idle clock only while `in_flight` is true.
  - D4-A / D5-A: TUI and GUI de-block via worker thread + `std::sync::mpsc`; core session stays single-threaded.
  - D7-A: review barrier B1 after T4, before T5.
  - D8-A: live scoring progress for all three scorer-served verbs (analyze, list-unclassified, report).
  - D9-A: explicit per-event stdout flush in the CLI.
  - D10-B: tree-node encode progress included (T1).
  - D11-A: acceptance on a store copy; original caches untouched.
  - D12-A: refuted premises recorded in frozen spec Gate amendments.
- Definitions: task = one deliverable + one success check + one fresh-reviewer gate; brief = this global context + one task file; checkpoint B1 = user review barrier.

## Task index
| id | title | depends on | files | success check | size |
|----|-------|------------|-------|---------------|------|
| T1 | [T1 - Live scoring + tree-node encode progress in core](./03_plan_T1_scoring-progress.md) | - | core/src/protocol/writer.rs, core/src/technical/category_classifier.rs, core/src/technical/view.rs, core/src/protocol/analysis_work.rs | `cargo test -p core` phase-API/tree/scoring tests + updated analyze/list/report pins green | 4-5 files / ~250-500 LOC (+~60 mechanical test-site updates) |
| T2 | [T2 - Byte-level model download progress streaming](./03_plan_T2_download-progress.md) | T1 (phase API, `classifier_for` params) | core/src/technical/model_store.rs, core/src/protocol/analysis_work.rs, proto/src/event.rs, doc/architecture/core-protocol.md, cli/src/render.rs | model_store + analysis_work download-progress tests green | 4-6 files / ~150-350 LOC |
| T3 | [T3 - Streaming progress/log re-arms the daemon idle clock](./03_plan_T3_liveness-rearm.md) | - | core/src/technical/transport.rs, doc/architecture/core-protocol.md, core/tests/transport_lifecycle.rs | new liveness test + all idle pins green | 2-4 files / ~50-150 LOC |
| T4 | [T4 - TUI non-blocking command execution + live progress/working state](./03_plan_T4_tui-live-ui.md) | - | tui/src/main.rs, tui/src/model.rs, tui/src/app.rs, tui/tests/* | tui_lifecycle scripted progress-as-it-arrives pins green | 4-6 files / ~200-400 LOC |
| T5 | [T5 - GUI non-blocking command execution + working status](./03_plan_T5_gui-live-ui.md) | - (provisional: B1) | gui/src/main.rs, gui/src/model.rs, gui/src/view.rs(minor), gui/tests/* | model_headless live-event pins green | 3-5 files / ~150-350 LOC |
| T6 | [T6 - CLI explicit per-event stdout flush](./03_plan_T6_cli-flush.md) | - | cli/src/main.rs | piped live-line test green | 1 file / ~5-20 LOC |
| T7 | [T7 - Manual product acceptance: cold run in CLI/TUI/GUI](./03_plan_T7_manual-acceptance.md) | T1..T6 | none (store copy + observation log) | product run shows continuous activity at every stage | 0 LOC (manual) |
| T8 | [T8 - AGENTS.md: pin the Client-not-Send fact](./03_plan_T8_agentsmd-client-not-send.md) | T4, T5 | AGENTS.md | fmt clean + workspace tests green (docs-only) | 1 file / ~3 LOC |

## Checkpoints
| id | kind | ref | position | user test | affects | decision |
|----|------|-----|----------|-----------|---------|----------|
| B1 | review | T4 | after T4 | run `./target/debug/phin-tui --data-dir=<warm store>`, issue `import` or `analyze`, observe live progress redraw + "working…" state, quit cleanly | T5 provisional | D7-A (accepted) |

## Findings log (planning)
See [01_research.md](./01_research.md) — full scout findings with sources (incl. scout S12 on the tree-encode chain, wid 01MAH8JDCTSD5J2S72GAQ1G2Q0). Key binding facts are restated inside each task brief (self-containment rule).

## Decision log (planning)
| # | decision | rationale | decider (agent\|user) | status |
|---|----------|---------|------------------------|--------|
| 1 | D1-A: scoring progress callback threaded through `read_view_with` → `score_batch` | spec pins per-text; smallest honest shape; ~30 test-site updates mechanical | user (D1) | JUSTIFIED |
| 2 | D2-B: analyze/list/report streams restructured as per-phase sub-streams (not one total, not log-only) | wire progress is stateless per event; avoids lying single-total acrobatics | user (D2) | JUSTIFIED |
| 3 | D3-A: byte download progress = `Event::Progress` + optional `unit:"bytes"` | zero new vocabulary; additive/old-tolerant | user (D3) | JUSTIFIED |
| 4 | D4-A: TUI worker thread + mpsc in main.rs side | reuses Client::run decoding; purity gate respected | user (D4) | JUSTIFIED |
| 5 | D5-A: GUI worker thread owns Client; UiModel live status/busy | only working shape while blocked-in-ui eliminated; headless gate kept | user (D5) | JUSTIFIED |
| 6 | D6-B: idle clock re-arms on outbound progress/log only while in_flight | precisely targets streaming liveness; quiet-session semantics intact; pin-light | user (D6) | JUSTIFIED |
| 7 | D7-A: review barrier B1 after T4, before T5 | first pattern seen before repeating in GUI; T4 is already the vertical slice | user (D7) | JUSTIFIED |
| 8 | D8-A: live scoring progress for all three scorer-served verbs | same silence in all three; near-zero extra cost | user (D8) | JUSTIFIED |
| 9 | D9-A: explicit per-event CLI flush despite refuted premise | 3 lines, zero-cost certainty | user (D9) | JUSTIFIED |
| 10 | D10-B: tree-node encode progress INCLUDED (user overrode recommendation A) | user scope call; facts pinned by scout S12 (total known before first encode, chain analysis_work.rs:374 → Classifier::load → assemble) | user (D10) | JUSTIFIED |
| 11 | D11-A: acceptance on store copy with cold caches in copy | preserves expensive 480 MB + sidecar caches in original | user (D11) | JUSTIFIED |
| 12 | D12-A: both refuted premises recorded in spec Gate amendments at freeze | frozen spec reflects verified behavior; goals unchanged | user (D12) | JUSTIFIED |
| 13 | D13-A: writer phase API = `stream_phase(cmd) -> PhaseStream` with explicit (done,total), monotonic per phase | keeps writer-owned per-phase invariants; minimal wire impact | user (D13) | JUSTIFIED |
| 14 | D14-A: byte events throttled at source to ≈1% granularity | unthrottled ≈60k frames would flood panes; still "percent/bytes live" | user (D14) | JUSTIFIED |

## Coverage check
| requirement / user goal | task(s) | how verified |
|-------------------------|---------|--------------|
| CLI live progress lines, flushed per event | T1, T2 (emission), T6 (flush) | piped stdout test + unit render tests |
| TUI working/spinner state, live redraw | T4 | scripted tui_lifecycle pins (events as they arrive) |
| GUI working state on status line | T5 | model_headless pins |
| per-text scoring granularity (all three verbs, D8-A) | T1 | new unit tests assert per-text progress events |
| tree-node encode progress (D10-B) | T1 | new unit test asserts 1..N,N encode events before scoring phase |
| byte-level download progress streamed; joined warn dropped for progress content | T2 | model_store/analysis_work tests; UNVERIFIED content-length probe covered by T7 product run (B1 barrier governs T5 only) |
| streaming re-arms daemon idle clock (protocol amendment) | T3 | new transport test: streaming command past short idle window survives, then idles out |
| core-protocol.md updated as source of truth | T2, T3 (+T1 phase prose) | doc-as-test decode (codec.rs:988) + review |
| manual acceptance on realistic corpus | T7 | product run on store copy (D11-A) |
| risks: content-length None on gzip; cold encode duration | T2 (milestone-line fallback), T7 (measures) | T2 brief fallback; T7 log |

## Handoff
Status: ready
Next: ./04_impl.md
