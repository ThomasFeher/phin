---
type: plan-task
title: core answers list-analyses with built-ins + plugin declarations
id: T3
---
Plan: [02_plan.md](./02_plan.md)
# T3 - core handler for `list-analyses`

**Depends on:** T1 (needs `Command::ListAnalyses`), T2 (needs `analysis_host::list_plugin_analyses`)
**Provisional until:** -
**Size:** 1 file, ~100-140 LOC incl. tests — one `do_command` arm + builder + tests; one deliverable.
**Why:** Makes the wire command real: the daemon answers with the exact set the user must see in the GUI: built-ins plus plugin-declared names.

**Current state (verified):**
- Router chain: `interpret::run → serve → handle_line → Work::do_command` (core/src/protocol/interpret.rs:190-210); chain `RefineWork → AnnotationWork → AnalysisWork → ImportWork → WiredNowhere` (core/src/main.rs:12-19). `AnalysisWork::do_command` arms `Command::Analyze` at core/src/protocol/analysis_work.rs:216-231.
- `pub const BUILTIN_ANALYSES: [&str; 4]` at analysis_work.rs:129-135 (values `categories`, `cashflow`, `monthly-stats`, `biggest-spendings`).
- Plugin config for the run: `analysis_host::analysis_plugins_from_config(&data_dir)` at core/src/technical/analysis_host.rs:136 returns `(Vec<AnalysisPlugin>, Vec<ConfigIssue>)`; called inside AnalysisWork methods (analysis_work.rs:341,498 hold `self.data_dir`).
- T2 produces `analysis_host::list_plugin_analyses(&[AnalysisPlugin]) -> (Vec<String>, Vec<String>)` (names, warnings) and `CMD_ANALYSES`/`analyses_request_line`.
- Event emission: writer primitives `start/progress/log/succeed/fail` (core/src/protocol/writer.rs:234,274,306,329,349); `Event::Result(String, Map<String,Value>)` free-form payload (proto/src/event.rs:47-50). `list-pending` succeeds with payload `{"pending": [...]}` via `writer::succeed` (annotation_work.rs:161-236, esp. :1085 test `list_pending_reports_only_pending_rows`) — the pattern to mirror.
- The doc example `core-event-result-list-analyses` added by T1 (core-protocol.md) fixes the payload shape: `analyses: [{"name": "...", "source": "builtin"|"plugin"}]`.

**Already done / do not redo:** T1's proto plumbing; T2's plugin lister; do not touch `run_analyze`'s unknown-name refusal (analysis_work.rs:379-404, text pinned at :1544); do not touch `analyse_by_name` dispatch (decision 22 comment :333-337 stays verbatim).

**Files:**
- Modify: core/src/protocol/analysis_work.rs (new `Command::ListAnalyses` arm in `do_command` ~:216-231; new `run_list_analyses` fn; unit tests in the existing `mod tests`).
- Read first: analysis_work.rs:216-231 (do_command arms), :333-341 (decision 22 + plugin config call), :379-404 (run_analyze), writer.rs succeed/log signatures, annotation_work.rs:161-236 (list-pending succeed pattern), proto/src/event.rs:47-50.

**Interfaces:**
- Consumes: `proto::command::Command::ListAnalyses` (T1); `BUILTIN_ANALYSES` (:129); `analysis_host::analysis_plugins_from_config(&Path)` (:136); `analysis_host::list_plugin_analyses(&[AnalysisPlugin]) -> (Vec<String>, Vec<String>)` (T2); `writer::log`, `writer::succeed`.
- Produces: handler behavior only — a `result` event with `cmd == "list-analyses"` and payload key `analyses` = JSON array of `{"name": String, "source": "builtin"|"plugin"}` in order: built-ins first (`BUILTIN_ANALYSES` order, `source:"builtin"`), then plugin-declared names in lister order (`source:"plugin"`), deduped per decision 8 (a name already present as built-in is dropped from the plugin section).

**Implementation brief:**
1. Add `Command::ListAnalyses` arm to `AnalysisWork::do_command` calling new private `run_list_analyses(&self, writer)` (name it consistently with `run_analyze`).
2. `run_list_analyses`:
   a. `let (plugins, issues) = analysis_host::analysis_plugins_from_config(&self.data_dir);` — emit ONE `writer::log` event per `ConfigIssue` (enum at core/src/technical/transport_cfg.rs:274) with text exactly `format!("config: {issue:?}")` (do not reuse cli's `config_issue_text` — wrong crate direction).
   b. `let (names, warnings) = analysis_host::list_plugin_analyses(&plugins);` — emit each warning as a `writer::log` event text `format!("analyses: {warning}")`.
   c. Build payload: array as above, dedupe built-in vs plugin (decision 8).
   d. `writer::succeed("list-analyses", serde_json::map! {"analyses": Value::Array(...)})` — mirror the list-pending succeed shape.
3. Unit tests (use existing AnalysisWork test store/fixture helpers as neighboring analyze tests do, e.g. near `analyze_unknown_name_is_an_error_naming_the_builtins` :1522):
   - `list_analyses_lists_the_four_builtins_when_no_plugins_configured`: no `analysis_plugins` key → payload = exactly the 4 built-ins, each `source == "builtin"`, warnings = no `log` events.
   - `list_analyses_lists_plugin_declared_names`: `phin.toml` with `analysis_plugins` pointing at the existing fake plugin fixture mode that declares names (T2's fixture) → payload contains those entries with `source == "plugin"`.
   - `list_analyses_dedupes_plugin_name_that_collides_with_builtin`: fake plugin declaring e.g. `cashflow` → exactly one `cashflow` entry, `source == "builtin"`.
   - `list_analyses_warns_as_log_events_when_plugin_broken`: path pointing at non-declaring/erroring stub → built-ins still present, one `log` event emitted, result still `succeed`.

**Pinned decisions:** #7 payload shape exactly `analyses: [{"name","source"}]`; #8 dedupe builtin-wins; #10 handler never routes analysis dispatch — it only reports.

**Edge cases / failure modes:**
- No data dir config file → plugins empty, no issues → built-ins only (transport_cfg returns empty, no complaint — verified).
- Plugin config key malformed → issue logged as `log`, plugins empty, result still succeeds.
- Plugin lister timeout (slow plugin) → `log` warning, built-ins still returned; handler must still `succeed` — NEVER fail the command because a plugin is broken.
- Two plugins declaring the same plugin name → keep both? pin: dedupe plugin names too (first occurrence wins).
- `list-analyses` mid-session with a live plugin child: the lister spawns its OWN child per plugin (T2 design) — no interference with the analyse-run child lifecycle.

**Tests / acceptance criteria:** the 4 named unit tests above with exact payload assertions; doc example `core-event-result-list-analyses` (T1) remains decodable (it's static, no runtime coupling expected — do not read the doc from this handler).

**Success check:** `cargo test --workspace` green.

**Review focus:** exactly ONE terminal `succeed` even in all warning paths; payload key/order/dedupe matches pinned shape and the T1 doc example; `log` events precede the `result`; no changes to decision-22 dispatch code or the unknown-name refusal text.

**Out of scope:** GUI, plugin protocol docs (T2), proto tables (T1), CLI verb, refusal-text updates.

**References:** analysis_work.rs:129-135,216-231,333-341,379-404,1522; analysis_host.rs:136 + T2 additions; annotation_work.rs:161-236; writer.rs:274,329; core-protocol.md T1 rows/examples.
