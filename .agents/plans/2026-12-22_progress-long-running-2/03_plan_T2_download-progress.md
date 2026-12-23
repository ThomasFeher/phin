---
type: plan-task
title: Byte-level model download progress streaming
id: T2
---
Plan: [03_plan.md](./03_plan.md)
# T2 - Byte-level model download progress streaming

**Depends on:** T1 (phase API `stream_phase`; `classifier_for(tree, cmd, sink)` params)
**Provisional until:** -
**Size:** 4-6 files, ~150-350 LOC.
**Why:** The cold classifier download (~480 MB: model.safetensors 470,641,600 B verified on disk) currently reports only per-file milestone text into a `Vec<String>` (analysis_work.rs:340-345), joined `"; "` into ONE warn line AFTER the whole command (analysis_work.rs:396-413, emitted ~:675-680). Spec: byte-level progress streamed live; joined warn dropped for progress content, kept for genuine config problems/refusals.

**Current state (verified):**
- `ensure_model(data_dir, spec, on_progress: &mut dyn FnMut(&str)) -> Result<(), ModelError>` core/src/technical/model_store.rs:153; `ensure_model_with(…, fetch: &dyn Fn(&str) -> Result<Box<dyn Read+Send>, String>)` :182 (test seam).
- `ureq_fetch` :134: blocking ureq 3.6.0 (core/Cargo.toml:18, default features `["rustls","gzip"]`), returns `body.into_reader()`; headers/body parts DISCARDED at :146 (`let (_parts, body)`). ureq 3.6.0 `Body::content_length()` exists (registry ureq-3.6.0/src/body/mod.rs:202; `None` for gzip/chunked) — UNVERIFIED that HF `resolve/main` non-gzip responses carry it; verify via probe or this task's ignored network test.
- Body hashed in an 8192-byte read loop model_store.rs:211-233, then atomic write; NOT resumable; no Range.
- Model files: `<data_dir>/models/<registry-id>/{config.json 645B, tokenizer.json 9,081,518B, model.safetensors 470,641,600B}` (model_store.rs:92-99; model_registry.rs:19,64-79).
- on_progress sites today: model_store.rs:200 `"downloading classifier model file {name}…"` before fetch; :248-250 `"classifier model file {name} verified (sha256)"` after. Pins model_store.rs:565/:569.
- Buffering + join: analysis_work.rs ClassifierSlot.progress :267/:275, filled :345, joined :410 (`parts.join("; ")`), ONE `log` warn line emitted after work around :673-680; warn-once cell :408; pins analysis_work.rs:3437-3446 (text contains "downloading classifier model file"), :3454, :3532-3557 (kinds `["log","progress","result"]` first-run, `["progress","result"]` second).
- Wire facts: `Event::Progress(cmd,done,total,file)`; unknown FIELDS ignored (codec.rs:145), unknown event NAMES hard error (:66); renderer render_progress shape `progress [<cmd> ]<done>/<total>[ <file>]` (cli/src/render.rs:86-105, pins :326-331, :522-558); doc-as-test (doc:250 `core-event-progress`, decoded by codec.rs:988).

**Already done / do not redo:** T1's phase API (consume, don't reinvent); import's live progress; ensure_model's sha256/atomic write path — keep hashing loop, only add counters.

**Files:**
- Modify: core/src/technical/model_store.rs (fetch seam returns `(content_length: Option<u64>, reader)` OR a counting wrapper; `ensure_model_with` gains byte callback; per-read-loop byte accounting)
- Modify: core/src/protocol/analysis_work.rs (classifier_for: emit live phase events via T1 phase API instead of buffering; keep joined warn ONLY for genuine problems — ModelError::NotInRegistry/refusal/config; remove progress-content join)
- Modify: proto/src/event.rs (optional `unit` field on Progress — D3-A answered: encode/parse optional text field, `Some("bytes")` for download events, `None` for item-count events)
- Modify: cli/src/render.rs (unit-aware `render_progress`: when `unit == Some("bytes")` print integer MiB, format pinned: `progress <cmd> <done MiB>/<total MiB> <file>` e.g. `progress analyze 211/470 MiB model.safetensors`)
- Modify: doc/architecture/core-protocol.md (new/adjusted test-example for byte-progress event shape; Events prose: progress may carry independent phases/units)
- Tests: model_store.rs module tests (fake fetch seam supplies byte counts), analysis_work.rs pins :3437-3446/:3532-3557 updated.

**Interfaces:**
- Consumes: `writer::stream_phase(cmd) -> PhaseStream` / `PhaseStream::{progress, log}` and `classifier_for(&self, tree, cmd, sink)` (both produced by T1 — see T1 Interfaces for exact signatures).
- Produces: `ensure_model_with(data_dir, spec, on_progress: &mut dyn FnMut(DownloadEvent), fetch: &dyn Fn(&str) -> Result<(Option<u64> /* content_length */, Box<dyn std::io::Read + Send>), String>) -> Result<(), ModelError>` with `enum DownloadEvent { Milestone(String), Bytes { file: String, done: u64, total: u64 } }` (pinned); `ensure_model` keeps a text-only adapter for the milestone variant. Download-phase wire events: `Event::Progress(cmd, done=bytes_done, total=bytes_total, file=Some("<model file name>"), unit=Some("bytes"))` (D3-A).

**Implementation brief (gate-finalized):**
1. Change the fetch seam to surface `content_length()` (Option<u64>) plus reader; keep `ureq_fetch` blocking behavior and timeouts (:134).
2. In the hashed read loop (:211-233), after each 8KiB read, call byte callback with cumulative done and total (if known).
3. Throttle at source (D14-A): emit when done crosses 1% of total (or every ~2 MB when total unknown), plus final done==total event; verify milestone (:248) still reported once.
4. In classifier_for: replace `Vec<String>` buffering with live emission through T1's phase API — one phase per model file (total = its content-length; if None: milestone-only events, no byte counters — spec-sanctioned fallback).
5. Keep ONE warn `log` line only when the slot ends in a genuine problem (registry refusal, config error, checksum/IO failures) — never for progress milestones (spec: joined warn dropped for progress-style content).
6. proto/event.rs + render.rs per D3-A (answered): add optional `unit: Option<String>` to `Event::Progress` (encode omitted when `None`; parse: unknown-but-typed? — absent ⇒ `None`; old parsers ignore the field, codec.rs:145); renderer prints integer MiB when `unit == Some("bytes")`: `progress analyze 211/470 MiB model.safetensors` (pinned format; done/total divided by 1,048,576, rounded down); `None` renders exactly as today.
7. Update doc/architecture/core-protocol.md Events section + test-example markers: add a new `core-event-progress-bytes` example line `{"v":1,"event":"progress","cmd":"analyze","done":221457152,"total":492837888,"file":"model.safetensors","unit":"bytes"}`; Events prose: progress may carry independent phases and an optional `unit`; run codec doc-decode test (codec.rs:988).

**Pinned decisions:** D3-A (answered: reuse Progress + optional unit), D13-A (answered: phase API per T1), D14-A (answered: 1% throttle), D2-B (answered: phases).

**Edge cases / failure modes:**
- `content_length == None` (gzip/chunked/proxy) ⇒ byte counters skipped; per-file milestone log lines emitted LIVE (not buffered) — A+C fallback keeps acceptance honest.
- Interrupted/stale cache: sha mismatch ⇒ redownload (existing path); byte phase restarts — new phase, counters reset per attempt.
- Multiple files: phases in registry order (config.json, tokenizer.json, model.safetensors); small files may emit only start+done events — acceptable.
- Second `classifier_for` call in session ⇒ no events (OnceLock warm).
- Do NOT emit per-8KiB events (D14-A): worst case ~60k frames would flood unbounded GUI `events: Vec<String>` (gui/src/model.rs:325-329).

**Tests / acceptance criteria:**
- model_store: fake fetch supplying 4 KiB chunks + content-length 8192 ⇒ byte callback events are (throttled) increasing cumulative counts ending exactly total; verify milestone once; no events when disabled by None ⇒ milestones only. Pin :565/:569 text updated or new pins.
- analysis_work: first cold analyze (fake fetch seam `classifier_fetch_test` :258) kinds now include `progress` byte lines BEFORE the result and NO joined-progress warn; genuine-problem case still one warn line (update :3437-3446, :3532-3557).
- render.rs: unit==bytes rendering shape test + old pins unchanged.
- codec: doc-example decode round-trip green with new example.

**Success check:** `cargo test -p core -p proto -p cli` (serially) green.

**Review focus:** seam signature change doesn't weaken sha256/atomic-write guarantees; throttle math can't skip final event; live emission failure (broken sink) doesn't abort the download; doc pins consistent.

**Out of scope:** idle-clock (T3), UI rendering (T4/T5), speed changes, checksum policy changes.

**References:** 01_research.md §Fetch layer; ureq-3.6.0 body/mod.rs:202; model_store.rs:134-248.
