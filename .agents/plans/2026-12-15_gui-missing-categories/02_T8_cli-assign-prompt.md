---
type: plan-task
title: CLI assign-categories interactive prompt
id: T8
---
Plan: [02_plan.md](./02_plan.md)
# T8 - CLI assign-categories interactive prompt

**Depends on:** T6 (verbs `list-unclassified`/`list-categories`/`add-category` + commands exist)
**Provisional until:** -
**Size:** ~300 production LOC + ~150 test LOC, 3 files; one new CLI module + one verb.
**Why:** D20 — "CLI could make a similar prompt as the GUI": iterate unclassified entries, pick an existing category by number, or invent a new one.
**Current state (verified):**
- `cli/src/args.rs` owns the verb table (`parse_verb:156-214`, `usage_text:295-328`); the usage test pins the exact verb list (`t1_usage_text_names_every_verb_and_flag` — T6 extended it to 10 verbs; this task adds the 11th).
- `cli/src/session.rs`: `Client::open:101`, `Client::run:136` (callback per event, blocking until terminal), `Outcome:65-80`; `cli/src/render.rs:54,134,189` renders events/tables (markdown via `core::technical::render::markdown`).
- CLI has zero stdin-reading code today (verified: `cli/src/main.rs` imports `std::io::Write` only); no TTY gate anywhere.
- T6 result payloads: `tables` inside `Event::Result` with `unclassified` and `categories` tables; `add-category` payload `{"category": path}`; `set-category` payload `{"affected": n}`.
**Already done / do not redo:** daemon session plumbing, render helpers, T6 commands. Do not add a wire command for the prompt (prompting is a client-side loop over plain commands).
**Planning facts corrected during implementation (C5, see 03_impl.md):** (a) the verb marker cannot live inside `parse_verb` — `tui/src/model.rs` consumes `Ok(Command)` from it; the marker lives on `Invocation::verb` split in `parse_invocation` (parse_verb still answers UnknownVerb, pinned by a test); (b) the lifecycle brief's "2 imported transactions" contradicts its own three named transactions + `assigned 2`: implemented 3 rows (skip, pick, new); (c) `cli::render::tables_of` was private and was made `pub` (minimal, behavior unchanged); (d) the test store is SEEDED transactions (unique descriptions prevent rule-learning interference), not imported.
**Files:**
- Create: `cli/src/assign.rs` (module `pub mod assign;` in cli/src/main.rs or lib wiring — follow current cli module structure)
- Modify: `cli/src/args.rs` (verb `assign-categories` + usage line), `cli/src/main.rs` (dispatch before generic send), `cli/tests/*` (new lifecycle test + update usage test to 11 verbs)
- Read first: `cli/src/main.rs` (full flow), `cli/src/session.rs:57-215`, `cli/src/args.rs:156-328`.

**Interfaces:**
- Consumes: `Command::ListUnclassified(Option<i64>)` (pass `None`), `Command::ListCategories`, `Command::AddCategory(String, Option<String>)`, `Command::SetCategory(String,String,String)` with reason `"user"`.
- Produces: `pub fn assign_interactive(client: &mut Client, out: &mut impl Write) -> Result<AssignSummary, String>` in `cli::assign` — `AssignSummary { assigned: usize, skipped: usize, total: usize }`; `pub fn parse_assignment_answer(answer: &str, category_count: usize) -> ParsedAnswer` (pure; for tests; `Pick(usize)` = 1-based index into the printed category list): variants `Pick(usize)`, `New(String)`, `Skip`, `Quit`, `Invalid`.
- CLI verb surface: `assign-categories` (no arguments) — special-cased in `cli/src/main.rs` BEFORE the generic command send (it is NOT a protocol command; do not add a wire row for it).

**Implementation brief:**
1. `args.rs`: verb arm `assign-categories` — return a marker that main special-cases (do NOT invent a `Command` variant); `usage_text`: add one line `assign-categories  ask for a category for each unclassified transaction (interactive)`.
2. main flow: open session (existing `Client::open`), call `assign::assign_interactive`; print the summary; exit code 0 unless the two refresh commands failed (then print error, exit 1 — same convention as other verbs' error path).
3. `assign_interactive`:
   a. `client.run(ListUnclassified(None))` collecting the `unclassified` table rows (reuse decode via `cli::render::tables_of:189` — it already decodes `tables` into `result::Table`s); empty ⇒ print `nothing unclassified; nothing to do` and return summary 0/0.
   b. `client.run(ListCategories)` collecting `parent`/`name` rows into `CategoryRow { path }` (join `parent:name` when parent non-empty).
   c. Per entry: print date/amount/currency/description/counterparty/id; print numbered existing categories (1-based), plus lines `n <name>  new category`, `s  skip`, `q  quit`; read one stdin line (`std::io::stdin().lock().lines()` consumed one line at a time — do NOT buffer across entries).
   d. `Pick(i)` ⇒ `SetCategory(id, path, "user")`; `New(name)` ⇒ `AddCategory(name, None)` then `SetCategory(id, name, "user")` (order pinned; on `AddCategory` error print the error line but STILL try `SetCategory` — covers the duplicate-skip case per T7 edge); `Skip` ⇒ count skip, continue; `Quit` ⇒ break; `Invalid` ⇒ print `unrecognized answer, try again` and re-prompt the SAME entry.
   e. Errors from commands: print `error: {text}` and continue with the entry (never abort the loop).
4. Prompt to stdout only; no ANSI/TTY detection needed (piped stdin works — scripted tests feed answers).
**Pinned decisions:** D20 (prompt parity with GUI), REASON_USER, T6 ordering rule (add before set).
**Edge cases / failure modes:** EOF mid-loop (stdin ends) ⇒ treat as quit; `q` lowercase only (accept both cases? accept trimmed case-insensitive — assert test); category removed concurrently ⇒ `SetCategory` error logged, entry kept as skipped; huge tables — no limit; year filter not exposed (None pinned).
**Tests / acceptance criteria:**
- pure `parse_assignment_answer` unit test: `s`/empty ⇒ Skip, `q`/`Q` ⇒ Quit, `1`/`7` ⇒ Pick, `n groceries` ⇒ New, `n` (bare) ⇒ Invalid, `0` ⇒ Invalid, `42` (out of range) ⇒ Invalid.
- new `cli/tests/assign_lifecycle.rs` (daemon-fixture pattern of `cli/tests/cli_lifecycle.rs`): scratch store with 2 imported transactions, no classifier; scripted stdin `["s", "1", "n groceries", "q"]`-style per the two entries; assertions: transaction 1 untouched, transaction 2 overridden to an existing seeded category, transaction 3 overridden to `groceries`, and `categories.csv` contains `;groceries` appended; final summary line contains `assigned 2`.
- usage test now names 11 verbs.
**Success check:** `cargo test --workspace` green; `cargo fmt --all -- --check` clean.
**Review focus:** read-line-per-entry (no shared buffer), command order add→set, error-continue not abort, EOF handling, no wire additions.
**Out of scope:** year argument, TUI (T9/T10), config.
**References:** `session.rs:57-215`; `render.rs:134-204`; `args.rs:156-328`; `cli/tests/cli_lifecycle.rs` fixtures; T6 brief for payloads.
