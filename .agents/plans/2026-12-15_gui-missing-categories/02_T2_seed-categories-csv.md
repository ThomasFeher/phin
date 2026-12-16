---
type: plan-task
title: Seed categories.csv when absent (starter set)
id: T2
---
Plan: [02_plan.md](./02_plan.md)
# T2 - Seed categories.csv when absent

**Depends on:** T1 (doc wording first)
**Provisional until:** -
**Size:** ~120 production LOC + ~80 test LOC, 3 files — one function, two call sites, one seed constant.
**Why:** D15 — issue #16 is the "no categories at all" corner case; the file always exists, so the missing-file warning path becomes unreachable for fresh stores and the starter tree gives the decision model something to score against.
**Current state (verified):**
- `categories.csv` has no production writer; codecs `store_sidefiles::read_categories:488` / `write_categories:528` / `append_category:542` (test-only). `CATEGORIES_FILE: &str = "categories.csv"` lives at `core/src/technical/analyse_categories.rs:67`; read path `category_tree_at:88` + complaint `:93` (test `missing_categories_csv_is_reported_as_a_complaint` `:972-978`).
- Startup wiring: daemon chain `core/src/main.rs:357-364`, pipe `core/src/main.rs:439-466` (`pipe_data_dir:415` resolves data dir); NO store-init concept exists (verified: no sentinel/init verb anywhere).
- `fs_atomic::write_atomic:174` auto-creates dirs (`ensure_directory:63`), `.bak` written only when previous bytes non-empty (`back_up:142-144`); no write-if-absent helper (verified grep); repo convention read→mutate→write_atomic (`refine_work.rs:53-57`).
- Row shape `parent;name`, `#` comments preserved (`store_sidefiles.rs:488-521`, `CATEGORY_COLUMN_COUNT:43`).
**Already done / do not redo:** missing-file warning + empty-tree fallback + `unknown` collapse are implemented and pinned by tests (`analyse_categories.rs:855-990`) — do NOT remove them; they remain the corrupt/empty-file path. Do not add a store-init command.
**Files:**
- Modify: `core/src/technical/analyse_categories.rs` (new fn + seed constant, near `:67`)
- Modify: `core/src/main.rs` (call seeding in daemon path ~`:357` before building the work chain, and pipe path ~`:463`)
- Test: unit tests inside `analyse_categories.rs` (follow existing temp-dir helpers there, e.g. the `remove_file` fixture `:855`)
- Read first: `analyse_categories.rs` module doc `:1-66`; `fs_atomic.rs:174-179`.

**Interfaces:**
- Produces: `pub fn ensure_categories_csv(data_dir: &std::path::Path) -> std::io::Result<bool>` in `analyse_categories` — `Ok(true)` if the file was created, `Ok(false)` if it already existed; writes via `fs_atomic::write_atomic`; the seed text is `pub const STARTER_CATEGORIES: &str` (exact content below).
- Consumes: `fs_atomic::write_atomic`, nothing else new.

**Implementation brief:**
1. Define `STARTER_CATEGORIES` exactly (LF-terminated final newline, UTF-8):
   ```
   # columns: parent;name
   # starter category tree — edit freely, order is display order
   ;income
   income;salary
   ;housing
   housing;rent
   ;food
   food;supermarket
   ;transport
   transport;fuel
   ;utilities
   utilities;phone
   ;health
   ;leisure
   ;insurance
   ;gifts
   ```
   (roots: income, housing, food, transport, utilities, health, leisure, insurance, gifts — D31)
2. `ensure_categories_csv`: if `data_dir.join(CATEGORIES_FILE).exists()` → `Ok(false)` (no write — D28). Else `fs_atomic::write_atomic(&path, STARTER_CATEGORIES)` and map `WriteError` to `std::io::Error` (or return the message via io::Error::other); `Ok(true)`.
3. Call sites: daemon startup (after data-dir validation in `main.rs` daemon branch ~`:357`) and pipe session start (~`:463`). On `Err(e)`: `report_stderr`-style warning line `categories.csv could not be seeded: {e}` and CONTINUE — analyze's own read path then warns as today (never abort the command path).
4. Do NOT touch `category_tree_at` or the warning code.
**Pinned decisions:** D15 (always exists), D28 (absent-only seeding; present-but-empty respected), D31 (exact seed list).
**Edge cases / failure modes:**
- File present but EMPTY → no seeding; analyze keeps today's empty-tree warning+collapse (test this: `ensure_categories_csv` returns false for an empty file).
- Data dir missing entirely → `write_atomic` creates it (ensure_directory) — seeding may materialize `state`-less dirs; acceptable, mirrors lock creation.
- Read-only data dir → seed fails, command flow still works (warning).
- E2E behavior change: `tests/tests/end_to_end.rs` scratch stores that lacked a `categories.csv` now get the starter tree; if its analyze-category expectations (step (e) ~`:1173`, step (g) `:1432-1445`) were computed against an empty tree, update the expectations to include the seeded rows with `unknown` last — do NOT seed-suppress in E2E. [AMENDED C1: end_to_end needed NO change — its scratch stores write their own categories.csv. The expectation that actually broke was `core/tests/transport_lifecycle.rs` (spawned-daemon interleave test pinned reader B's report block as `log|progress×5|result`; the `log` line was the child store's missing-categories.csv complaint). Fixed by updating the pinned shape to `progress×5|result` + comment, no seed-suppression. Evidence: dev run 01MA0957F50NBRZZMHZNGMN2V5, full suite green.]
**Tests / acceptance criteria:**
- `seeds_categories_csv_when_absent`: temp dir without the file → returns true; file content equals `STARTER_CATEGORIES`; `category_tree_at` afterwards yields a tree where `category::is_valid(tree,"income:salary")` is true.
- `existing_file_is_never_touched`: pre-write `parent;name`-garbage or a valid custom file → returns false and bytes unchanged.
- `empty_file_is_respected`: empty file → false, stays empty.
- Full suite green (incl. end_to_end, with updated expectations if needed).
**Success check:** `cargo test --workspace` green AND `cargo fmt --all -- --check` clean.
**Review focus:** seed text byte-exactness (parsing + fixture parity); seeding happens before any command handling (daemon AND pipe); failure never aborts startup; no changes to the warning path.
**Out of scope:** config keys (T3), model download (T4), `add-category` (T6), rules seeding.
**References:** `analyse_categories.rs:67,88-93,855-990`; `main.rs:357-364,415-466`; `fs_atomic.rs:56-59,142-144,174-179`; data-files.md `:53-54` (post-T1 wording).
