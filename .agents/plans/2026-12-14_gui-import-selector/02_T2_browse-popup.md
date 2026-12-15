---
type: plan-task
title: Browse popup in the import row
id: T2
---
Plan: [02_plan.md](./02_plan.md)
# T2 - Browse popup in the import row (view + Inputs + main)

**Depends on:** T1
**Provisional until:** B1 lands as a review barrier *after* T2; T2 itself is not provisional.
**Size:** 5 files; ~140-220 production LOC + ~20-40 test LOC; one deliverable (the working selector), one headless test cycle + one manual run at B1.
**Why:** This is the issue's deliverable: the user can pick a file or directory without copying a path.

**Current state (verified):**
- T1 produced: `gui/src/browser.rs` with `pub fn list_dir(dir: &str) -> Result<Vec<crate::model::BrowseEntry>, ()>`, `pub fn parent_of(path: &str) -> String`, `pub fn start_dir(import_value: &str, data_dir: &str) -> String`; and `crate::model::BrowseEntry { pub name: String, pub path: String, pub is_dir: bool }` in gui/src/model.rs near `AnalysisChoice` (model.rs:49-56). ~~`mod browser;` is already declared in gui/src/main.rs.~~ **AMENDED (impl):** `pub mod browser;` is declared in `gui/src/lib.rs` (T1 C0); `crate::browser::...` resolves inside the lib crate.
- gui/src/view.rs (189 ln): `pub fn draw(ui: &mut Ui, model: &UiModel, inputs: &mut Inputs)` opens an `egui::CentralPanel` (view.rs:20-21); import row is `verb_field(ui, "import", &mut inputs.import_path, "path", &mut inputs.import_requested)` (view.rs:37-43); `verb_field` (:84-89) = label + `TextEdit::singleline(field).hint_text(hint)` + button assigning `*requested`; `analyze_field` (:100-133) is the precedent for a per-verb private fn replacing a row call.
- gui/src/main.rs:130 calls `view::draw(ui, &self.model, &mut self.inputs);` inside `impl eframe::App for Gui::ui` (:125-140); `Gui` owns `data_dir: std::path::PathBuf` (main.rs:158-163).
- `Inputs` at model.rs:204-239 is `#[derive(Debug, Default)]` with `import_path: String` (:206) and `import_requested: bool` (:223). `dispatch_requests` (model.rs:242-270) rule: `if inputs.import_requested && inputs.import_path.len() > 0 { commands.push(Command::Import(inputs.import_path.to_string())) }` (:244-245).
- Hygiene gate (gui/tests/model_headless.rs:384-414) reads gui/src/model.rs source and forbids substrings `eframe`, `egui`, `std::fs`, `std::io`, `std::env`, `std::net`, `std::process`, `std::path` — the new model.rs code below contains none of them (types are `String`/`bool`/`Vec`).
- Existing tests pin (do not touch): `dispatch_maps_inputs_to_commands` (model_headless.rs:284+) and "empty fields run nothing" (:340-350). UNVERIFIED note: if a test constructs `Inputs { ... }` with exhaustive literals, adding a field breaks compile — the implementer must adapt such literals with `..Default::default()`, but scout's quote shows fields are set on a default Inputs (`Inputs::default()` at main.rs:163); adjust ONLY if the compiler demands it.
- egui 0.38 API verified from vendored sources: `egui::Window::new(title).id(egui::Id::new(...))`, `.open(&mut bool)` exists; `ui.horizontal`, `ui.selectable_value` precedent already in view.rs. (Window `.open` is standard egui; if the signature differs at compile time, adapt — the observable behavior is "X closes the popup".) **AMENDED (impl, T2 dev evidence):** (a) `.open(&'a mut bool)` borrows `browse` across the whole `show`, so in-closure `browse.open = false` does not compile (E0500); sanctioned adaptation: destructure `browse` into disjoint field refs + a local `close` flag applied after `show`. (b) `egui::Id::new` is deprecated in 0.38 (id.rs:101-104) and forwards to `Id::unique`, which uses fixed seeds (id.rs:92) — `Id::unique("phin-import-browse")` is deterministic per frame; use it to avoid the warning. (c) **Fact:** on disk the import row was `verb_field`'s ONLY caller (set-category/confirm rows build inline blocks; verified `grep -n verb_field gui/src/view.rs` 2026-12-14) — "keep verb_field" pins it despite dead_code; T2 dev attached `#[allow(dead_code, reason=...)]`.

**Already done / do not redo:** T1 module; dispatch rule and its tests; `verb_field` stays for the other rows (import row keeps it, extended around it); analyze dropdown (06b13af) — do not restructure it.

**Files:**
- Modify: `gui/src/model.rs` — add `BrowseState` + one `Inputs` field; place `BrowseState` right after `BrowseEntry` (added by T1)
- Modify: `gui/src/view.rs` — import row call (:37-43), new private `import_field`, popup fn
- Modify: `gui/src/main.rs` — the `view::draw(...)` call at :130 gains the `data_dir` argument
- Modify: `gui/tests/model_headless.rs` — one new test (append near the dispatch tests, before the hygiene gate)
- Modify: `doc/architecture/architecture.md` — one sentence in the GUI white-box area (:230-232)
- Read first: `gui/src/view.rs` (full), `gui/src/model.rs` (Inputs + BrowseEntry), `gui/src/browser.rs` (T1 signatures)

**Interfaces:**
- Consumes: `crate::browser::{list_dir, start_dir, parent_of}` (signatures pinned by T1); `crate::model::BrowseEntry`; `Inputs::import_path`, `Inputs::import_requested`.
- Produces:
  - model.rs: `#[derive(Debug, Clone, PartialEq, Default)] pub struct BrowseState { pub open: bool, pub dir: String, pub listed_dir: String, pub listing: Vec<BrowseEntry>, pub listing_error: bool }`
  - model.rs: new field on `Inputs`: `pub import_browse: BrowseState,` (after `import_requested`)
  - view.rs: `pub fn draw(ui: &mut Ui, model: &UiModel, inputs: &mut Inputs, data_dir: &str)` — **signature change**; `private fn import_field(ui: &mut Ui, field: &mut String, browse: &mut BrowseState, requested: &mut bool, data_dir: &str)` and `private fn browse_popup(ui: &mut Ui, field: &mut String, browse: &mut BrowseState)`.

**Implementation brief:**
1. model.rs: add `BrowseState` exactly as pinned (derive Debug + Default; keep the type's own `Clone, PartialEq` only if needed by tests — Default+Debug are required by `Inputs` derive). Add the `import_browse: BrowseState` field to `Inputs` after `import_requested`. NO other model.rs changes; NO dispatch changes. If model.rs source would need the word `browser` in a doc comment, it is fine (gate checks the 8 substrings only).
2. main.rs:130 -> `view::draw(ui, &self.model, &mut self.inputs, self.data_dir.to_str().unwrap_or("."));`.
3. view.rs: replace the import-row `verb_field(...)` call (view.rs:37-43) with `import_field(ui, &mut inputs.import_path, &mut inputs.import_browse, &mut inputs.import_requested, data_dir);`. Keep `verb_field` for other rows.
4. `import_field` body: `ui.horizontal(|ui| { ui.label("import"); ui.add(egui::TextEdit::singleline(field).hint_text("path")); *requested = ui.button("import").clicked(); if ui.button("browse").clicked() { *browse = BrowseState { open: true, dir: crate::browser::start_dir(field.as_str(), data_dir), listed_dir: String::new(), listing: Vec::new(), listing_error: false }; } });` — the listed_dir sentinel `""` forces a refresh on the next popup frame.
5. After `import_field`, still inside the CentralPanel closure, `if inputs.import_browse.open { browse_popup(ui, &mut inputs.import_path, &mut inputs.import_browse); }` — `browse_popup` (private, view.rs):
   - Refresh first: `if browse.listed_dir != browse.dir { let held = crate::browser::list_dir(browse.dir.as_str()); browse.listed_dir = browse.dir.clone(); match held { Ok(entries) => { browse.listing = entries; browse.listing_error = false; } Err(()) => { browse.listing = Vec::new(); browse.listing_error = true; } } }` — fs I/O happens ONLY here (state transition), never unconditionally each frame.
   - `egui::Window::new("pick a path").id(egui::Id::new("phin-import-browse")).open(&mut browse.open).show(ui, |ui| { ... })`.
   - Inside: if `browse.listing_error` -> `ui.label("cannot list this directory")` and return. Else: header row `ui.horizontal`: `let parent = crate::browser::parent_of(browse.dir.as_str()); if parent != browse.dir { if ui.button("..").clicked() { browse.dir = parent; } }` (refresh happens next frame via the listed_dir guard). Then `egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| { for entry in browse.listing.clone().iter() { let label = if entry.is_dir { format!("/ {}", entry.name) } else { entry.name.clone() }; if ui.button(label).clicked() { if entry.is_dir { browse.dir = entry.path.clone(); } else { *field = entry.path.clone(); browse.open = false; } } } });` then `if ui.button("use this directory").clicked() { *field = browse.dir.clone(); browse.open = false; }`.
   - Note the `clone()` on `browse.listing.iter()` pattern to avoid borrow conflict with mutating `browse` inside the loop (matches repo's no-idiom style).
6. Semantics to keep: clicking `import` still assigns `*requested` every frame; empty field + click = no command (dispatch untouched); browser never mutates `import_requested`.
7. gui/tests/model_headless.rs: append `#[test] fn browse_state_still_runs_nothing_when_closed()`: build `let mut inputs = Inputs::default(); inputs.import_browse.open = true; inputs.import_browse.dir = "/tmp".to_string();` with `import_requested` left false -> `assert!(model::dispatch_requests(&inputs).is_empty());`; then `inputs.import_path = "/tmp/statements/x.pdf".to_string(); inputs.import_requested = true;` and assert exactly one `proto::command::Command::Import(p)` with `p == "/tmp/statements/x.pdf"` (match pattern like the existing dispatch tests' style). Also `assert!(!Inputs::default().import_browse.open);` and empty `listing`.
8. architecture.md: extend the GUI white-box paragraph (:230-232) with exactly one sentence, e.g. "The GUI import row offers an egui-drawn file/directory browser that fills the path — no native dialog, no new dependency." Do NOT touch any `doc_example` id'd block (core-command-import etc.) — those are read by tests.
9. `cargo fmt --all` and confirm `cargo fmt --all -- --check` clean.

**Pinned decisions:** 2 (field stays editable), 3 (state on Inputs), 5 (listing rules — via T1), 6 (file click = pick file; dir picked only via `use this directory`), 7 (start dir logic via `start_dir`).

**Edge cases / failure modes:**
- Popup open while `dir` deleted/unreadable -> listing_error row, popup stays (user can `..`).
- Clicking file -> field gets ABSOLUTE path (browser paths are absolute by construction in T1).
- Popup must not leak state into commands: after close, `import_browse.open = false`; `listed_dir`/`listing` harmless.
- Rapid navigation: at most one `list_dir` per dir change per frame (listed_dir guard).
- Window drag/closing: `open(&mut browse.open)` keeps X button authoritative.
- If model_headless dispatch tests use exhaustive `Inputs {..}` literals, compiler will flag — add `..Default::default()`; do not change the pinned assertion values.

**Tests / acceptance criteria:**
- `cargo test --workspace`: all prior tests green; new `browse_state_still_runs_nothing_when_closed` passes with the assertions above.
- `cargo fmt --all -- --check` clean.
- Manual (also B1 script): `cargo run -p gui -- --data-dir /tmp/phin-15-demo` (dir pre-created with a subdir `in/` containing a file `one.txt`): click `browse` -> popup titled "pick a path" lists `/tmp/phin-15-demo` contents with `in/` first; click `in/` -> lists `one.txt`; click `one.txt` -> popup closes, field shows `/tmp/phin-15-demo/in/one.txt`; reopen -> `use this directory` -> field shows `/tmp/phin-15-demo/in`; typed field value `browse` reopens next to typed dir; empty field + click `import` -> no events change (no command).

**Success check:** `cargo test --workspace` + `cargo fmt --all -- --check` green, plus the manual observable above (verified by the user at B1).
**Review focus:** model.rs stays free of the 8 forbidden substrings (no new imports there besides the types); I/O only under the listed_dir guard; dispatch_requests and existing tests untouched; popup closes set `open=false` and never set `requested`; doc example ids unchanged.
**Out of scope:** drag-and-drop, rfd/native dialogs, startup flags, core/proto/cli/tui, Cargo.toml (no new deps), any Inputs field besides `import_browse`.
**References:** gui/src/view.rs:20-43,84-133; gui/src/model.rs:204-270; gui/src/main.rs:125-140,158-163; gui/tests/model_headless.rs:384-414; doc/architecture/architecture.md:230-232; plan commit precedent 06b13af.
