---
type: plan-task
title: GUI replaces the free-text analyze field with a drop-down
id: T4
---
Plan: [02_plan.md](./02_plan.md)
# T4 - GUI analyze ComboBox drop-down

**Depends on:** T1 (Command variant exists), T3 (daemon answers)
**Provisional until:** -
**Size:** 5 files, ~130-180 LOC incl. tests — model fold + view widget + startup fetch; one deliverable closing issue #14.
**Why:** The user-facing deliverable: the free-text `analyze` field becomes a drop-down listing built-ins and plugin-declared names in two sections.

**Current state (verified):**
- gui/src/model.rs: `UiModel` :49 (`status, events, pending, affected, last_tables`); `pub fn apply_event(&mut self, event: &Event)` :86, folding `Event::Result` payload keys `affected` :91-99, `pending` :105-124, `tables` :126-131 (verbatim `serde_json::Value` kept). `Inputs` :143 `#[derive(Debug, Default)]` :142 with `analyze_name: String` :147, `analyze_requested: bool` :163. `pub fn dispatch_requests(&Inputs) -> Vec<Command>` :181; analyze push :186-188 (`analyze_requested && analyze_name.len() > 0` → `Command::Analyze(name, None)`). Hygiene gate test gui/tests/model_headless.rs:316-347 forbids `eframe, egui, std::fs, std::io, std::env, std::net, std::process, std::path` inside gui/src/model.rs — model already uses `serde_json` (last_tables) which stays allowed.
- gui/src/view.rs: `pub fn draw(ui: &mut Ui, model: &UiModel, inputs: &mut Inputs)` :18; analyze row `verb_field(ui, "analyze", &mut inputs.analyze_name, "name", &mut inputs.analyze_requested)` :39-45; `verb_field` builder :84-90 uses `egui::TextEdit::singleline`.
- gui/src/main.rs: struct `Gui` :35 (`data_dir, core_executable, client: Option<session::Client>, model, inputs`); `open_at_startup` :54 called in `main` before window at :157; `run_command(Command)` :69 (blocking `client.run`, sets `model.status` on Outcome); frame loop :115-130 (`view::draw`, then `dispatch_requests`, then sequential `run_command` per command, `request_repaint`).
- cli/src/session.rs `Client`: only `open` :101 and blocking `run` :136 — no non-blocking API; GUI already tolerates startup blocking (open_at_startup before window).
- egui 0.38.0 ComboBox: `from_id_salt`, `selected_text`, `show_ui`, `ui.selectable_value`; NO `menu_width`/`default_bias` (use `width`/`popup_style` if needed).
- Tests: gui/tests/model_headless.rs — `doc_example` helper :32-74; `analyze_tables_captured_as_json` :187 reads doc id `core-event-result-analyze`; `dispatch_maps_inputs_to_commands` :216 (verbatim pins `Command::Analyze("biggest-spendings", None)` and "a clicked button with empty fields runs nothing" incl. `Inputs { analyze_requested: true, ..Inputs::default() }` → no command). **`Inputs` fields do not change in this task, so this test must keep passing untouched.**
- GUI deps (gui/Cargo.toml:12-17): `cli, proto, serde_json, eframe, egui` — no new dependency needed (Command comes via proto via cli's re-export path gui uses; verify the existing `use` of proto in gui/src/main.rs imports `Command` already — it does, run_command takes `Command`).
- Docs: doc/architecture/architecture.md:230-232 states GUI maps user actions to commands only; GUI section has no analyze-field text yet — add one line describing the drop-down.

**Already done / do not redo:** T1/T3 protocol; `Inputs.analyze_name` string plumbing into `dispatch_requests` (keep as-is); `render_event` reuse (D4 — never re-implement); `analyze_tables_captured_as_json`.

**Files:**
- Modify: gui/src/model.rs (UiModel field + fold + struct), gui/src/view.rs (ComboBox replaces verb_field for analyze only), gui/src/main.rs (startup fetch), gui/tests/model_headless.rs (new fold test + maybe re-pin import list), doc/architecture/architecture.md (GUI section line).
- Read first: gui/src/model.rs (whole), gui/src/view.rs :18-90, gui/src/main.rs :35-130,155-160, gui/tests/model_headless.rs :32-74,142-196,216-347.

**Interfaces:**
- Consumes: `Event::Result` payload key `analyses` array of `{"name": string, "source": "builtin"|"plugin"}` (T3 exact); `Command::ListAnalyses` (T1); egui 0.38 ComboBox API.
- Produces:
  - `#[derive(Debug, Clone, PartialEq)] pub struct AnalysisChoice { pub name: String, pub source: String }` in gui/src/model.rs (toolkit-free; `source` values exactly `"builtin"`/`"plugin"`).
  - `UiModel` new field `pub analyses: Vec<AnalysisChoice>` (Default = empty).
  - `apply_event` new fold: on `Event::Result` payload `payload.get("analyses")` array → map entries with string `name` and `source` into `self.analyses`; non-array or missing entry fields → skip entry; `Some(_other)` (wrong type) → clear to empty (mirror the `pending` fold style :105-124).
  - view.rs: `fn analyze_field(ui: &mut egui::Ui, choices: &[AnalysisChoice], field: &mut String, requested: &mut bool)` — label "analyze", `egui::ComboBox::from_id_salt("analyze-name").selected_text(field.clone()).show_ui(ui, |ui| ...)`; when `choices` is non-empty first draw a disabled section header `ui.label("built-in analyses")` then `ui.selectable_value(field, c.name.clone(), &c.name)` for each `source == "builtin"`, then header `"plugin analyses"` and same for `source == "plugin"`; when empty, popup shows `ui.label("no analyses listed")`; then the analyze button exactly as `verb_field` did (`*requested = ui.button(label).clicked()`).
- Replace the `verb_field(... "analyze" ...)` call at view.rs:39-45 with `analyze_field(ui, &model.analyses, &mut inputs.analyze_name, &mut inputs.analyze_requested)`; other `verb_field` uses untouched.

**Implementation brief:**
1. model.rs: add `AnalysisChoice` struct + `UiModel.analyses` field + fold in `apply_event` (after the `tables` fold :126-131), parsing `serde_json::Value` — entries: `entry.get("name").and_then(Value::as_str)` and same for `source`; only accept `source` in {`"builtin"`, `"plugin"`} else skip entry.
2. main.rs: new method `fn fetch_analyses(&mut self) { self.run_command(Command::ListAnalyses); }`; call it in `main` right after `app.open_at_startup();` (:157). If the client failed to open, `run_command` already re-opens and returns silently on failure — analyses stay empty until a later successful fetch; NO retry loop, NO timer (re-fetch happens only at startup; note in code comment).
3. view.rs: implement `analyze_field` as pinned in Interfaces; ComboBox width default; header labels via `ui.add_enabled(false, ui.label(...))` or plain `ui.label` (plain label is fine inside popup).
4. gui/tests/model_headless.rs: new test `list_analyses_result_folds_into_choices`: build `Event::Result` by decoding the doc example id `core-event-result-list-analyses` via the existing `doc_example` helper (:32-74), apply to `UiModel::default()`, assert `model.analyses` == 5 choices matching the doc example exactly (4 builtin + 1 plugin expense-count) with exact `name`/`source`; second assert: wrong-type payload (`"analyses": 7`) → `analyses` cleared/empty. Test must live in the same file so the hygiene gate (:316) still checks model.rs.
5. architecture.md GUI section (~:230-232 area): one sentence: the analyze verb picks its name from a drop-down fed by the daemon's `list-analyses` answer (built-ins + plugin-declared), still purely UI-state — no financial logic.
6. Do NOT remove or alter `Inputs.analyze_name` semantics, `dispatch_requests`, or existing tests' Inputs literals.

**Pinned decisions:** #2 replace the free-text field outright; #9 one blocking startup fetch via `run_command`; #7 `name`/`source` keys; ComboBox two-section layout makes built-in vs plugin "clear at drop-down time" (user requirement, decision 1).

**Edge cases / failure modes:**
- Daemon unreachable at startup → fetch silently fails (status shows `lost:`), `analyses` stays empty → ComboBox popup shows "no analyses listed"; analyze button with empty `analyze_name` runs nothing (existing rule, test-pinned) — user still sees the reason in status text.
- `analyses` payload with unknown `source` value → entry skipped (forward compat).
- Re-opening daemon after `Lost`: analyses persist in UiModel (stale list is acceptable until next app start — log in code comment).
- ComboBox `selected_text(field.clone())`: field may hold a name not in choices (e.g. stale default) — combo still shows it; harmless.

**Tests / acceptance criteria:**
- New `list_analyses_result_folds_into_choices` (exact assertions above).
- `dispatch_maps_inputs_to_commands` (:216) and `analyze_tables_captured_as_json` (:187) green **unmodified**.
- Hygiene gate `model_module_does_not_import_eframe` (:316) green.
- `cargo test --workspace` green.
- Observable: `cargo run -p gui -- --data-dir <dir>` shows the analyze row as a ComboBox; opening it shows sections `built-in analyses` (4 entries) and `plugin analyses` (`expense-count` when the example plugin is configured in that data dir); selecting `cashflow` + clicking analyze behaves exactly like the old text path.

**Success check:** `cargo test --workspace` green, then the observable drop-down check above (user verified issue #14).

**Review focus:** no I/O/egui leaked into model.rs; startup fetch cannot block more than daemon spawn already did (single round-trip); ComboBox id salt stable; existing analyze tests untouched; `source` string constants match T3/T1 exactly.

**Out of scope:** CLI/TUI, plugin protocol, proto tables, category-tree features (issues #15/#16), non-blocking Client API, GUI lifecycle test harness.

**References:** gui/src/model.rs:49,86-131,142-169,181-188; gui/src/view.rs:18-52,84-90; gui/src/main.rs:35-130,155-160; gui/tests/model_headless.rs:32-74,187,216,316-347; cli/src/session.rs:101,136; core-protocol.md T1 example `core-event-result-list-analyses`.
