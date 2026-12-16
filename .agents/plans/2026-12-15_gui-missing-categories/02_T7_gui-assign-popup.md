---
type: plan-task
title: GUI popup for category assignment (clickable existing / new category)
id: T7
---
Plan: [02_plan.md](./02_plan.md)
# T7 - GUI assignment popup + assign-categories window

**Depends on:** T6 (commands exist), T5 (model layer already filters "none")
**Provisional until:** -
**Size:** ~350 production LOC + ~200 test LOC, 3 files; one UI vertical in egui.
**Why:** D20 — the user asked for the popup: shows the entry, asks for a new category, and offers the existing categories as a clickable list.
**Current state (verified):**
- GUI split: `gui/src/model.rs` headless (`UiModel`, `Inputs`, `dispatch_requests:283-335`, `apply_event:149`, list-analyses payload folding `:204-232`, structured `last_tables` kept at `:186-192`), `gui/src/view.rs` draw-only, `gui/src/main.rs:126-145` (`view::draw` → `dispatch_requests` → run each command → repaint). Gate test `gui/tests/model_headless.rs:412` (model must not import egui/eframe).
- Only popup pattern: `browse_popup` — `egui::Window::new("pick a path").id(...).open(open)` `view.rs:146-221` (local close flag applied after draw). Clickable list pattern: `selectable_value` `view.rs:241-247`.
- `Command::SetCategory(String,String,String)` reason pinned `"user"` (model.rs:43 `REASON_USER`); empty required field ⇒ no command (model.rs:283-335).
- T6 payloads: `list-unclassified` table columns `id,date,amount,currency,description,counterparty`; `list-categories` table `parent,name`; both arrive as `Event::Result` with `tables` JSON (parsed by model for list-analyses precedent).
**Already done / do not redo:** `draw_tables` is read-only display — do NOT turn it into an editable table; reuse `last_tables` machinery to parse `tables` payloads rather than new JSON plumbing.
**Files:**
- Modify: `gui/src/model.rs` (Inputs + AssignState + dispatch + apply_event parsing), `gui/src/view.rs` (new `assign_popup` window), `gui/tests/model_headless.rs` (new tests)
- Read first: `gui/src/model.rs` (Inputs `:80-86`, dispatch `:283-335`, apply `:149-192`), `gui/src/view.rs:146-221,224-252`.

**Interfaces:**
- Produces (model):
  - `pub struct AssignState { pub open: bool, pub entries: Vec<UnclassifiedRow>, pub categories: Vec<CategoryRow>, pub picked: Option<usize> }` with `UnclassifiedRow { id, date, amount: i64, currency, description, counterparty }` and `CategoryRow { parent: String, name: String }` (display path = `parent:name` when parent non-empty).
  - `Inputs` gains: `assign_open: bool` (view button), `assign_pick: Option<usize>` (entry click), `assign_choose: Option<String>` (clicked category path), `assign_new_name: String` (text field), plus a submit marker `assign_new_submit: bool`.
  - `UiModel` gains `pub assign: AssignState`.
- Consumes: `Command::ListUnclassified(None)`, `Command::ListCategories`, `Command::AddCategory(String, Option<String>)`, `Command::SetCategory(String,String,String)` (T6/proto).
- Produces (view): `fn assign_window(...)` — `egui::Window` titled "assign categories" with: entry list (clickable rows), selected-entry detail block, category buttons, `TextEdit::singleline` + button "add category".

**Implementation brief:**
1. `view.rs`: two top-level buttons next to `report`/`list-pending` (`view.rs:56-59` pattern): `assign categories` — sets `inputs.assign_open=true` AND requests refresh (see 2); `Window` drawn when `model.assign.open`: left column clickable entry rows (rendered from `assign.entries`), right column: selected entry fields; below, clickable category paths (`ui.button(path)`); row for new name: text edit + button (empty name ⇒ button disabled — model rule: empty field ⇒ no command).
2. `model.rs`: `dispatch_requests`: when `assign_open` toggles from view: send `ListUnclassified(None)` + `ListCategories` (two commands, main loop runs them in order); clear `assign_open` after. When `assign_pick` set: set `picked`. When `assign_choose = Some(path)`: send `SetCategory(entry_id, path, "user")` then refresh `ListUnclassified(None)`; when `assign_new_submit` with non-empty name: send `AddCategory(name, None)` then `SetCategory(entry_id, name, "user")` then refresh; reset text field.
3. `apply_event` on `Event::Result` whose payload has `tables`: extract table named `unclassified` ⇒ `assign.entries`, table named `categories` ⇒ `assign.categories` (parse via the same JSON shape `analysis_host::json_of_table` produces; money cells are integers). Unknown tables: ignore.
4. On `Event::Error` referencing the add/set: keep window open; error already lands in the events log (existing rendering).
**Pinned decisions:** D20 (popup contents), D33 (Window pattern), D32 (tables payloads), REASON_USER (`"user"`).
**Edge cases / failure modes:** empty unclassified list ⇒ window shows "nothing unclassified" line (header-only table parse = zero rows); a category whose name contains `:`-collision impossible (T6 validation); stale `picked` after refresh (entry vanished) ⇒ `picked=None`; window close (X) sets `assign.open=false` without clearing data; add-category refused (duplicate) ⇒ error log + `set-category` still fires with the duplicate name (valid node) — acceptable, assert in test.
**Tests / acceptance criteria (`gui/tests/model_headless.rs` additions):**
- `assign_button_dispatches_refresh`: click sets dispatch to exactly `[ListUnclassified(None), ListCategories]` and toggle-cleared.
- `result_events_populate_assign_state`: feed two Result events (tables JSON fixtures) ⇒ entries/categories parsed (amount parsed as i64).
- `clicking_category_sends_set_then_refresh`: commands `[SetCategory(id, "leisure:chores", "user"), ListUnclassified(None)]`.
- `new_category_sends_add_then_set_then_refresh`: commands `[AddCategory("chores", None), SetCategory(id,"chores","user"), ListUnclassified(None)]`; empty name ⇒ NO commands at all.
- existing `model_module_does_not_import_eframe` stays green.
**Success check:** `cargo test --workspace` green; `cargo fmt --all -- --check` clean.
**Review focus:** model stays toolkit-free; command ORDER (add before set — set needs the node to exist); refresh after every mutation so the list never shows stale entries; no egui in model.
**Out of scope:** TUI/CLI (T8-T10), classifier config in GUI, editable `draw_tables`.
**References:** `gui/src/model.rs:43,80-86,149-192,204-232,283-335`; `gui/src/view.rs:56-59,146-221,224-252`; `gui/tests/model_headless.rs:412`.
