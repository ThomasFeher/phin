---
type: research
title: GUI analyze as drop-down button (issue #14) — research
---
Task: [00_task.md](./00_task.md)

# Research

## Questions asked
- S1: fetch GitHub issue #14 verbatim (title, body, comments, labels) -> answered
- S2 (gui-flow): map the GUI analyze flow end to end; locate the free-text field; find existing choice-widget patterns -> answered
- S3 (categories): where are analysis names / categories defined, how fixed are they, how validated, wire serialization, tests -> answered
- S4 (conventions-tests): build/test/lint commands, GUI test conventions, docs to keep consistent, git history -> answered
- S5 (gap-fill): does the protocol expose analysis names to clients; does the GUI read config; egui 0.38 ComboBox availability -> answered

## Findings

### The issue itself [scout S1]
- Issue #14 "GUI: \"analyze\" as drop-down button", open, labels `enhancement` + `good first issue`, author ThomasFeher, no comments. Body verbatim: "Analyzation categories are fixed, so they should be set-able via drop-down menu instead of free text field." — https://github.com/ThomasFeher/phin/issues/14
- Related open issues: #15 "GUI: \"import\" as file/directory selector", #16 "GUI: missing categories file" (suggests category suggestions / initial set). — same list

### Terminology: what "analyze" actually takes [scout S3]
- The `analyze` command has **no "category" parameter** — its parameters are `name` (analysis slug) + optional `year`. "Categories" are a separate concept: a user-extensible tree in `categories.csv` consulted by analyses and validated by the `set-category` command. — doc/architecture/core-protocol.md:152: `| analyze | name, optional year | Run one analysis by name and return its table(s). |`
- Analysis slugs ARE hardcoded (exactly 4 built-ins): `pub const BUILTIN_ANALYSES: [&str; 4] = [analyse_categories::NAME, analyse_cashflow::NAME, analyse_stats::NAME_MONTHLY, analyse_stats::NAME_BIGGEST]` — core/src/protocol/analysis_work.rs:129-135; values `categories`, `cashflow`, `monthly-stats`, `biggest-spendings` (pinned at analysis_work.rs:1544); slug consts at analyse_categories.rs:59, analyse_cashflow.rs:53, analyse_stats.rs:69,73.
- The category tree is **data, not code**: architecture.md:319 — "Categories are a user-extensible tree (`food:supermarket`), stored as data in `categories.csv`, never as an enumeration in code." — core/src/domain/category.rs builds `Tree` from `categories.csv` text (`from_csv` @ :170); columns `parent;name`, order preserved — data-files.md:121-131.
- Extra analysis slugs come from plugins configured via `analysis_plugins` key in `<data dir>/phin.toml` — data-files.md:188-190 ("an array of executable path strings"); read by `analysis_plugins_from_config` (core/src/technical/transport_cfg.rs:785-800), called only by core (core/src/technical/analysis_host.rs:69).
- => The issue's "analysis categories are fixed" most plausibly refers to the fixed set of analysis **names** offered in the GUI's free-text `name` field (see open questions: the issue wording is ambiguous vs. the category tree, which is explicitly *not* fixed).

### GUI analyze flow today [scout S2, S4]
- GUI = egui/eframe immediate mode (decision recorded architecture.md:394-398; pinned `egui = "0.38.0"` gui/Cargo.toml:17). Model/view split: `gui/src/model.rs` headless (Inputs→Commands), `gui/src/view.rs` draw-only, `gui/src/main.rs` eframe entry owning one `cli::session::Client`. Frame loop: main.rs:118-130.
- The free-text field: `verb_field(ui, "analyze", &mut inputs.analyze_name, "name", &mut inputs.analyze_requested)` — gui/src/view.rs:37-45; generic builder gui/src/view.rs:84-90 uses `egui::TextEdit::singleline(field)`.
- State: `pub analyze_name: String` gui/src/model.rs:147; `pub analyze_requested: bool` :164.
- Mapping: `if inputs.analyze_requested && inputs.analyze_name.len() > 0 { commands.push(Command::Analyze(inputs.analyze_name.to_string(), None)); }` — gui/src/model.rs:186-188.
- GUI-side validation: none beyond non-empty; string forwarded verbatim. Daemon-side refusal: `run_analyze` core/src/protocol/analysis_work.rs:379,400-404 — unknown name -> `ErrorReason::UnknownCommand`, text `format!("unknown analysis: {name} (built-ins: {known}))` (known = `BUILTIN_ANALYSES.join(", ")` — built-ins only, NOT plugin names). Fires only when nothing (built-in AND plugins) produced a table — core-protocol.md:248-253.
- Wire: `Command::Analyze(String, Option<i64>)` proto/src/command.rs:69; encode :167-173; decode :274-281; capability rows proto/src/commands.rs:840-845; codec round-trips proto/src/codec.rs:761-837.
- Existing choice widgets in the GUI: only a checkbox — gui/src/view.rs:66 `ui.checkbox(&mut inputs.reject_toggle, "reject");`. No `ComboBox` anywhere in the workspace (grep 0 hits). TUI has no selector pattern either.

### Can the GUI learn the candidate names? [scout S5]
- **No protocol command lists analysis names to the UI.** No capabilities/welcome/list-analyses message: command table is nine rows (core-protocol.md:149-156; mirrored proto/src/commands.rs:183-237); handshake is only `hello` with fixed payload `version, nonce, session` (core-protocol.md:107,112-113); event vocabulary `Hello, Progress, Log, Result, Error, Cancelled` (proto/src/event.rs:33-61).
- Names reach a client only as a side effect of an unknown-name error event (core-protocol.md:248-253; analysis_work.rs:400-403) — built-ins only.
- The GUI reads no config: `grep config|toml|analysis_plugins gui/src/` empty; only indirect path is cli/src/session.rs:102 `transport_cfg::idle_timeout_or_default(data_dir)` inside `Client::open`; `_config_issues` discarded there; `config_issue_text` (session.rs:306-328) can mention plugin problems but never returns a name list.
- => A dropdown of names in the GUI has no existing data source; how candidates are sourced (hardcoded mirror of built-ins, new protocol surface, config read, ...) is a planning decision, not an implemented fact.

### egui widget availability [scout S5]
- egui 0.38.0 **has** `ComboBox`: `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/egui-0.38.0/src/containers/combo_box.rs` — `pub struct ComboBox<'a>` :45; `from_id_salt` :100; `selected_text` :148; `show_index` :297-303 (`fn show_index<Text: IntoAtoms<'a>>(self, ui, selected: &mut usize, len, get)`); popup uses `ui.selectable_label` (egui ui.rs:2178). 0.38 has NO `menu_width`/`default_bias`; use `width`/`height`/`popup_style`.

### Constraints the change must respect [scout S2, S4]
- Headless hygiene gate `model_module_does_not_import_eframe` — gui/tests/model_headless.rs:311, greps gui/src/model.rs for forbidden `eframe`, `egui`, `std::fs|io|env|net|process|path` (:330-340): any dropdown candidate state must stay toolkit-free in `model.rs`.
- Tests pin current shape: `dispatch_maps_inputs_to_commands` gui/tests/model_headless.rs:216 pins `Command::Analyze("biggest-spendings".to_string(), None)` (:241); "a clicked button with empty fields runs nothing" (:272-296, `analyze_requested: true, ..Inputs::default()` :281-283); `analyze_tables_captured_as_json` :187 reads doc example `core-event-result-analyze` from core-protocol.md — doc examples are READ BY tests (`doc_example(id)` model_headless.rs:32-74), so changing doc names changes tests.
- GUI tests construct `Inputs {..}` struct literals and call `gui::model::dispatch_requests` — no egui input simulation (model_headless.rs:222-235). GUI has NO lifecycle test (no daemon spawned).
- Docs are source of truth (AGENTS.md): architecture.md:230-232 GUI contains "no financial logic; they only map user actions to commands and events to screen"; keep docs up to date; ask the user if architecture changes are needed.
- Build gate: `cargo test --workspace` ("the gate every change has to pass", README.md:29-37); `cargo build --workspace`; `cargo fmt --all -- --check` must be clean, reformatting in its own commit (AGENTS.md). No Makefile, no CI config, no clippy config.
- Wire vocabulary is data-driven and tested against the doc table (proto/src/commands.rs:651+ reads the doc at test time) — adding any "list analyses" command would require doc + command_rows + tests changes.
- Do not touch `render_event` re-implementation (D4); do not add I/O to gui/src/model.rs; GUI startup flags stay `--data-dir` / `--core-executable` (main.rs:160-176, convention D11).
- Category validation (relevant only if the dropdown were about the category tree): `set-category` refuses unknown tree nodes with `unknown-category` (refine_work.rs:250-258); `category::validate` domain/category.rs:235-264 errors `EmptyPath`, `EmptySegment`, `UnknownCategory(segment, candidates)` with suggestion list (`fallback_names` :113).

### Existing tests touching analyze/categories [scout S3]
- core: `analyze_unknown_name_is_an_error_naming_the_builtins` (analysis_work.rs:1522, pinned text :1544), `analyze_biggest_spendings_returns_the_pinned_table` :1482, `analyze_cashflow_and_the_other_builtins_answer_tables` :1560; category-tree unit tests @ core/src/domain/category.rs (12 named, e.g. `unknown_category_error_lists_candidates`); analysis tests @ core/src/technical/analyse_categories.rs (8 named, e.g. `missing_categories_csv_is_reported_as_a_complaint`); `unknown_category_is_reported_and_nothing_is_written` @ refine_work.rs:1290; `a_correction_through_the_daemon_stores_an_override_and_teaches_a_rule` @ core/tests/set_category_lifecycle.rs:1057.
- cli: `t1_argtable_analyze_with_and_without_year` (cli/src/args.rs:774), `t2_error_exit_of_an_unknown_analysis` (cli/tests/cli_lifecycle.rs:708); CLI never validates the name (`one_positional`, args.rs:168-172).
- plugin: `the_rust_analysis_example_declines_an_unknown_analysis_name` (core/tests/plugin_contract.rs:1245); plugin-protocol.md:159,182-186 for the `analyse` request shape.
- tui: `t5_analyze_result_is_one_entry_with_the_tables_inside_it` (tui/tests/tui_lifecycle.rs:243).
- git log --oneline -- gui/src gui/tests: only 5 commits (skeleton, bin rename, doc fixes, T6 test gate) — very thin history; commit convention states the success check.

## Gaps / UNVERIFIED
- Whether `idle_timeout_or_default` / discarded `_config_issues` (session.rs:102) could surface `analysis_plugins` problems — variant types exist at transport_cfg.rs:274 but nothing is returned to the GUI — would be verified by reading transport_cfg config-issue handling end to end.
- Whether the GUI could learn plugin names without config access: confirmed NO existing protocol surface does (S5), but whether a *future* design should add one is a planning decision, not a fact.
- No exhaustive search for a built-in analysis-name registry beyond `BUILTIN_ANALYSES` was done (S4 flagged this) — would be verified by an exhaustive grep for name registries across core/proto.
- Whether the issue's "Analyzation categories" means analysis *names* (the fixed 4 + plugins) or the category *tree* (user-extensible data) — resolvable only by asking the user / planner; codebase facts above pin both readings.

## Handoff
Status: ready
Next: ./02_plan.md
Open questions for planning:
1. Does "drop-down" list analysis **names** (built-ins + plugin slugs) — the GUI field is `analyze_name` — or does the issue intend something about the category tree? (issue wording vs. codebase terminology, see Terminology section)
2. Where do dropdown candidates come from, given no protocol command lists names: mirror `BUILTIN_ANALYSES` in the GUI, read `phin.toml` (currently GUI has zero config/I/O — hygiene gate forbids I/O in model.rs), or add a protocol surface (requires doc + command_rows + tests changes)?
3. Should the free-text field be replaced outright or kept alongside a dropdown (test `dispatch_maps_inputs_to_commands` and the "empty fields run nothing" rule pin current behavior)?
