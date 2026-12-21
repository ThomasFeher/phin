---
type: plan-task
title: Wire commands list-categories, list-unclassified, add-category
id: T6
---
Plan: [02_plan.md](./02_plan.md)
# T6 - list-categories / list-unclassified / add-category commands

**Depends on:** T1 (core-protocol.md wording goes here), T2 (seeded tree), T5 (classifier-aware view)
**Provisional until:** -
**Size:** ~400 production LOC + ~250 test LOC, 7 files — one vertical protocol slice; each UI task (T7-T10) consumes these three commands, so they ship together.
**Why:** D19/D20/D32 — the prompt flow needs (a) the existing categories, (b) the "none" entries, (c) a way to append a new category. This is the shared spine for GUI/CLI/TUI.
**Current state (verified):**
- Append-only row rule `proto/src/commands.rs:173-181,236-238` (last row `list-analyses` position 9); typed mapping by position `proto/src/command.rs:158-240,262-331`; doc-parity test `proto/src/commands.rs:740-791` reads `core-protocol.md:147-161`; row helper `row(...)`/`parameter(...)` `:245`.
- `AnalysisWork::do_command:233-249` (arms Analyze/ListAnalyses/Report + fallback); `run_list_analyses:490-550` = template for a payload-only command (no progress, `writer::start/succeed`, `payload.insert`); `tables_of:1033` → `analysis_host::json_of_table:256` (keys name/columns/column_types/rows; types date/text/money/count).
- `RefineWork::do_command:161-166` (only SetCategory; fallback chain); categories codecs `store_sidefiles::Category:466`, `read_categories:488`, `append_category:542` (skips exact-duplicate row) — this task creates the FIRST production writers.
- CLI verbs `cli/src/args.rs:156-214`, usage text `:295-328`; the usage test pins the 7-verb list (`t1_usage_text_names_every_verb_and_flag`); `set-category` reason pinned `"user"` `:69`.
- T5 produces: `view::read_view_with(dir, Option<&dyn CategoryScorer>, threshold)`, `AnalysisWork::classifier_for()`.
**Planning facts corrected during implementation (C4, see 03_impl.md):** (a) step 2 vs step 6 contradiction resolved per step 2: bare name `unknown` => `invalid-parameter` (reserved name), `unknown-category` reserved for invalid parent path; (b) clash check skips ONLY the identical same-parent row (idempotent Skipped-success), same-name-different-parent refused (BuildError::DuplicateName downstream); (c) CLI `list-unclassified` year is a `--year=YEAR` flag (repo convention), not the brief's positional shorthand; `year` echoed into payload only when given (analyze/report precedent).
**Already done / do not redo:** `set-category` (existing, reuse), `unknown_category_paths` (rules-naming warning, unrelated), list-analyses template.
**Files:**
- Modify: `proto/src/command.rs`, `proto/src/commands.rs`, `doc/architecture/core-protocol.md` (commands table + per-command codes section `:313-326`), `core/src/protocol/analysis_work.rs`, `core/src/protocol/refine_work.rs`, `cli/src/args.rs`, `cli/tests/*` (usage test)
- Create: `core/tests/category_commands_lifecycle.rs`
- Read first: `proto/src/commands.rs:159-245`, `proto/src/command.rs:58-331`, `analysis_work.rs:490-550`, `refine_work.rs:119-290`.

**Interfaces:**
- Produces (proto):
  - `Command::ListCategories` (no params), `Command::ListUnclassified(Option<i64>)` (param `year`, optional), `Command::AddCategory(String, Option<String>)` (params `name` required, `parent` optional) — appended as rows 10, 11, 12 (in that order) in `command_rows()` and to `core-protocol.md` table `:147-161`; doc parity test then passes without edit.
- Produces (core, in `analysis_work.rs`):
  - `fn run_list_categories(...)` — payload key `tables` = one table `categories`, columns `parent`,`name` (both `text`), rows in **file order** (use `store_sidefiles::read_categories` on the raw file, not the Tree).
  - `fn run_list_unclassified(year: Option<i64>, ...)` — payload `tables` = one table `unclassified`, columns `id` (text), `date` (date), `amount` (money), `currency` (text), `description` (text), `counterparty` (text); rows = entries whose classification resolved to `unknown` AFTER the model layer (i.e. `view::read_view_with(..., classifier_for(), threshold)` then `Classification::Unknown` rows), sorted by date then id; `year` filter reuses `analyse_categories::belongs_to_year:136`.
  - Both follow `run_list_analyses` event shape (`writer::start`, no progress, `succeed(&payload)`).
- Produces (core, in `refine_work.rs`): `fn run_add_category(name: &str, parent: Option<&str>, ...)` — validates then appends via `read_categories`+`append_category`+`fs_atomic::write_atomic`; result payload `{"category": "<path>"}` where path = `parent:name` when parent given, else `name`; one WARN log on append skipped (duplicate).
- Consumes (cli): verbs `add-category <name> [parent]`, `list-categories`, `list-unclassified [year]` added to `parse_verb` + `usage_text` (3 new verbs ⇒ usage test now lists 10).

**Implementation brief:**
1. proto: append the three `row(...)`s at the END of `command_rows()` (position 10-12), then the typed `Command` variants + `command_parameters` position arms + `command_fields`/`command_from_fields` per the `list-analyses` template; append the three rows to `core-protocol.md` "All known commands" table (exact parameter names/order/optional flags).
2. `add-category` validation (in refine_work, message style like `:255`):
   - empty name, name containing `;` or `:`, or name == `unknown` ⇒ refusal `invalid-parameter` with text naming the offending part;
   - `parent` given and not a valid tree path ⇒ refusal `unknown-category` (reuse candidates list from `category::validate:241`);
   - name already present anywhere in the tree ⇒ refusal `invalid-parameter` ("category [name] already exists");
   - success: `append_category(text, &Category{parent,parent-name or empty,name})` → `Appended` write_atomic; `Skipped` (exact row) → still succeed with one WARN.
3. `run_list_categories` / `run_list_unclassified` in AnalysisWork arms BEFORE the fallback arm (match order like Analyze); empty table allowed (header-only, same as analyze renders); unknown analysis names unaffected.
4. `cli/src/args.rs`: three verb arms; `add-category` positional: `words[1]` name, `words[2]` optional parent, missing name ⇒ `UsageError`; update `usage_text`; update the pinned usage test verb list.
5. core-protocol.md: add per-command codes under the existing per-command error-code section: `add-category` can produce `unknown-category`, `invalid-parameter`, `io`.
6. New lifecycle test `core/tests/category_commands_lifecycle.rs` (daemon fixture pattern of `core/tests/set_category_lifecycle.rs`): scenario in a fresh scratch dir — startup seeds the starter tree (T2); `list-categories` → starter rows in file order; `list-unclassified` (no classifier configured) → all imported rows; `add-category chores leisure` → categories.csv gains `leisure;chores` byte-appended, previous bytes untouched; `add-category chores leisure` again → Skipped + warn, still success; `add-category unknown ...` → `unknown-category`; `add-category x:y ...` → `invalid-parameter`; `set-category <id> leisure:chores` (validates against the NEW node — proves tree reload path); `list-unclassified` → that row gone.
**Pinned decisions:** D32 (tables payloads, appended positions), D30, D19, D28.
**Edge cases / failure modes:** `list-unclassified` with a configured classifier excludes model-classified rows — test without classifier (fast) and note T5/T7 integration; year filter with no matching rows → empty table, succeed (NOT an error); `add-category` parent path with colon chain (`a:b`) validated through `category::validate` (colon split); name uniqueness is tree-wide (DuplicateName domain rule).
**Tests / acceptance criteria:** the lifecycle test above (assert exact payload keys `tables[0].columns`, appended row `ends_with("leisure;chores\n")`); proto parity test `proto/src/commands.rs:740` green (doc rows); `t1_usage_text_names_every_verb_and_flag` updated to 10 verbs; `tests/tests/end_to_end.rs` untouched expectations (new verbs unused there).
**Success check:** `cargo test --workspace` green; `cargo fmt --all -- --check` clean.
**Review focus:** rows appended LAST (positions!), file-order of categories table, validation never corrupts categories.csv (write_atomic only after all checks), unknown-category vs invalid-parameter mapping in all renderers (config_renderer_parity-style cross-surface rendering may need fixtures for `invalid-parameter`).
**Out of scope:** GUI/TUI/CLI interactive flows (T7-T10), classifier loading (T5), config.
**References:** `proto/src/commands.rs:173-245,740`; `command.rs:58-331`; `analysis_work.rs:233-550`; `refine_work.rs:119-290`; `store_sidefiles.rs:466-565`; `cli/src/args.rs:156-328`; core-protocol.md `:147-161,313-326`.
