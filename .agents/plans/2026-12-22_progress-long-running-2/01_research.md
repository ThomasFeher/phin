---
type: research
title: Progress for long-running commands (issue #21) — research
---
Spec: [00_spec.md](./00_spec.md)

Scouting via durable-subagents workflow `plan-scouts` (10 scouts, wid 01MAFXJ474V1BZA56YPHJ54GX6). Findings are facts with scout sources; no recommendations.

## Questions asked
- S1-download: model download path, fetch layer, byte-progress feasibility — answered
- S2-writer-progress: writer.rs progress API, wire format, emission sites — answered
- S3-scoring-chain: scoring chain signatures, callback cost, cache effect — answered
- S4-idle-clock: idle clock mechanism, what re-arms, test pins — answered
- S5-tui: TUI loop, blocking point, purity gate, test pins — answered
- S6-gui: GUI/egui loop, blocking point, repaint APIs, test pins — answered
- S7-cli: CLI output path, flush behavior, pipe buffering — answered
- S8-protocol: Event enum, wire grammar, doc-as-test pins — answered
- S11-clarification (gate Q&A): why `list-unclassified` needs the scorer — answered (wid 01MAH5T4B9VG182V5YJ7DGEJWF)
- S12-clarification (gate answer D10-B): tree-node encode chain facts — answered (wid 01MAH8JDCTSD5J2S72GAQ1G2Q0)
- S9-repro: manual reproduction of the 1068-tx product test — answered
- S10-threads: concurrency inventory, command dispatch, cancellation — answered
- scan-seed: facts from the spec's initial scan carried forward (progress exists end-to-end; #20/T4 untimed reads; writer-owned counters; no spinner infra) — not re-asked, expanded by scouts.

## Findings

### Fetch layer / model download (S1)
- `core/src/technical/model_store.rs`: `ensure_model(data_dir, spec, on_progress: &mut dyn FnMut(&str)) -> Result<(), ModelError>` :153; `ensure_model_with(…, fetch: &dyn Fn(&str) -> Result<Box<dyn std::io::Read + Send>, String>)` :182 (test seam).
- Only on_progress call sites: `:200` `on_progress(&format!("downloading classifier model file {}…", file.name))` BEFORE fetch; `:248-250` `on_progress(&format!("classifier model file {} verified (sha256)", file.name))` AFTER verify. Signature carries text only — no byte counters.
- `ureq_fetch` :134: blocking ureq 3.6.0 GET (core/Cargo.toml:18, default features `["rustls","gzip"]`), 10 s connect / 60 s read timeouts, returns `body.into_reader()`; headers discarded at :146 (`let (_parts, body)`).
- Byte hook: ureq 3.6.0 exposes `Body::content_length()` (registry ureq-3.6.0/src/body/mod.rs:202) — `None` for chunked/gzip; NOT a new dependency needed. Current seam drops it.
- Fetch NOT resumable (no Range); body read in an 8192-byte loop while sha256-hashing (model_store.rs:211-233), then atomic write (`fs_atomic::write_atomic_bytes`). Per-chunk read yes, per-chunk callback no.
- Download happens inside `work.do_command` for the FIRST classifier-using verb of a session (`AnalysisWork::classifier_for` :314, `OnceLock::get_or_init`; comment "~458 MB"); runs on the daemon's single session thread — during the fetch the daemon reads no further commands.
- Storage: `<data_dir>/models/<registry-id>/{config.json,tokenizer.json,model.safetensors}` (model_store.rs:92-99; data-files.md:179); registry `model_registry.rs:19,64-79` (pinned sha256s, HuggingFace resolve URLs); config key `classifier.model` in `<data-dir>/phin.toml` (transport_cfg.rs:631).
- Pins: model_store.rs:565/:569 pin the exact two progress texts; ignored real-download test asserts `progress.len() >= 6`.
- Contradictions to issue text: "idle timeout kills the session" partly stale (in-flight reads untimed since #20/T4, transport.rs:463-468); "CLI block-buffered to a pipe" — Rust stdout is `LineWriter` (line-buffered even to pipes), empirically verified by scout S7 (see CLI section); "joined warn line after completion" — accurate.

### Writer / progress counters (S2)
- `core/src/protocol/writer.rs` is the ONLY place progress framing is produced in core. `EventSink { write_line(&mut self, line: String) }` :91 (one complete `\n`-terminated frame per call); `CommandStream { cmd, total, done, cancel_requested, terminal }` (private) :220-232.
- `start(cmd, total)` :237 — `total=0`: legal, writes NO progress at all; any later `progress()` returns `Err(TotalPassed(0))`.
- `progress(stream, sink, file) -> Result<i64, WriteError>` :292 — **monotonic ownership**: `done` private, raised by exactly 1 ONLY after the frame was accepted; caller never supplies `done`; cannot repeat/backwards/pass total; overshoot → `WriteError::TotalPassed(total)` (enum :166).
- `log(stream, sink, level, text)` :330; `succeed` :355; `fail` :377; `cancel` :395; `request_cancel` :263 / `cancel_requested` :272. `run`/`CommandWork` (:414/:450) are TEST-ONLY in production — wired phases drive start/progress/log/succeed themselves (interpret.rs:201-206).
- Production progress emitters: import_work.rs:666 (per file, live, in-loop); analysis_work.rs:682 (analyze, per TABLE, retroactive); :1119/:1201 (report per table + final file). Streams started but never emitting progress: annotation/refine/listings (fixed totals) — a client bar would show 0/N for those.
- Writer↔session: daemon stdio sink flushes per line (core/src/main.rs:47,116-138); daemon socket `LatchSink` write_all+flush per line (transport.rs:679-700); CLI client read loop hands every event to `on_event` and continues on progress/log (cli/src/session.rs:220-260).
- Key order on the wire is lexicographic (serde_json without preserve_order) — tests decode back, never byte-compare (UNVERIFIED exact byte order).

### Scoring chain (S3)
- `read_view_with(dir, Option<&dyn CategoryScorer>, threshold) -> View` @ view.rs:184 — pass A collects `(entry-index, text)` pairs left `Unknown` by rules/overrides (text = `"{description} {counterparty}"` trimmed, :222); exactly ONE `scorer.score_batch(texts.as_slice())` @ view.rs:241; pass B gates `>= threshold` :255. No callback/sink parameter anywhere.
- `trait CategoryScorer` @ category_classifier.rs:80: `score(&self, &str) -> Option<(String,f64)>` :84; `score_batch(&self, &[String]) -> Vec<Option<(String,f64)>>` :91 (defaulted loop); `persist_cache(&self) -> Result<(),String>` :103.
- `Classifier::score_batch` impl :318 — cache split :336-371 (hit ⇒ zero encoder calls, misses deduped by `classifier_cache::text_key`); `for chunk in misses.chunks(SCORE_BATCH_CHUNK)` :369 (const 64 @ :112) → `encoder.encode_batch(faces)` :371; chunk failure ⇒ all-`None` for the chunk.
- `trait EncoderLike` :119: `encode_text` :122; `encode_batch(&[&str]) -> Result<Vec<Vec<f32>>,String>` :130 (defaulted). `SentenceEncoder::encode_batch` :259 — one tokenizer call + one padded forward, no internal chunking ("chunking is the CALLER's job" :241-243), whole batch aborts on error.
- Per-analyze flow: `do_command` :529 → `run_analyze` :649 → `analyse_by_name` :590 → `classifier_for` :314 (OnceLock — model fetch+load ONCE per session) → `view::read_view_with` :599 → single `score_batch` → `persist_classifier_cache` → **only then** `writer::start(verb, run.tables.len())` :674 → one `progress` per table :682 → one `result` :712. All scoring happens before any stream event exists.
- `read_view_with` with a scorer is called at 3 sites: analysis_work.rs:599 (analyze), :903 (list-unclassified), :1036 (report). Texts per read = rows left `Unknown` (upper bound = corpus size, 1068 in the issue corpus). Encoder calls per analyze = ceil(distinct_misses/64).
- Callback threading cost: would change 3 trait/public signatures (`CategoryScorer::score_batch`, `EncoderLike::encode_batch`, `read_view_with`) plus two stub-encoder test seams and ~30 `score_batch`/`persist_cache` test call sites in category_classifier.rs — no default-parameter mechanism. `encode_batch` has no loop to report from below the whole-batch forward.
- `Classifier::assemble` ~:245 encodes tree nodes ONE at a time (`encode_text`), once per session load — a second scoring-shaped silence, outside the issue's per-text chain.
- Classifier cache: `state/classifier-cache.csv` (classifier_cache.rs; key = sha256(trimmed text) first 20 hex :97; identity stamp sha256(id;file-digests) :79). Hits still reach `score_batch` (inputs) but never `encode_batch`.

### Idle clock / liveness (S4)
- `CommandClock { last_command: Instant, in_flight: bool }` @ transport.rs:311,326; `SharedClock = Rc<RefCell<_>>` :331; `is_terminal_event` :350 (Result|Error|Cancelled only); `DEFAULT_IDLE_SECONDS = 15*60` :237; `--idle-timeout=` flag :249; `HANDSHAKE_TIMEOUT_SECONDS=5` :1752.
- Read side `StreamText::read_text` :449 re-arms deadline before EVERY blocking read: if `in_flight` → `set_untimed_read` (:1696, no deadline); else `set_read_deadline(remaining_window_seconds(…))` (:1723, floor 1 s). ANY completed line read → `last_command = now` + `commands_read += 1` (:567-570); decoded terminal Outbound → `in_flight=false` (:587).
- Write side `LatchSink::note_delivered_line` :650 — inbound command → `last_command=now; in_flight=true` (:664-666); terminal Outbound → re-arm + clear (:667-671). Doc :644-647: "`hello`, `progress`, `log`, … touch NOTHING… progress events are NOT completions." Called only after successful write+flush (:696).
- Net truth today: daemon-side progress/log re-arm NOTHING; interface read side already re-arms on ANY line (:567) — invisible because in-flight reads are untimed. Daemon's own `in_flight` is never set (daemon never writes inbound commands), so the daemon's session read always carries a deadline (remainder, floor 1 s). Accept-loop clock advances only between sessions (:2418-2430).
- Test pins: transport_lifecycle.rs:473 (handshake-only child idles out + lock removed); :990 two-interface interleave — reader B stream pinned verbatim `progress|progress|progress|progress|progress|result` (:1251); :1265 config-key idle exit; :1453 helper `in_flight_session_work` + :1538 `a_command_running_past_the_idle_window_still_answers_and_the_daemon_idles_out_after_it` (fixture sleeps 5 s, emits NO progress lines). In-process twins: transport.rs:6001 (route 6a read-deadline only), :6059 (6b accept-loop exit), :6120 (6c IdleTimeout arm fires); adjacent clock pins :6354 (arrival never extends), :6429 (silent session consumes window), :6496 (remainder math as VALUE not wall clock, issue #11), :6607 (command line restarts window), :6679 (late connection floor 1 s), :6748 (after completion full window again), :5856 (default 15 min), :6920/:6989/:7056 (idle_timeout key type/precedence).
- If outbound progress/log re-armed the clock: :1538's post-completion idle-out UNAFFECTED (fixture streams no progress); **no test pins that progress does NOT re-arm** — only the doc comment :644-647 states it (doc-vs-test gap). Docs phrase the window as "15 minutes WITHOUT commands" — the authority is core-protocol.md's Transport idle row.
- Contradictions: spec's line refs :874/:917 are helpers (live_session_work :808, drain_lines :910), not tests; twins at :6001/:6059/:6120; :1484-1705 spans helper :1453 + test :1538.

### TUI (S5)
- `app_loop` @ tui/src/main.rs:226-258: `terminal.draw` → BLOCKING `event::read()` (:237) → `app.handle_key` (:245) → redraw (:255). One key → one draw. No `event::poll`, no thread, no timer in tui/src (grep zero hits).
- `Daemon: CommandRunner` @ tui/src/main.rs:59-114 holds `Option<session::Client>`; `CommandRunner::run(&mut self, command, on_event: &mut dyn FnMut(&Event)) -> Outcome` @ tui/src/model.rs:57-63 (command by VALUE — frames not Clone).
- `Client::run` @ cli/src/session.rs:191-278: writes frame, then `loop { self.connection.text.read_text() }` (:213) — BLOCKING socket read on the SAME thread as the UI; `on_event` fires per event (:245); exits only on terminal (:249-257). Called from `TuiApp::handle_key` Enter arm @ app.rs:739-752 and assign actions :700-730 — synchronous inside the key handler. UI frozen mid-command; redraw only after run returns.
- `SessionModel::handle_line` @ model.rs:75-127 wires on_event → `cli::render::render_event` pushing into `out` (progress lands in `out` as they arrive, undrawn).
- Purity gate tui/tests/app_purity.rs: app.rs imports NO terminal-event crate; main.rs translates crossterm keys → KeyInfo (:262+). Any timer/pump must live in main.rs side.
- crossterm 0.29.0 (tui/Cargo.toml:22) — `event::poll(Duration)` available but used nowhere; ratatui 0.30.2.
- `AssignScreen.busy: bool` @ app.rs:226 — dead field (only init false :240; never read/set elsewhere; no test pins).
- Status row (assign screen draw) @ app.rs:449-457 — static key-hint text; `draw_prompt` :839-880 has NO status row.
- Test pins: tui_lifecycle.rs:203-238 (doc-example progress event renders as ONE log entry `"progress import 12/30 bank_a.pdf"`; FakeRunner hands whole event list at once — no timing pinned); :425-470 (progress line before `lost:` line survives session loss).
- Cancellation contradiction (relevant to de-blocking): `cancel` on the same connection is unreachable while work runs (interpret.rs:319-335 reads one line then runs to completion); transport.rs:169-171 lists cross-session cancel as Deferred.

### GUI (S6)
- eframe/egui 0.38.0 (gui/Cargo.toml; Cargo.lock). `App::ui` = `fn ui(&mut self, ui, frame)` (eframe epi.rs:197) — no `logic_update`/`paint` split; `egui::CtxReq` does NOT exist in 0.38.
- Repaint-control APIs (verified from vendored sources): `Context::request_repaint` (context.rs:2147), `request_repaint_of` :2164, `request_repaint_after(Duration)` :2198, `request_repaint_after_secs` :2206, `request_repaint_after_for` :2241, `set_request_repaint_callback` :2287. GUI uses only `ui.ctx().request_repaint()` at main.rs:142 (after commands).
- `gui/src/main.rs:135-143` inside one frame: `dispatch_requests` → loop `self.run_command(command)` → fully synchronous; `run_command` :79 → `client.run(command, &mut |event| self.model.apply_event(event))` :103 — `Client::run` blocks INSIDE `App::ui` until the terminal event; no repaint during a command.
- Startup: main.rs:161-167 `open_at_startup()` + `fetch_analyses()` block before `run_native`; documented "pinned decision… one blocking round-trip, no retry loop and no timer" (:65-77).
- `UiModel.status: String` @ model.rs:284 — set only by run_command outcomes (:105-121 done/error/ended/lost) and startup failure; drawn view.rs:22 `ui.label(format!("status: {}", model.status))`. GUI header claim "status field shows progress" is false today. `model.events: Vec<String>` unbounded (model.rs:325-329).
- Model/view split: view writes `Inputs` only; `UiModel::dispatch_requests` (model.rs:557) is the only reader; headless gate gui/tests/model_headless.rs:699 `model_module_does_not_import_eframe` (model.rs must not import eframe/IO).
- `Command::Cancel` + `Outcome::Done(Cancelled)` exist (proto/command.rs:84-85; session.rs:247-249) but GUI never wires them.
- Test pins: model_headless.rs:104-136 events_render_into_log — doc-example events produce exactly one line each via render_event, non-result events grow NO structured field.

### CLI (S7)
- `Client::run` reads one line at a time, calls `on_event` immediately — CLI already streams events live; only blocks for the terminal event (D18).
- Print path: cli/src/main.rs:92-94 closure `println!("{}", render::render_event(event))`; errors/Lost to stderr (:99). Flush today: ONE explicit flush before exit (:103-106); assign path flushes at :71-75/:82-86. No per-event flush anywhere.
- Piped stdout: Rust `Stdout` is `LineWriter` — flushes at every newline INCLUDING pipes. Empirically verified (2-line program piped to `while read`: first line appeared 1.5 s before the second existed). → issue's "block-buffered to a pipe" is WRONG for this codebase. Doc: https://doc.rust-lang.org/std/io/struct.Stdout.html
- Per-event flush candidates (only two): main.rs:93 (inside closure, after println) or session.rs:240 (around on_event).
- stdin: only `assign-categories` reads stdin (assign.rs:275-278); command verbs never read stdin. tty detection: none in cli/core/proto/gui (only tui/src/main.rs:136). cli deps = proto, core, serde_json only.
- Daemon sink already flushes per line (core/src/main.rs:116-138; transport LatchSink:688).

### Protocol / wire (S8)
- `pub enum Event { Hello(String,String,i64,Option<String>), Progress(String cmd, i64 done, i64 total, Option<String> file), Log(String level, String text), Result(String, Map<String,Value>), Error(Option<String>, ErrorReason, String), Cancelled(Option<String>) }` @ proto/src/event.rs:33-65 (Progress at :48).
- Grammar: progress encode :161-168 / parse :218-225 — `cmd` text required, `done` int required, `total` int required, `file` text OPTIONAL; log encode :169-172 / parse :227-231 — `level` and `text` both REQUIRED (renderer accepts empty level, render.rs:101-107).
- Framing: `decode_line` codec.rs:148, `encode_frame` :198; unknown event name → `CodecError::UnknownEvent` (:66, test :604); unknown FIELDS ignored (:145, test :642) — extra fields on an existing event are tolerant-of-old; new event names are not. Reserved `Result`-map keys `v`/`event`/`cmd` refused (:79-84).
- `PROTOCOL_VERSION: i64 = 1` commands.rs:86; field names `v`/`event`/`cmd` :89/:92/:97.
- core-protocol.md: `## Events` :238; prose :240-245 "exactly one `result` (or `error`/`cancelled`) per command; `progress` and `log` may appear any number of times"; NO event-kind table (only Commands table :175); test-example markers `core-event-progress` :250-252 (`{"v":1,"event":"progress","done":12,"total":30,"file":"bank_a.pdf","cmd":"import"}`), `core-event-log` :257-258, error :393, cancelled :438-440, cancel command :435-436; `## Transport` :8 (idle semantics), `## Versioning` :161, `## Cancellation` :427-445, `## Unknown input` :458 (65 536-byte bound). Doc-as-test: codec.rs:988 `every_test_example_of_the_core_protocol_doc_decodes_and_round_trips` decodes EVERY marked example line — editing the doc edits the pin.
- Round-trip pins: codec.rs:903 every-event test; Progress pins :928-939 (with-file 12/30, and 0/0 None); Log :940-945.
- Renderer pins: render.rs:86-105 shape `progress [<cmd> ]<done>/<total>[ <file>]`; tests :326-331, :405-408, :522-558.
- Analysis pin: analysis_work.rs:2058-2076 — analyze kinds exactly `["progress","result"]`, `progress_of == [(1,1,"")]`; :2154; :2795-2801; :2911-2918; :3437-3446/:3454/:3532-3557 warn-once download-log pins.
- Cheaper mechanisms (facts): `Log(level,text)` accepts any text, any number of lines; `Progress(cmd,done,total,file)` counters fit per-text item counts; byte counters NOT (no field; file is text); `Result(cmd,Map)` carries arbitrary JSON but is terminal.

### Reproduction (S9)
- Realistic 1068-tx store EXISTS on this machine: `/mnt/ssd/tom/src/phin_test/2025/` — 12 real GLS PDFs, transactions.csv exactly 1068 lines, phin.toml `core.idle_timeout = 7200` with comment "first classifier pass over 1068 texts" (=/home/tom/src/phin_test/2025 via symlink). Repo `testdata/` is synthetic (51 tx).
- Model cache PRESENT: `…/2025/models/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2/` — config.json 645 B, tokenizer.json 9,081,518 B, model.safetensors 470,641,600 B (~480 MB). Embedding sidecar `state/classifier-cache.csv` PRESENT: 4.77 MB, 1009 embeddings (identity stamp `ba702413ef0ed5ceeece`). Nested duplicate `…/models/models/…` anomaly (cause unknown).
- Stale `state/core.lock` (Dec 22, address 127.0.0.1:47623, no process running) — store-identity handshake token refuses foreign-store locks.
- Cold-classifier sequence: remove `state/classifier-cache.csv` (full encode) and/or `models/…` (~480 MB re-download); then `./target/debug/phin-cli --data-dir=/mnt/ssd/tom/src/phin_test/2025 analyze categories`. Pitfall: an UNREBUILT `target/debug/phin-core` answers without `store` key → interfaces refuse ("reports no store identity").
- Verbs: `import PATH`, `analyze NAME [--year=]`, `report FORMAT`, `set-category`, `confirm-annotation`, `list-pending`, `list-categories`, `list-unclassified`, `add-category`, `assign-categories`, `shutdown`; flags `--data-dir=PATH`, `--core-executable=PATH` (args.rs:365-386, :40-41, :636-655). Built-in analysis NAME = `"categories"` (analyse_categories.rs:60). Classifier OFF when phin.toml `[classifier]` absent (transport_cfg.rs:631, DEFAULT_THRESHOLD 0.4).
- Timings: 32 min/~1.7 s/text pre-#20 (issue #20 body, plan gui-missing-categories/03_impl.md:94); post-#20 20-text first pass 5.73 s, reload 1.87 ms zero-encode, ~1.6× batched (plan classifier-scoring-cache/03_impl.md T3) → 1068-tx cold-encode ≈ several minutes (extrapolation, UNVERIFIED). No wall-clock pins in tests.

### Concurrency / dispatch (S10)
- No async runtime anywhere (no tokio/crossbeam/rayon/futures in any Cargo.toml). `std::thread::spawn` in production ONLY core/src/technical/plugin_proc.rs:270-277, :586-605, :713-731 (plugin IO pumps) — precedent for threads + `std::sync::mpsc`. All other spawns are `#[cfg(test)]`.
- `serve_daemon` transport.rs:2345: single-threaded non-blocking-accept loop, ONE CONNECTION AT A TIME (:2334-2343; concurrent sessions DEFERRED).
- `interpret::run_session` :319 → `handle_line` :372 → `serve` :444 → `work.do_command` :477 INLINE on the session read thread; no worker. analyze: `analyse_by_name` :593 runs entire computation BEFORE `writer::start` :672 (per-table progress retroactive). report same (:1031 before :1021). Import is the only live per-item loop (:648-666, cancel check between files).
- Cancellation on paper only: `cancel` decoded at :465 → `cancel_last` :651-679 starts a FRESH total=0 stream to emit `cancelled` for the already-finished command; between-item `cancel_requested` checks reachable only via test-injected pre-cancelled streams (analysis_work.rs:3014, import_work.rs:1748). No ping/status command exists (interpret.rs:455-460).
- toolchain comment transport.rs:2324 "this toolchain has no poll primitive and no stdlib channel" — contradicted by plugin_proc's mpsc/thread use (stale comment, UNVERIFIED which toolchain).

### Tree-node encode chain (S12, gate answer D10-B)
- `Classifier::assemble` @ core/src/technical/category_classifier.rs:244-275 — private `fn assemble(encoder: Arc<dyn EncoderLike>, tree: &category::Tree, cache: classifier_cache::Cache, cache_path: Option<PathBuf>) -> Result<Classifier, String>`; body :250-263: `for path in every_path(tree)` (:251), text = `path.split(":").join(" ")` (:252), ONE `encoder.encode_text(&text)` per node (:253); first Err aborts the whole load (`"the category [{path}] could not be embedded: {reason}"` :254-257). No progress hook, no batching.
- Node enumeration: `every_path(tree) -> Vec<String>` :516-537 — FULL Vec materialized eagerly at :251 before the loop ⇒ **tree total count (`paths.len()`) known before the first encode**. Tree source `categories.csv` (analyse_categories.rs:68, `category_tree_at` :116-153; `Tree` core/src/domain/category.rs:64).
- Constructors: `Classifier::load` :183-190 (`SentenceEncoder::load` :188 then `with_encoder_cached` :189); `with_encoder` :199-207; `with_encoder_cached` :212-240. Only production call of `Classifier::load`: analysis_work.rs:374, inside `classifier_for`'s `get_or_init` (:321): fetch (`model_store::ensure_model(_with)` :347-352) BEFORE load BEFORE assemble — once per session.
- Tree-node embeddings NOT cached: "never the tree node embeddings, which the load computes and the process keeps" (:166-168; module doc :23-35); assemble re-encodes every node on EVERY load; session-level OnceLock memoizes (:245,321).
- `classifier_for` call sites (exactly 3): analysis_work.rs:597 (analyze), :901 (list-unclassified), :1034 (report); all inside `do_command(&mut self, command, sink: &mut dyn EventSink)` :462-490 — always inside a wire command with a live sink (sink not currently threaded down to classifier_for; signature :314-322 has no sink/callback). Verbs NOT touching classifier: list-analyses, list-categories, list-pending (falls to ImportWork).
- Threading cost: nothing in assemble/load/with_encoder*/classifier_for accepts a callback or EventSink. Adding a callback param to the pub constructors breaks 28 test call sites: `with_encoder(` 11 sites (:850,:867,:898,:933,:942,:1072,:1103,:1118,:1153,:1185,:1300), `with_encoder_cached(` 17 test sites (:1346,:1378,:1419,:1438,:1476,:1521,:1569,:1602,:1641,:1674,:1707,:1753,:1792,:1844,:1898,:1952,:2012) + 1 production (:189), `Classifier::load(` 1 site (analysis_work.rs:374); private `assemble` change breaks zero external sites. No other crate calls these constructors (workspace grep).
- Test seams: `StubEncoder` :727 (counters `asked_texts` :754), `DefaultBatchEncoder` :1224; closest assemble pin `classifier_load_scores_every_tree_node` :844 (embeddings.len()==11 :856, exact ask order :857); helper `tree_node_count` :2255-2257. No test pins any progress during construction (none exists).

### `list-unclassified` semantics (S11, gate Q&A)
- The verb lists entries whose classification resolved to `Classification::Unknown` AFTER the model layer (doc comment analysis_work.rs:900-913; threshold of D18); only extra filter is `belongs_to_year`.
- Model verdicts are NOT persisted: doctrine "Classification is Derived, never Stored" (architecture.md; classifier_cache.rs:6-9; view.rs:172-174 "this function writes not one byte"); `transactions.csv` has no category column (store_transactions.rs:241); user categories persist only in `overrides.csv` + rules (store_sidefiles.rs:7,39,168,209).
- `read_view_with` pass A collects only rows override+rules left Unknown (view.rs:205-222); pass B THE gate `if *score >= threshold` (view.rs:246-252); model consulted ONLY for those rows; below-threshold or None stays Unknown (view.rs:163-182). Zero remembered rows ⇒ NO scorer call (view.rs:229-230). No classifier configured ⇒ `classifier_for` returns None (analysis_work.rs:323-330,368-385), read is rules-and-overrides view (fixture pin :2642-2708).
- `state/classifier-cache.csv` stores embeddings not categories (classifier_cache.rs:4-14); cannot answer "unclassified" alone.
- Model-free view exists (`view::read_view` :158) but NO wire verb exposes it.
- Cost: lazy once-per-session model fetch (~458 MB, analysis_work.rs:305-308); batched `score_batch` 64/chunk; cached embeddings zero encoder calls; sidecar full atomic rewrite after any encoding (persist_classifier_cache :433,913).

## Gaps / UNVERIFIED
- Byte-level download progress for HuggingFace files: `Body::content_length()` present but value for `resolve/main` endpoints (non-gzip) not verified against live HF headers — verify by a logged HEAD/GET probe or prototype.
- Exact byte order of emitted wire lines (lexicographic assumption) — no test depends on it; verify only if a byte-comparison test is ever added.
- Whether ureq keeps connection alive long enough for a 480 MB read with 60 s *per-read* timeout (chunk gap risk under slow links) — current code already does it successfully once (cache exists), so practically proven; not re-verified.
- Post-#20 wall time of a cold 1068-text encode (~several minutes extrapolation) — verify during manual acceptance task.
- Cause of `models/models/` nested duplicate in the user store — irrelevant unless touched; would need filesystem forensics.
- No test currently locks "progress does NOT re-arm" (doc-comment-only rule) — verify by running the full idle-pin suite after the change.

## Handoff
Status: ready
Next: ./02_decisions.md
Open questions for planning: analyze stream shape with per-text counters; wire representation of byte-level download progress; liveness re-arm exact rule; TUI/GUI de-blocking mechanism; checkpoint choice; scope of scoring-progress to other verbs; manual-test cost (cache deletion).
