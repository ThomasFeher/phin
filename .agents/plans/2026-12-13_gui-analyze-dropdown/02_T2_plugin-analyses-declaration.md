---
type: plan-task
title: plugin protocol — plugins declare their analysis names via `analyses`
id: T2
---
Plan: [02_plan.md](./02_plan.md)
# T2 - plugin `analyses` declaration

**Depends on:** -
**Provisional until:** -
**Size:** 5 files, ~180-240 LOC incl. tests — one new request/event pair in host + doc + example plugin + contract tests; one deliverable (plugins can state which names they provide).
**Why:** The user requirement "plugin-provided names shall be listed" is impossible today: plugins declare nothing and core broadcasts every name to every plugin (decision 22). This task creates the single source of truth: the plugin binary itself.

**Current state (verified):**
- `core/src/technical/analysis_host.rs`: consts `WIRE_VERSION: i64 = 1` :81, `CMD_ANALYSE: &str = "analyse"` :85, event consts `EVENT_TABLE/EVENT_END/EVENT_ERROR/EVENT_PROBE` :88-91. `pub struct AnalysisPlugin { pub argv: Vec<String>, pub name: String, pub timeout_secs: u64 }` :102-113. `pub fn analysis_plugins_from_config(data_dir: &Path) -> (Vec<AnalysisPlugin>, Vec<ConfigIssue>)` :136. `run_plugin_analyses(plugins, names, entries, tree, year) -> (Vec<Table>, Vec<String>)` :408; `run_one_plugin` :440 (child ONCE per plugin, always `process.finish()` ~:484); `ask_one` :493; `probe_refusal` :623-625; timeouts: `plugin_proc::start(argv, name, timeout_secs)` one deadline (plugin_proc.rs:218,264-268), `LineRead::TimedOut` → warning "plugin X timed out after N s" :615, `DEFAULT_ANALYSIS_TIMEOUT_SECS: u64 = 60` :74-80.
- Doc-shape unit test `request_line_carries_the_documented_shape` :1396 pins `plugin-analyse-request` key set via `fenced_block_after` + `read_plugin_protocol_doc` :1163-1180.
- Request-line builder pattern: `analyse_request_line(name, entries, tree, year) -> String` :184 emits `{v,cmd,name,...}`.
- Unit-test stub mechanism: `fake_plugin_argv(mode, ...)` = `python3 core/tests/fixtures/fake_analysis.py <mode>` :1134-1155 (extend that fixture with a mode for the new request if needed — verify its modes before writing; the fixture file exists at core/tests/fixtures/fake_analysis.py).
- doc/architecture/plugin-protocol.md: 9 test-example ids (`plugin-analyse-request` :157, `plugin-analyse-response` :165, `plugin-error` :195, plus importer ids); sections "Process lifecycle" :9, "`analyse` (analysis plugin)" :153, "Versioning" :188.
- core/tests/plugin_contract.rs: `analysis_plugin()` :1100 (real example binary), `analysis_store(...)` :1119, decline test `the_rust_analysis_example_declines_an_unknown_analysis_name` :1245 (verbatim in research).
- core/tests/plugin_protocol_doc.rs: `const EXAMPLE_IDS: [&str; 9]` :52-62 (sorted), test `every_test_example_marker_of_the_plugin_protocol_doc_is_unique_and_known` :208 asserts exactly those 9 ids — **adding a 10th/11th marker requires updating this list**. Companions: every block one JSON object :244; field-parity :269; analyse-response decodes :408.
- plugins/analysis-rust/src/main.rs: `const ANALYSIS: &str = "expense-count"` :75; `answer_request` :327 — `match cmd.as_str()` :350: `"analyse" => answer_analyse`, `_given => error_line("unknown-command", ...)` :353-356 (process keeps running); main stdin loop :371-426.
- Importer precedent for short request/answer before work: importer_host.rs probe :390-457, `plugin_request_line` :615, `decode_probe_answer` :684.

**Already done / do not redo:** the `analyse` request/response pair and its doc examples; decision 22 decline semantics (unknown name → bare `end`) — unchanged.

**Files:**
- Modify: core/src/technical/analysis_host.rs (new consts + request builder + lister + unit tests), doc/architecture/plugin-protocol.md (new `analyses` section + 2 new test-examples + process-lifecycle/versioning sentences), plugins/analysis-rust/src/main.rs (handle `analyses`), core/tests/plugin_contract.rs (contract test), core/tests/plugin_protocol_doc.rs (`EXAMPLE_IDS` → 11).
- Read first: analysis_host.rs (module doc :9-14 decision-22 note; :85-113; :184; :408-530; :615-630), plugin-protocol.md :1-20,153-203, plugin_protocol_doc.rs :52-62,208-241, plugins/analysis-rust/src/main.rs :327-360.

**Interfaces:**
- Consumes: `AnalysisPlugin` (existing), `plugin_proc::start`, existing read/write helpers in analysis_host.
- Produces:
  - `pub const CMD_ANALYSES: &str = "analyses";` and `pub const EVENT_ANALYSES: &str = "analyses";` in analysis_host.
  - `pub fn analyses_request_line() -> String` — emits exactly `{"v":1,"cmd":"analyses"}` (single line, no params).
  - `pub fn list_plugin_analyses(plugins: &[AnalysisPlugin]) -> (Vec<String>, Vec<String>)` — for each plugin: start child, send the request line, read one-line answers until `end`; on `analyses` event read `names` (array of strings); returns `(all declared names, warnings)`; ALWAYS finishes the child. Names order: config order, plugin declaration order preserved.
  - Doc example ids `plugin-analyses-request`, `plugin-analyses-response`.
  - Example plugin answers `analyses` with `{"v":1,"event":"analyses","names":["expense-count"]}` then `{"v":1,"event":"end"}`.

**Implementation brief:**
1. analysis_host.rs: add `CMD_ANALYSES`, `EVENT_ANALYSES` consts (module-private is fine if only used inside — but `list_plugin_analyses` must be `pub` for T3 in a different module: keep `pub` on the function, consts pub like `CMD_ANALYSE`).
2. `analyses_request_line()` mirroring `analyse_request_line` minus params (only `v` + `cmd`).
3. `list_plugin_analyses`: per plugin — `plugin_proc::start(plugin.argv, plugin.name, plugin.timeout_secs)`; `send(analyses_request_line())`; loop `read_line()` with the existing `LineRead` handling: `analyses` → collect `names` (strings; non-string entries → warning, skip); `end` → break; `error` → warning `"{name}: {text}"` and break; any other line (e.g. `table`, `probe`, unknown) → warning "unexpected answer" and break; `TimedOut` → existing-style timeout warning; child ALWAYS finished (same as `run_one_plugin` :484). Collect into `(names, warnings)`. Never panic, never retry.
4. Doc: in plugin-protocol.md add a subsection under the analysis-verb area: "`analyses` (analysis plugin)" — request `{"v":1,"cmd":"analyses"}`, response `{"v":1,"event":"analyses","names":["expense-count"]}` followed by the `end` line; both fenced single-line with markers `plugin-analyses-request` / `plugin-analyses-response`; state: every plugin SHOULD answer; a plugin that answers `error` (e.g. unknown-command) or times out simply declares nothing (listing is advisory — declaration never routes dispatch, decision 22 intact); "Process lifecycle" section note: the child answering an `analyses` request may be the same or a separate spawn (this core lister uses its own spawn). Add one line to "Versioning" (:188): new cmd/event pair, wire version unchanged.
5. plugins/analysis-rust/src/main.rs: in `answer_request` match add `"analyses" => return vec![analyses_answer_line(), end_line()]` — implement a small `analyses_answer_line()` emitting `{"v":1,"event":"analyses","names":["expense-count"]}` using the single `ANALYSIS` const.
6. plugin_protocol_doc.rs: `EXAMPLE_IDS` → `[&str; 11]` including the two new ids (sorted); extend the field-parity test (:269) with checks that the request block keys are exactly `v,cmd` and the response block is one line per example line — the `end` line needs its own handling: keep BOTH new markers each with ONE fenced line (response marker's block = the `analyses` event line only; the `end` line is mentioned in prose, matching the existing single-line convention of `plugin-analyse-response`).
7. analysis_host.rs unit tests (in existing `mod tests` using `fake_plugin_argv` — extend core/tests/fixtures/fake_analysis.py with a mode that answers the `analyses` request, and a mode that answers `error`): `analyses_lister_collects_declared_names`, `analyses_lister_warns_on_error_answer_and_continues`, `analyses_lister_treats_unexpected_answer_as_warning`.
8. plugin_contract.rs: new test `the_rust_analysis_example_declares_its_analysis_name`: `analysis_host::list_plugin_analyses(&[analysis_plugin()])` → names contain exactly `expense-count`, warnings empty; follow `analysis_store`/`cleanup` conventions (:1119).

**Pinned decisions:** #5 — names come from the plugin binary via the new `analyses` request (config duplication rejected). #10 — declaration is listing-only; dispatch unchanged (do not touch `run_plugin_analyses`/`analyse_by_name`).

**Edge cases / failure modes:**
- Old/third-party plugins that don't know `analyses`: they answer `error unknown-command` (example plugin's current default) → warning + no names; plugin MUST be killed via finish, never left hanging.
- Plugin that closes stdin/exits immediately → read yields unreadable/EOF → warning, not panic.
- Malformed `names` (missing key, non-array, non-string entries) → warning, partial collection allowed.
- Timeout budget: reuse the plugin's own `timeout_secs` — do not invent a new timeout constant.
- The two new doc markers MUST have fenced single-line blocks or plugin_protocol_doc tests fail.

**Tests / acceptance criteria:**
- `list_plugin_analyses` unit tests: stub answering `analyses`+`end` → names `["expense-count"]`-style exact match; stub answering `error` → names empty + one warning containing the plugin name; stub answering `table` → one warning.
- Contract test asserts example plugin declares exactly `["expense-count"]`, zero warnings.
- plugin_protocol_doc: 11 ids known/unique; new blocks parse as single JSON objects.
- Existing `the_rust_analysis_example_declines_an_unknown_analysis_name` (:1245) still green (dispatch untouched).

**Success check:** `cargo test --workspace` green.

**Review focus:** child lifecycle (every spawn finished even on timeout/warning paths — no zombie); warning strings don't lose plugin name; doc markers exactly two and fenced single-line; `EXAMPLE_IDS` sort order; dispatch path provably untouched.

**Out of scope:** core-protocol surface (T1/T3), GUI, config schema, decision-22 dispatch changes, CLI.

**References:** analysis_host.rs:9-14,81-113,184,408-530,615-630,1134-1155,1396; plugin_proc.rs:218,264-268; plugin-protocol.md:9,153-203; plugins/analysis-rust/src/main.rs:75,327-360; plugin_protocol_doc.rs:52-62,208-241,244,269; plugin_contract.rs:1100,1119,1245.
