---
type: plan-task
title: TUI category-assignment screen
id: T10
---
Plan: [02_plan.md](./02_plan.md)
# T10 - TUI category-assignment screen

**Depends on:** T6 (commands), T9 (`Mode` + KeyInfo plumbing)
**Provisional until:** -
**Size:** ~350 production LOC + ~150 test LOC, 3 files; a pure state machine + one draw function; reuses everything from T9/T6.
**Why:** D20 — same prompt as GUI/CLI in the real TUI: entry details, selectable existing categories, new-category input.
**Current state (verified):**
- T9 landed: `tui::app::TuiApp { mode: Mode::Prompt | Mode::Assign(AssignScreen) }`, `KeyInfo` keys, `Control`, purity gate `tui/tests/app_purity.rs`; `SessionModel::handle_line` + `CommandRunner` intact.
- T6 payloads: `Event::Result` `tables` with `unclassified` (columns `id,date,amount,currency,description,counterparty`) and `categories` (`parent,name`); `Event::Error` surfaces in the log.
- `cli::render::tables_of:189` decodes result tables into `result::Table`s (tui may reuse; cli is a dep of tui).
- T8 landed the local CLI verb `assign-categories` (args.rs special-case) — in the TUI the same token must be intercepted LOCALLY (like `exit`/`quit` at `tui/src/model.rs:84-89`) BEFORE `parse_verb`, since it is not a wire command.
**Already done / do not redo:** T9 screen plumbing, T6 commands/verbs, table decoding — do not re-issue protocol additions.
**Files:**
- Modify/Create: `tui/src/app.rs` (Add `Mode::Assign(AssignScreen)` + `AssignScreen` state machine + draw), `tui/src/model.rs` (local-command intercept helper `pub fn local_screen_command(words:&[String]) -> Option<ScreenCommand>` returning `ScreenCommand::Assign`), `tui/src/main.rs` (wire the command: fetch tables, build screen), `tui/tests/*` (screen tests)
- Read first: T9's `app.rs`, `tui/src/model.rs:77-106`, `cli/src/render.rs:189-204`.

**Interfaces:**
- Produces (app.rs):
  - `pub struct AssignScreen { pub entries: Vec<UnclassifiedRow>, pub categories: Vec<CategoryRow>, pub entry_idx: usize, pub cat_idx: usize, pub focus: Focus, pub name_input: Option<Vec<char>>, pub busy: bool }`, `pub enum Focus { EntryList, CategoryList, NameInput }`, `UnclassifiedRow { id, date, amount: i64, currency, description, counterparty }`, `CategoryRow { path: String }` (= `parent:name` when parent non-empty else name).
  - `AssignScreen::handle(&mut self, key: KeyInfo) -> Vec<ScreenAction>` — pure; `pub enum ScreenAction { SetCategory { entry_id: String, category: String }, AddCategoryNew { entry_id: String, name: String }, Refresh }`.
  - draw: three regions — entry list (selected highlighted), selected entry detail block, category list + optional name-input row; status line shows key hints.
- Consumes (main): runner fetch via `Command::ListUnclassified(None)`/`ListCategories` (collect payload through the `on_event` callback: decode `tables` with `cli::render::tables_of`), and `Command::SetCategory(id, path, "user")` / `Command::AddCategory(name, None)` sent when `ScreenAction`s arrive; after every mutation: re-fetch (`Refresh`).
- Key map (documented in the status line): Up/Down move within the focused list; Tab switches focus; Enter in EntryList → focus CategoryList; Enter in CategoryList → `SetCategory` + Refresh + keep entry_idx at the next entry; `n` in CategoryList/EntryList → open `name_input`; Enter in NameInput → `AddCategory`+`SetCategory` (order pinned) + Refresh; Esc in NameInput → close input; Esc elsewhere → back to `Mode::Prompt`; `q`/Esc at top → Prompt (never shutdown).
- Empty entry list ⇒ draw "nothing unclassified" and Enter/Esc → Prompt.
**Pinned decisions:** D20, T8/T6 ordering rule (AddCategory before SetCategory), REASON_USER `"user"`.
**Edge cases / failure modes:** `Event::Error` from set/add (e.g. duplicate name) ⇒ action still chained per T7/T8 convention (add refused → set still attempted: valid node); entry vanishes after Refresh (entry_idx clamped to next in range, pick clamps to 0 if empty); re-entry into Assign without re-fetch shows stale list — always fetch on OPEN; EOF/crash paths of T9 untouched.
**Tests / acceptance criteria (`tui/tests`):**
- `assign_screen_state_machine`: scripted KeyInfo sequence ⇒ expected `ScreenAction` order, e.g. `[SetCategory{...,"leisure:chores"}]` after Tab+Down+Enter; `[AddCategoryNew{..., "groceries"}, ...]` after `n`+typing+Enter; Refresh emitted after each mutation; Esc returns Prompt.
- `main_open_assign`: local token `assign-categories` intercepted (assert `local_screen_command(["assign-categories"]) == Some(Assign)` and that `parse_verb` is never called with it); fake `CommandRunner` returning fixture `Result` events with the two tables ⇒ screen populated (rows parsed, `parent`-empty categories show bare name).
- existing tui_lifecycle + `app_purity` stay green (assert Assign draw fn lives in the pure module).
**Success check:** `cargo test --workspace` green; `cargo fmt --all -- --check` clean.
**Review focus:** purity (no crossterm/IO in app.rs), add-before-set ordering, clamped indices, stale-refresh behavior, no wire additions.
**Out of scope:** scrolling with PageUp inside panes (T9-level), mouse, classifier visibility in TUI (the model layer is invisible by design).
**References:** T9 brief (KeyInfo/Mode), T6 payload shapes, `cli/src/render.rs:189-204`, `tui/src/model.rs:84-106`.
