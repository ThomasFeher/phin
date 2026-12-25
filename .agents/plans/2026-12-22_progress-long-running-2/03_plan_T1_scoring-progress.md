---
type: plan-task
title: Live scoring + tree-node encode progress in core
id: T1
---
Plan: [03_plan.md](./03_plan.md)
# T1 - Live scoring + tree-node encode progress in core

**Depends on:** -
**Provisional until:** -
**Size:** 4-5 files, ~250-500 LOC (+~60 mechanical test-site updates) — within budget; the test-site churn is param plumbing only.
**Why:** `analyze` runs its entire classifier work (model fetch, tree-node encode, per-text scoring) BEFORE any event exists (`analyse_by_name` completes, then `writer::start(verb, tables.len())` at core/src/protocol/analysis_work.rs:674 and one `progress` per table at :682). The spec demands per-text visible activity during scoring, and (gate D10-B) tree-node encode progress too.

**Current state (verified):**
- Flow: `do_command(&mut self, command, sink: &mut dyn EventSink)` analysis_work.rs:462-490 → `run_analyze` :652 → `analyse_by_name` :593 → `classifier_for` :314-322 (private, `(Option<&dyn CategoryScorer>, Option<String>)`, OnceLock `get_or_init` :321 — fetch :347-352, `Classifier::load` :374) → `view::read_view_with(dir, Some(scorer), threshold)` :599 → `persist_classifier_cache` → `writer::start` :674 → per-table `writer::progress` :682 → `result` :712. Pinned: analysis_work.rs:2058-2076 kinds exactly `["progress","result"]`, `progress_of == [(1,1,"")]`.
- `read_view_with(dir: &Path, classifier: Option<&dyn CategoryScorer>, threshold: f64) -> View` @ core/src/technical/view.rs:184; pass A collects texts left Unknown (`"{description} {counterparty}"` trimmed, :222); ONE `scorer.score_batch(texts.as_slice())` :241; pass B threshold gate :255.
- `trait CategoryScorer` @ core/src/technical/category_classifier.rs:80: `score` :84; `score_batch(&self, &[String]) -> Vec<Option<(String,f64)>>` :91 (defaulted loop); `impl Classifier::score_batch` :318 — cache hits answered immediately (:350-357), misses deduped, `for chunk in misses.chunks(SCORE_BATCH_CHUNK)` :369 (const 64 :112) → `encoder.encode_batch` :371; chunk failure ⇒ all None for chunk.
- Tree encode (D10-B): `Classifier::assemble` :244-275 — PRIVATE `fn assemble(encoder: Arc<dyn EncoderLike>, tree: &category::Tree, cache: classifier_cache::Cache, cache_path: Option<PathBuf>) -> Result<Classifier, String>`; `every_path(tree) -> Vec<String>` :516-537 materializes the FULL Vec at :251 before the loop ⇒ **total (`paths.len()`) known before first encode**; one `encoder.encode_text(&text)` per node :253 (text = `path.split(":").join(" ")` :252); first Err aborts the whole load (:254-257). Nodes NOT cached ("never the tree node embeddings" :166-168) — re-encoded EVERY load; session memoized by OnceLock (analysis_work.rs:245,321). Constructors: `Classifier::load` :183-190 → `with_encoder_cached` :212-240 (:189) → assemble :239; `with_encoder` :199-207 → assemble :203.
- Writer: `EventSink { write_line }` :91; `start(cmd,total)` writer.rs:237 (total=0 ⇒ no progress lines; later `progress()` ⇒ `TotalPassed(0)`); `progress(stream,sink,file) -> Result<i64,WriteError>` :292 — done private, +1 per call, monotonic; `log` :330; `WriteError::TotalPassed` :166.
- Wire: `Event::Progress(cmd,done,total,file)` proto/src/event.rs:48; fields encode :161-168 / parse :218-225; doc example `core-event-progress` core-protocol.md:250-252; doc-as-test codec.rs:988.
- Scorer-served verbs (D8-A): analysis_work.rs:599 (analyze), :903 (list-unclassified), :1036 (report); `classifier_for` call sites :597/:901/:1034 — all inside `do_command` with a live sink.
- Test-site inventory for constructor param threading: `with_encoder(` 11 test sites (:850,:867,:898,:933,:942,:1072,:1103,:1118,:1153,:1185,:1300); `with_encoder_cached(` 17 test sites (:1346,:1378,:1419,:1438,:1476,:1521,:1569,:1602,:1641,:1674,:1707,:1753,:1792,:1844,:1898,:1952,:2012) + 1 production (:189); `Classifier::load(` 1 site (analysis_work.rs:374). Closest assemble pin: `classifier_load_scores_every_tree_node` :844 (embeddings.len()==11 :856, exact ask order :857); helper `tree_node_count` :2255-2257. No test pins progress during construction today.

**Already done / do not redo:** #20's batching + cache (score_batch, SCORE_BATCH_CHUNK, classifier_cache.rs); import's per-file live progress pattern (import_work.rs:648-666); do not touch plugin-protocol.md; `classifier_for`'s OnceLock/fetch logic stays — only its event emission changes.

**Files:**
- Modify: core/src/protocol/writer.rs (new phase sub-stream API per D13-A — exact signatures under Interfaces)
- Modify: core/src/technical/category_classifier.rs (`score_batch` + `on_node` params on `load`/`with_encoder`/`with_encoder_cached`/`assemble`; ~28 constructor + ~30 score_batch test sites get a no-op closure)
- Modify: core/src/technical/view.rs (`read_view_with` gains report param; `StubScorer` :783+ updated)
- Modify: core/src/protocol/analysis_work.rs (`classifier_for` gains cmd + sink params and emits the tree phase; `run_analyze`/`run_list_unclassified`/`build_report` start the scoring phase and convert table progress into a phase; pins :2058-2076 etc. updated)
- Tests: analysis_work.rs module tests, category_classifier.rs stubs (StubEncoder counters already exist: `asked_texts` :754).

**Interfaces:**
- Consumes: existing writer primitives; `Event::Progress` unchanged for this task (byte `unit` field comes in T2).
- Produces (pinned — T2 consumes these):
  - `writer::stream_phase(cmd: &str) -> PhaseStream` — `PhaseStream` is a public struct (private fields); methods `progress(&mut self, done: i64, total: i64, file: Option<String>, sink: &mut dyn EventSink) -> Result<(), WriteError>` and `log(&mut self, level: &str, text: &str, sink: &mut dyn EventSink) -> Result<(), WriteError>`. Counters are caller-pinned but writer-validated: `done` must be strictly greater than the previous `done` of the same PhaseStream (no duplicates, no backwards), `done <= total` (overshoot/backwards/duplicate ⇒ `Err(WriteError::TotalPassed(total))`), `total >= 0`; a phase whose `total == 0` emits NO progress lines (same rule as `start`). Wire frames byte-identical to today's progress frames. `writer::start`/`writer::progress`/`run`/`CommandWork` unchanged for import and other simple verbs.
  - `CategoryScorer::score_batch(&self, texts: &[String], report: &mut dyn FnMut(usize, usize) /* (done, total) */) -> Vec<Option<(String, f64)>>` (trait default impl loops and reports per position).
  - `view::read_view_with(dir: &Path, classifier: Option<&dyn CategoryScorer>, threshold: f64, report: Option<&mut dyn FnMut(usize, usize)>) -> View`.
  - `Classifier::load(data_dir…, on_node: &mut dyn FnMut(usize, usize))`, `with_encoder(…, on_node: &mut dyn FnMut(usize, usize))`, `with_encoder_cached(…, on_node: &mut dyn FnMut(usize, usize))`, `assemble(…, on_node: &mut dyn FnMut(usize, usize))` — `on_node(done, total)` called once per encoded node with total = `paths.len()`.
  - `classifier_for(&self, tree: &category::Tree, cmd: &str, sink: &mut dyn writer::EventSink) -> (Option<&dyn CategoryScorer>, Option<String>)` — T2 reuses these params for the download phase.

**Implementation brief (gate-finalized):**
1. Add the phase API to writer.rs (D13-A) exactly as pinned above; unit tests: monotonic-per-phase refusal (duplicate, backwards, overshoot ⇒ `TotalPassed`), `total==0` silence, frames identical in shape to existing progress frames.
2. Add the `report` param to `CategoryScorer::score_batch` (trait + `Classifier::score_batch` impl + StubScorer + all ~30 test call sites with a no-op closure). In the Classifier impl: call `report` once per text as it resolves — immediately for cache hits and dedup'd positions, per-text (one call per resolved position) after each `encode_batch` chunk returns; chunk-failure texts still count (resolution, not success).
3. Add the `report` param to `read_view_with` and pass it into the single `score_batch` call (:241); update view test call sites.
4. Add the `on_node` param through `assemble` → `with_encoder`/`with_encoder_cached`/`load`; in assemble's loop (:251-263) call `on_node(i + 1, paths.len())` after each successful `encode_text`; on encode error the loop aborts as today (last event stays partial). Update the 28 constructor sites (production :189 passes the incoming `on_node` through; tests pass no-op closures).
5. Change `classifier_for` to take `(tree, cmd, sink)`: inside `get_or_init`, BEFORE `Classifier::load`, create `writer::stream_phase(cmd)` and pass to `Classifier::load` an `on_node` closure that forwards to `phase.progress(done, total, None, sink)` — the TREE phase (download phase is added here by T2; leave structure ready). Borrow-safety note: keep the `PhaseStream` local to the `get_or_init` closure; it is dropped when the slot is initialized.
6. In `run_analyze` (:652 area): call `classifier_for(tree, "analyze", sink)`; then create the SCORING phase `writer::stream_phase("analyze")` and pass `Some(&mut |done, total| …phase.progress(done, total, None, sink))` into `read_view_with` (report total = texts-to-score count, known after pass A — the callback receives (done,total) from score_batch; the phase must be created lazily on first report since total is unknown until then — pin: create the PhaseStream inside the first callback invocation, or buffer nothing and call `phase.progress` with the event-supplied (done,total) since the pair is explicit).
7. Convert analyze's table progress (:674/:682) from `writer::start/progress` into a TABLES phase `writer::stream_phase("analyze")` with total = `run.tables.len()` (simple verbs keep using `start`). Emit `result` unchanged.
8. Apply steps 5-7 equivalently to `run_list_unclassified` (:901/:903, cmd `"list-unclassified"`) and `build_report` (:1034/:1036, cmd `"report"`; report keeps its existing per-table progress :1119/:1201 as a phase).
9. Update the event-sequence pins: analyze kinds now `progress*(tree) + progress*(scoring) + progress*(tables) + result`; e.g. :2058-2076 becomes tree (1..11,11 fixture tree), scoring (1..N,N), tables (1..M,M); :2154, :2795-2801, :2911-2918, :3437-3446/:3454/:3532-3557 sequences adjusted (download lines still buffered for now — T2 changes them).

**Pinned decisions:** D1-A (callback threading), D2-B + D13-A (writer phase sub-streams, exact API above), D8-A (all three verbs), D10-B (tree-node encode IN scope, `on_node` reporting, total = `paths.len()`).

**Edge cases / failure modes:**
- Zero Unknown texts ⇒ scoring phase never created / total 0 ⇒ NO scoring progress lines; command still emits tables phase + result.
- Chunk encode failure: those texts still advance `done` (resolution), score stays None; no duplicate events.
- Duplicate texts share one encode but each position reports (dedup fact: category_classifier.rs:350-369).
- Cache file absent (`cache_path: None`) ⇒ nothing deduped; every miss reaches encode chunks; all still report.
- Classifier absent (phin.toml no [classifier]) ⇒ `classifier_for` returns before load (analysis_work.rs:322-331) ⇒ NO tree phase, no scoring phase — stream stays progress-free (total-0 shape preserved).
- Warm OnceLock (second classifier verb in the same session) ⇒ no tree-phase events (assemble not re-run); scoring phase still reports (cache hits resolve immediately, still per-text events).
- Empty tree ⇒ `paths.len()==0` ⇒ total 0 ⇒ no tree-phase lines.
- Tree encode error mid-loop ⇒ partial tree-phase events, then today's warning/error path unchanged.
- Report/list-unclassified never had progress before ⇒ their tests gain progress kinds; assert, don't loosen.

**Tests / acceptance criteria:**
- New (category_classifier.rs): `classifier_load_reports_tree_nodes` (or extend :844) — `on_node` sequence exactly (1,11),(2,11)…(11,11) in `fixture_category_texts()` order using StubEncoder's counters; failing encoder: reports stop at the failing node, error unchanged.
- New (writer.rs): phase refusal tests (see brief step 1).
- New (analysis_work.rs): analyze-with-stub-scorer test asserts tree lines (1..T,T), then scoring lines (1..N,N), then table lines (1..M,M), then result — via the existing in-process event capture (update :2058-2076 capture pattern).
- New: cache-hit-only corpus test: all texts resolved without `encode_batch`, scoring phase still N lines.
- New: chunk-failure test: failed chunk's texts counted in done, results None.
- New: warm-session test: second analyze in same session emits NO tree-phase lines but full scoring lines.
- Updated: analysis pins :2058-2076, :2154, :2795-2801, :2911-2918, :3437-3446/:3532-3557; list/report tests gain scoring-phase kinds.
- `cargo test -p core` green (serially).

**Success check:** `cargo test -p core` (serially) green; `cargo fmt --all -- --check` clean.

**Review focus:** phase invariants (duplicate/backwards/overshoot refusal per PhaseStream); event ordering (tree strictly before scoring, scoring before tables, all strictly before result); no progress after terminal; classifier_for stays OnceLock-once (no duplicate tree phases); report/list sequences assert progress where none existed but keep their result payloads identical; test-pin updates match, not loosen, the old invariants.

**Out of scope:** download bytes + dropping the joined warn (T2), idle-clock (T3), UIs (T4/T5), cancel plumbing, plugin protocol, caching tree-node embeddings (out — encoding stays, only visibility is added).

**References:** 01_research.md §Scoring chain, §Writer, §Tree-node encode chain (S12); files above with line refs.
