---
type: plan-overview
title: GUI analyze drop-down listing built-ins + plugin names
---
Task: [00_task.md](./00_task.md)
Research: [01_research.md](./01_research.md)
# Plan
Date: 2026-12-13
Goal: Replace the GUI's free-text analyze field with a drop-down listing every accepted analysis name — built-ins and plugin-declared — sourced truthfully from the daemon.
Plan format: detailed-v2

## At a glance

**User-facing changes**
- In the GUI window (`cargo run -p gui -- --data-dir <dir>`), the `analyze` row becomes a **drop-down** instead of a free-text field. Opening it lists the 4 built-in analyses (`categories`, `cashflow`, `monthly-stats`, `biggest-spendings`) and the names declared by configured analysis plugins, in two clearly marked sections. Selecting an entry + clicking `analyze` runs it, exactly as before.
- Analysis plugins that don't implement the new declaration handshake still work unchanged (older plugins simply never appear in the drop-down). The example Rust plugin declares `expense-count`, so it appears out of the box.
- New daemon wire command `list-analyses` answers with every accepted analysis name; new plugin wire request `analyses` asks a plugin which names it provides. Both are additive: protocol version stays 1, old clients are unaffected.

**Architectural changes**
- `proto`: new `Command::ListAnalyses` variant + appended row in the data-driven command table (position 10, appended last so no existing positions shift) + matching row/example in `doc/architecture/core-protocol.md`.
- plugin protocol (`doc/architecture/plugin-protocol.md` + `core/src/technical/analysis_host.rs`): one new request cmd `analyses` / event `analyses` — capability reporting only; it does **not** change analysis dispatch (decision 22, "no probe step for analysis runs", stays in force).
- `core`: `AnalysisWork` answers `Command::ListAnalyses` with one `result` event whose payload key `analyses` holds `[{"name": ..., "source": "builtin"|"plugin"}, ...]`.
- `gui`: `UiModel` gains a toolkit-free `analyses: Vec<AnalysisChoice>`; `view.rs` draws an `egui::ComboBox` fed by it; `main.rs` sends `list-analyses` once at startup. No new GUI dependency (no config read, no I/O in `model.rs`).
- No breaking changes, no version bumps, no data-file/config/schema changes.

**Estimated size**
- ~520-720 changed LOC incl. tests (~production ~350-500) — medium-high confidence (wire vocabulary is data-driven and test-pinned; most churn is test/table bookkeeping), 14 files, 4 tasks.

**User interactions**
- None - fully unattended (user explicitly declined checkpoints, decision 4). Longest unattended stretch: T1..T4 (~520-720 LOC).

## Risks / UNVERIFIED
- A plugin's declared `analyses` answer is advisory for listing only: a plugin may still decline any name at analyse time (decision 22 unchanged). A stale declaration shows a dead entry in the drop-down — same truthfulness caveat as any listing; no way to verify without running.
- GUI startup does one extra blocking round-trip (`list-analyses` spawns each configured plugin once); many/slow plugins delay window paint by that timeout budget. Accepted (decision 9); what would verify it: wall-clock observation with slow plugins.

## Prerequisites
- None beyond the normal workspace build.

## Context (applies to every task)
- Goal / success shape: issue #14 closed — the GUI analyze field is a drop-down listing built-ins + plugin-declared names; every wire shape lives in the three docs (source of truth) and is test-pinned.
- Non-goals: CLI verb for `list-analyses`; TUI change; changing the unknown-name refusal text (pinned by `analysis_work.rs:1544`); anything about the category tree (`categories.csv`) — issue #14 is about the analyze **name** field; plugin dispatch changes (decision 22); GUI lifecycle test harness.
- Architecture / conventions:
  - GUI = egui/eframe 0.38.0, model/view split, `model.rs` headless hygiene gate (`gui/tests/model_headless.rs:311-347` forbids `eframe/egui/std::fs|io|env|net|process|path` in `gui/src/model.rs`).
  - Core protocol: every command gets exactly one terminal `result`/`error`/`cancelled`; payloads free-form maps (`proto/src/event.rs:47-50`); `list-pending`'s `{"pending":[...]}` payload is the precedent (`doc` example `core-event-result-pending`, core-protocol.md:199).
  - Adding a command = append row at the **end** of `command_rows()` and of the doc table (`proto/src/commands.rs:183-237`; core-protocol.md:145-157) — inserting shifts positions (`proto/src/command.rs:24-29`); no protocol version bump needed (core-protocol.md:131-141).
  - Doc/test coupling: `proto/src/commands.rs:737` (doc table ↔ rows), `:821` (rows count/names pinned), `proto/src/codec.rs:974` (every `test-example` id must decode+round-trip), `core/tests/plugin_protocol_doc.rs:208` (exactly 9 plugin-doc ids), `analysis_host.rs:1396` (pins `plugin-analyse-request` key set).
  - egui 0.38 `ComboBox`: `from_id_salt`, `selected_text`, `show_ui` + `ui.selectable_value(...)` (no `menu_width`/`default_bias` in 0.38).
- Build / test / lint commands: `cargo build --workspace`; **gate: `cargo test --workspace` must be clean**; `cargo fmt --all -- --check` clean, reformatting in its own commit (AGENTS.md).
- Environment facts: gui package is `gui`, bin `phin-gui` (`gui/Cargo.toml:8-11`); run `cargo run -p gui -- --data-dir <dir>`. Crate named `core` (not `phin_core`). GUI deps today: `cli, proto, serde_json, eframe, egui` — add none.
- Global decisions (see Decision log): D-plugin = capability handshake via new `analyses` plugin request (user-chosen option B); new core command `list-analyses` appended last; payload shape `{"analyses":[{"name":...,"source":"builtin"|"plugin"}]}`; GUI lists built-in/plugin sections; free-text replaced outright; no checkpoints.
- Definitions: built-in analysis = names in `BUILTIN_ANALYSES` (`core/src/protocol/analysis_work.rs:129-135`); plugin-declared name = name a plugin reports to the `analyses` request.

## Task index
| id | title | depends on | files | success check | size |
|----|-------|------------|-------|---------------|------|
| T1 | [T1 - proto: list-analyses command](./02_T1_proto-list-analyses.md) | - | proto/src/command.rs, proto/src/commands.rs, proto/src/codec.rs, doc/architecture/core-protocol.md | `cargo test --workspace` green (proto table/round-trip tests updated) | 4 files, ~110-160 LOC |
| T2 | [T2 - plugin `analyses` declaration](./02_T2_plugin-analyses-declaration.md) | - | core/src/technical/analysis_host.rs, doc/architecture/plugin-protocol.md, plugins/analysis-rust/src/main.rs, core/tests/plugin_contract.rs, core/tests/plugin_protocol_doc.rs | `cargo test --workspace` green (host unit + contract tests) | 5 files, ~180-240 LOC |
| T3 | [T3 - core answers list-analyses](./02_T3_core-list-analyses-handler.md) | T1, T2 | core/src/protocol/analysis_work.rs | `cargo test --workspace` green (new handler tests) | 1 file, ~100-140 LOC |
| T4 | [T4 - GUI drop-down](./02_T4_gui-analyze-combobox.md) | T1, T3 | gui/src/model.rs, gui/src/view.rs, gui/src/main.rs, gui/tests/model_headless.rs, doc/architecture/architecture.md | `cargo test --workspace` green + observable drop-down in `cargo run -p gui` | 5 files, ~130-180 LOC |

## Findings log (planning)
- [scout protocol] `Command` enum shape and position-keyed codec; `analyze` at position 3; unknown cmd → `CodecError::UnknownCommand`, daemon stays alive — proto/src/command.rs:62-87,163-216,263-303; proto/src/codec.rs:63
- [scout protocol] command table is data-driven; rows appended at end (`shutdown` :236 last); doc table cross-checked at test time — proto/src/commands.rs:183-237,711,737; core-protocol.md:145-157
- [scout protocol] every command exactly one terminal result/error/cancelled; `Result(String, Map<String,Value>)` free-form payload; `list-pending` payload `{"pending":[...]}` — proto/src/event.rs:3-8,47-50; core/src/protocol/annotation_work.rs:161-236
- [scout protocol] no version gate for commands; `PROTOCOL_VERSION=1` — proto/src/commands.rs:86; core-protocol.md:131-141
- [scout protocol] plugin host: one child per plugin per run, `run_one_plugin` :440, `ask_one` :493, probe refused for analyses :623-625; `AnalysisPlugin {argv,name,timeout_secs}` :102-113; timeouts via `plugin_proc::start` one deadline, default 60 s — core/src/technical/analysis_host.rs, plugin_proc.rs:218,264-268; analysis_host.rs:74-80
- [scout protocol] importer `probe` request/response short-answer pattern exists — core/src/technical/importer_host.rs:390-457,615,684
- [scout protocol] example plugin declines unknown name with bare `end` and answers unknown cmd with `error` keeping stdin loop alive — plugins/analysis-rust/src/main.rs:272-274,350-356,371-426
- [scout gui-client] `session::Client` exposes only `open` + blocking `run(command, on_event)`; GUI already runs commands sequentially per frame and re-opens on Lost — cli/src/session.rs:57-220; gui/src/main.rs:54-130
- [scout gui-client] `Inputs` derives Default; `dispatch_requests(&Inputs)->Vec<Command>` skips empty required fields; `UiModel::apply_event` folds payload keys `affected`/`pending`/`tables` — gui/src/model.rs:49,86-131,142-169,181
- [scout gui-client] doc ids: 20 core-protocol.md test-examples; codec test requires every id decode+round-trip; plugin doc pinned to exactly 9 ids; command rows pinned to nine — proto/src/codec.rs:973-1053; core/tests/plugin_protocol_doc.rs:52-62,208-241; proto/src/commands.rs:821
- [scout gui-client] TUI REPL / GUI multi-command pattern = sequential `client.run` on one connection — tui/src/main.rs:120-150; gui/src/main.rs:119-126
- [scout S3/S5, research] BUILTIN_ANALYSES pub at `core::protocol::analysis_work::BUILTIN_ANALYSES`; gui has no core dep; no protocol surface lists names today — research 01_research.md
- [scout protocol] decision 22 verbatim at analysis_work.rs:333-337; refs at analysis_host.rs:9-14,399-401,1852 — the `analyses` capability request does not alter analysis dispatch

## Decision log (planning)
| # | decision | rationale | decider (agent\|user) | status |
|---|----------|-----------|----------------------|--------|
| 1 | Drop-down lists **all accepted analysis names** (built-ins + plugin-provided), clearly separated | User's verbatim answer to Q1 | user | NEEDS_USER resolved |
| 2 | Replace the free-text field outright with the drop-down | Issue #14 body: "instead of free text field"; user confirmed | user | NEEDS_USER resolved |
| 3 | Option B: plugin capability handshake + core-protocol listing command | User chose B after being told plugin names are undiscoverable today | user | NEEDS_USER resolved |
| 4 | No checkpoints/review barriers | User: "no barrier necessary" | user | NEEDS_USER resolved |
| 5 | Capability mechanism = new plugin-protocol request `analyses` (names reported by the plugin itself), not config-declared names | Config-declared names (`analyses = [...]` in phin.toml) duplicate data and drift from truth; the plugin binary knows its own names; matches importer `probe` precedent; user picked B | agent (user-endorsed) | JUSTIFIED |
| 6 | New core-protocol command named `list-analyses`, zero parameters, appended **last** in doc table + `command_rows()` | Appending avoids shifting existing wire positions (command.rs:24-29 warns); zero params keeps codec minimal; precedents: `list-pending` | agent | JUSTIFIED |
| 7 | Result payload = `{"analyses":[{"name":"<slug>","source":"builtin"\|"plugin"}]}` | One `result` terminal per command (event.rs:3-8); mirrors `list-pending`'s `pending` array precedent; `source` field carries the built-in/plugin distinction the user demanded | agent | JUSTIFIED |
| 8 | `list-analyses` answer dedupes: a name built-in **and** plugin-declared appears once, `source:"builtin"` | The daemon broadcasts every name to every plugin anyway (decision 22); drop-down must show each entry once | agent | JUSTIFIED |
| 9 | GUI fetches the list once at startup via one blocking `run_command(Command::ListAnalyses)` | `Client` has only blocking `run` (session.rs:136); daemon spawn already blocks before window today (main.rs:157); avoids new non-blocking API on `Client` | agent | JUSTIFIED |
| 10 | Decision 22 stays in force: `analyses` declarations are **listing-only**, never used to route dispatch | Re-routing dispatch on declarations would change run semantics and break the decline model; keeps diff minimal | agent | JUSTIFIED |
| 11 | Unknown-name refusal text stays built-ins-only (no plugin names) | Pinned by `analyze_unknown_name_is_an_error_naming_the_builtins` (analysis_work.rs:1522,1544); changing it is scope creep for issue #14 | agent | JUSTIFIED |
| 12 | No skill-harvesting task | The protocol-extension recipe is already captured by the docs-as-tests coupling (codec/commands/plugin_protocol_doc tests); pattern is workspace-specific and one-off per command | agent | JUSTIFIED |

## Coverage check
| requirement / user goal | task(s) | how verified |
|-------------------------|---------|--------------|
| Issue #14: analyze set-able via drop-down instead of free text | T4 | `cargo run -p gui` observable; ComboBox in view.rs; `dispatch_maps_inputs_to_commands` still green |
| "all accepted values" — built-ins listed | T1,T3 | proto table/doc tests; core handler test pins 4 built-ins in payload |
| "plugin-provided ... shall be listed" | T2,T3,T4 | plugin_contract test: example plugin declares `expense-count`; handler payload contains it; GUI fold test |
| "clear what are built-ins and what plugin-provided" | T3,T4 | payload `source` field test; view draws two labeled sections |
| Docs stay source of truth (AGENTS.md) | T1,T2,T4 | doc-parsing tests (`commands.rs:737`, `codec.rs:974`, `plugin_protocol_doc.rs:208`) green with updated docs; architecture.md edited in T4 |
| Headless hygiene gate keeps passing | T4 | `model_module_does_not_import_eframe` green (no I/O added to model.rs) |

## Handoff
Status: ready
Next: ./03_impl.md
