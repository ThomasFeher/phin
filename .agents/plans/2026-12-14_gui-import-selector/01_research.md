---
type: research
title: GUI import file/directory selector (issue #15) — research
---
Task: [00_task.md](./00_task.md)

# Research

## Questions asked
- S1: Where is the GUI import path input field, what widget is it, how does the path flow GUI → backend, and what path validation exists today? -> answered
- S2: Do any file/directory picker, browse button, native dialog, or drag-and-drop handlers exist in the repo; what picker-capable APIs does the pinned egui/eframe 0.38 stack offer; what are the GUI component conventions? -> answered
- S3: What do the architecture/protocol docs require around import and the GUI layer; what are the build/test commands and GUI test coverage; what pattern did the recent analyze-dropdown change use; what pitfalls apply? -> answered

## Findings

### GUI implementation and path flow (scout S1)
- GUI technology: `eframe = "0.38.0"`, `egui = "0.38.0"` — gui/Cargo.toml:16-18; lock-confirmed 0.38.0 — Cargo.lock:870-871, 907-908. No package.json. Toolkit decision recorded in comment "GUI toolkit: egui" — gui/src/main.rs:3; `eframe::run_native("phin", ...)` — gui/src/main.rs:172-176; `impl eframe::App for Gui` — gui/src/main.rs:124.
- Import row is drawn in the single CentralPanel, no separate dialog: `verb_field(ui, "import", &mut inputs.import_path, "path", &mut inputs.import_requested)` — gui/src/view.rs:33-44 (inside `egui::CentralPanel::default().show`, view.rs:20-21); helper `fn verb_field(...)` — gui/src/view.rs:84-92.
- Exact widgets: `ui.add(egui::TextEdit::singleline(field).hint_text(hint))` — gui/src/view.rs:87; button `*requested = ui.button(label).clicked()` — gui/src/view.rs:89. Field state: `Inputs::import_path: String` — gui/src/model.rs:206; `Inputs::import_requested: bool` — gui/src/model.rs:223.
- Path flow: view.rs writes `Inputs` each frame -> `model::dispatch_requests(&self.inputs)` — gui/src/main.rs:131; rule `if inputs.import_requested && inputs.import_path.len() > 0 { commands.push(Command::Import(inputs.import_path.to_string())) }` — gui/src/model.rs:244-245 -> `Gui::run_command(command)` — gui/src/main.rs:80, calls `client.run(command, ...)` — gui/src/main.rs:97-99 -> `cli::session::Client` — cli/src/session.rs:57, `open(data_dir, core_executable)` — cli/src/session.rs:101, `run(&mut self, command, on_event) -> Outcome` — cli/src/session.rs:136, encodes `Message::Inbound(command)` — cli/src/session.rs:143-155 -> TCP 127.0.0.1 line-framed — core/src/technical/transport.rs:32, 46-48 -> wire type `Command::Import(String)` — proto/src/command.rs:63, serialize — proto/src/command.rs:163-165, deserialize — proto/src/command.rs:275-277 -> daemon chain `RefineWork → AnnotationWork → AnalysisWork → ImportWork` — core/src/protocol/analysis_work.rs:14-15, 202, 217; `ImportWork::do_command` matches `Command::Import(path)` — core/src/protocol/import_work.rs:164-165 -> `run_import` — core/src/protocol/import_work.rs:440.
- GUI-side validation: only non-empty check `inputs.import_path.len() > 0` — gui/src/model.rs:244; empty field + click = no command (comment gui/src/model.rs:233-236). No existence check, no `~` expansion, no type check in gui/.
- Daemon-side validation: `enumerate_items(Path::new(given))` — core/src/protocol/import_work.rs:583; `std::fs::metadata` must succeed (:584-588); missing path -> `error` event, `ErrorReason::Io`, text `no such path: {given}` — :455-478. Path may be a single file (`!given.is_dir()` -> one item, :591-593) or a directory (recursive walk, sorted by path string, :594-615); module docs :17-20. Errors surface in the GUI log via `cli::render::render_event` — gui/src/model.rs:110.

### Picker inventory and available APIs (scout S2)
- NO file/directory picker, folder-browse button, native dialog, or drag-and-drop handling exists anywhere in `gui/`, `cli/`, `tui/` (searched for picker/folder/browse/dialog/drag/drop; all "drop" hits are "drop-down" comments, e.g. gui/src/view.rs:92, gui/src/main.rs:69). No `dropped_files`, `dnd_*`, or `DroppedFile` usage in any crate source.
- Pinned stack (egui/eframe 0.38.0, winit 0.30.13 — Cargo.lock:870-871, 907-908, 4274-4275) has NO built-in file/folder dialog: grep found no `file_dialog`/`FileDialog` in egui-0.38.0 `src/lib.rs` / `src/widgets/mod.rs` or eframe-0.38.0 `src/`.
- OS drag-and-drop input IS plumbed: `egui::RawInput::dropped_files: Vec<DroppedFileHandle>` — egui-0.38.0/src/data/input/raw_input.rs:81; `DroppedFile` trait with `bytes()`/`bytes_async()` — egui-0.38.0/src/data/input/dropped_file.rs:11, :49; fed by egui-winit-0.38.0/src/lib.rs:540; read via `InputState::raw` — egui-0.38.0/src/input_state/mod.rs:216; `ViewportBuilder::with_drag_and_drop` forwarded to winit — egui-winit-0.38.0/src/lib.rs:2464-2465.
- In-app DnD widgets exist: `Ui::dnd_drag_source` — egui-0.38.0/src/ui.rs:2904; `Ui::dnd_drop_zone` — ui.rs:2963; `DragAndDrop` plugin — egui-0.38.0/src/drag_and_drop.rs.
- No `rfd` or `egui_file` in Cargo.lock or local registry cache; whether they are fetchable is UNVERIFIED (scout hit a crates.io 403). egui's demo file-dialog lives in `egui_demo_lib`, NOT a dependency — its source was not examined (UNVERIFIED).
- All existing GUI surface: one window, one `view::draw` entry — gui/src/view.rs:19-20; status/pending/affected labels :22-32; analyze tables via `draw_tables` :134-160 with `ScrollArea::vertical().max_height(320)` for events :71-78; import row :37-44; analyze row `egui::ComboBox::from_id_salt("analyze-name")` :100-129 (the only overlay widget); report + list-pending buttons :48-51; set-category row (2x `TextEdit::singleline`) :52-59; confirm-annotation row (2 text fields + `ui.checkbox`) :60-67. No other windows, dialogs, popups, or modes.
- Component convention: no `components/` or widget-module directory; a reusable component is exactly a small private fn in view.rs with the `verb_field` shape (`(&mut Ui, state..., &mut bool requested)`, button sets `Inputs::*_requested` each frame — view.rs:88, :128) + a matching field pair (value + requested) in `Inputs` + a clause in `dispatch_requests`. `dispatch_requests` (gui/src/model.rs:242) is the ONLY reader of `Inputs`.
- Model/view split enforced: `model.rs` imports NO eframe/egui and does no I/O — enforced by source-grep test `model_module_does_not_import_eframe` — gui/tests/model_headless.rs:384-401 (substring check of gui/src/model.rs source text; gate also forbids `std::fs`, `std::io`, `std::env`, `std::net`, `std::process`, `std::path` — :384-415 per S3).
- Other constraints: one session per process (`Gui::client` — gui/src/main.rs:33-45); `run_command` re-opens on `Lost` — main.rs:83-122; close does not send `shutdown` — main.rs:180-183; startup flags hand-rolled per D11 — main.rs:196-236 (do not extend with new CLI-style flags).

### Architecture and protocol doc requirements (scout S3)
- doc/architecture/architecture.md "White Box User Interface" :230-232: "Three sibling black boxes ... **GUI** (windowed UI, toolkit: `egui`). They contain no financial logic; they only map user actions to commands and events to screen."
- architecture.md "Runtime View / Import of a bank statement" :236-243: UI sends `{"cmd":"import","path":"statement.pdf"}`; core emits progress events the UI renders.
- architecture.md "Architecture Decisions / GUI toolkit: egui" :394-398: "pure Rust, no system toolchain fight ... the GUI does not look native on any desktop." Risks :444: "GUI is a separate process, so it can be replaced later without touching the core."
- architecture.md constraints :36-37, :43: "Local only"; "Two processes... user interface is a separate process"; "Linux is the main target... no Linux-only API may be used in the core."
- doc/architecture/core-protocol.md "Commands" :143-150: row `| import | path | Import one file **or a directory of files** (bank statement PDF, mbox) via the importers. |` — directory input already documented. Import example (:173-179, test-example id `core-command-import`) and result example id `core-event-result-import` (:186-188); progress example carries `"file":"bank_a.pdf"` (:219). Doc examples are READ BY TESTS (`doc_example(id)` — gui/tests/model_headless.rs:32-74), so doc edits change test expectations.
- doc/architecture/plugin-protocol.md "`probe` (importer)" :63-77 and "`extract` (importer)" :91-105: file path flows core->plugin only; GUI never touches it.
- AGENTS.md: architecture.md is source of truth, keep up to date, "if changes are necessary ask the user"; rustfmt default edition 2024, `cargo fmt --all -- --check` must be clean, reformatting in its own commit.

### Tests, commands, and prior-pattern (scout S3)
- Gate: `cargo test --workspace` (README.md:29-37); `cargo build --workspace`; GUI run: `cargo run -p gui -- --data-dir <dir>`; bin `phin-gui` — gui/Cargo.toml:9-12; startup flags only `--data-dir=` / `--core-executable=` — gui/src/main.rs:19, startup() :206-240. No Makefile/CI.
- GUI tests: gui/tests/model_headless.rs ONLY (7 tests: `events_render_into_log` :103, `pending_list_extracted_from_result_payload` :138, `affected_extracted_from_set_category_result` :172, `analyze_tables_captured_as_json` :188, `list_analyses_result_folds_into_choices` :218, `dispatch_maps_inputs_to_commands` :284, hygiene gate :384) + compile-only `gui_package_compiles` — gui/src/main.rs:256-260. NO GUI lifecycle/e2e test, no daemon spawn, no egui input simulation.
- Import test coverage: dispatch test pins `import_requested: true, import_path: "/data/statements/2024/bank_a.pdf"` -> `Command::Import(...)` — gui/tests/model_headless.rs:289-290, 306, 344; "empty fields run nothing" — :343-346 / :340-350; import result rendering — :112, 128-130, 166.
- Daemon-side directory-import support is already done (do-not-redo): `an_empty_directory_import_ends_with_the_three_zero_counters_and_no_error` — core/src/protocol/import_work.rs:1814; core/tests/import_lifecycle.rs header :13-15: "user decision G2 lets `import` take a DIRECTORY". No proto/core change needed for a path that is a directory.
- Prior GUI-change pattern (.agents/plans/2026-12-13_gui-analyze-dropdown/, commit 06b13af "T4: GUI analyze field becomes a drop-down..."): touched gui/src/model.rs (+63, toolkit-free state + fold), gui/src/view.rs (+46, ComboBox replaces `verb_field` for analyze ONLY), gui/src/main.rs (+15, one blocking startup fetch), gui/tests/model_headless.rs (+67, one new test; existing Inputs/dispatch tests untouched), doc/architecture/architecture.md (+1 sentence). Planning decisions then: free-text replaced OUTRIGHT; "no new GUI dependency (no config read, no I/O in `model.rs`)"; candidates from a truthful source, not a hardcoded mirror. Success check was `cargo test --workspace` + manual observable check left to the user.
- Commit style: "Tn: <what>" body with "Success check:" line.

### Pitfalls (scouts S1-S3)
- Hygiene gate (gui/tests/model_headless.rs:384-415) forbids `eframe`, `egui`, `std::fs|path|env|io|net|process` substrings in gui/src/model.rs: any filesystem browsing/dialog code must live in view.rs/main.rs; only the chosen path string crosses into `Inputs`. A headless fs-listing would need a new testable module outside the gate's checked file.
- egui/eframe 0.38 has no native file/folder dialog; egui's own comment names `rfd` as the intended pattern (~/.cargo/registry/src/.../egui-0.38.0/src/input_state/mod.rs:444). `rfd` is not in Cargo.lock; adding it would be a new GUI dependency (the analyze plan pinned "add none") and pulls Linux portal/GTK machinery — availability UNVERIFIED.
- egui-drawn in-app listing (view.rs reading std::fs) is the in-repo-consistent alternative; I/O still cannot go in model.rs; immediate-mode per-frame work must be cheap/non-blocking (blocking a dialog inside the `ui()` closure would stall repaints — scout marked UNVERIFIED).
- Dispatch rule pinned by tests: clicked button + empty path -> NO command (model_headless.rs:340-350); a selector must keep (or deliberately re-pin) this.
- GUI has no lifecycle test and never spawns a daemon in tests: selector behavior is only verifiable manually via `cargo run -p gui` (T4 precedent).
- The import path is consumed by the DAEMON process (separate process, architecture.md:36-37): a GUI-side dialog picks a path on the same machine (Local only), but relative-path resolution semantics against the daemon's data dir are not documented as GUI-visible behavior — UNVERIFIED.
- Analyze name already moved from free text to `egui::ComboBox` — gui/src/view.rs:100-133: the precedent pattern for replacing a text field.

## Gaps / UNVERIFIED
- Whether `rfd` (or `egui_file`) can be fetched for this workspace — crates.io returned 403 in the scout environment; would be verified by an online `cargo add rfd -p gui` check or network fetch of crates.io.
- `egui_demo_lib`'s file-dialog example behavior — would be verified by fetching/reading the egui_demo_lib source (not a dependency, not examined locally).
- Whether a blocking native dialog inside eframe's `ui()` callback stalls repaints in practice — would be verified by an experiment (`cargo run -p gui` with a blocking dialog call) or rfd's upstream docs.
- Relative-path resolution semantics of `Command::Import` against the daemon's working directory — core-protocol.md does not document GUI-visible behavior; would be verified by an experiment against a running daemon or by reading `run_import`/daemon spawn code for cwd semantics.
- Upstream egui 0.38 docs on dropped-file retrieval guarantees across platforms — only local registry sources were cited; would be verified by fetching egui-rs.dev docs.

## Handoff
Status: ready
Next: ./02_plan.md
Open questions for planning: none
