---
type: plan-task
title: Headless browse module gui/src/browser.rs
id: T1
---
Plan: [02_plan.md](./02_plan.md)
# T1 - Headless browse module (gui/src/browser.rs)

**Depends on:** -
**Provisional until:** -
**Size:** 3 files (1 new module + 1-line mod decl + the `BrowseEntry` type in model.rs); ~80-140 production LOC + ~70-110 test LOC; well under budget — one deliverable, one test cycle.
**Why:** The filesystem facts a directory listing needs (sorting, parent-of paths, start-directory choice) must be testable headlessly; only after that exists can the view draw a popup without mixing I/O into immediate-mode code.

**Current state (verified):**
- `gui` is a bin crate (`bin phin-gui`, gui/Cargo.toml:9-12); deps are cli/proto/serde_json/eframe/egui only (gui/Cargo.toml:11-17). Unit tests in the bin crate already exist (`#[cfg(test)]` test at gui/src/main.rs:256-260) — so a module's `#[cfg(test)] mod tests` will run under `cargo test --workspace`.
- gui/src/main.rs currently declares the modules top-level; it already uses `std::path::PathBuf` (startup returns `(PathBuf, String)`, main.rs:202). No `mod browser;` exists yet.
- Hygiene gate pins gui/src/model.rs source text against 8 forbidden substrings (`eframe`, `egui`, `std::fs`, `std::io`, `std::env`, `std::net`, `std::process`, `std::path`) — gui/tests/model_headless.rs:384-414. It reads **model.rs only** — a sibling module may use std::fs/std::path freely.
- Core's sort convention: whole list sorted by path string — core/src/protocol/import_work.rs:575-582.
- ~~There is NO `gui/src/lib.rs`; modules hang off main.rs.~~ **AMENDED (impl):** `gui/src/lib.rs` DOES exist (tracked since 6e6440a), declaring `pub mod model;` / `pub mod view;`; main.rs consumes them as `gui::model`/`gui::view`. `mod browser;` therefore goes in lib.rs (verified by orchestrator `git log -- gui/src/lib.rs`, 2026-12-14).

**Already done / do not redo:** core directory-import support (`enumerate_items`, import_work.rs:583-615) and its tests — do not touch core/proto/cli/tui. Do not add any dependency.

**Files:**
- Create: `gui/src/browser.rs`
- Modify: `gui/src/model.rs` — add the `BrowseEntry` struct only (pinned below, near `AnalysisChoice`); nothing else there
- Modify: `gui/src/main.rs` — add `mod browser;` next to the other module declarations near the top (same block where `mod model;`, `mod view;` are declared; if the declaration style differs, match it). **AMENDED (impl):** declare `pub mod browser;` in `gui/src/lib.rs` instead (see Current-state amendment; `crate::model::BrowseEntry` only resolves inside the lib crate).
- Read first: `gui/src/main.rs` (module declarations + existing test module), `gui/tests/model_headless.rs:384-414` (gate scope), `AGENTS.md` (fmt rule)

**Interfaces:**
- Consumes: nothing from model.rs (browser.rs stays standalone).
- Produces (exact, pinned for T2):
  - `pub struct BrowseEntry` — **lives in `gui/src/model.rs`** (see T2) NOT here; browser.rs constructs it via `crate::model::BrowseEntry`. To keep T1 standalone-compiling, T1 defines the signatures returning `crate::model::BrowseEntry { name: String, path: String, is_dir: bool }` — T1 must add to gui/src/model.rs a minimal placeholder EXACTLY as T2 declares it:
    - `#[derive(Debug, Clone, PartialEq)] pub struct BrowseEntry { pub name: String, pub path: String, pub is_dir: bool }` placed near `AnalysisChoice` (model.rs:49-56 area). The derive line must NOT be split across lines; the field names must match T2's consumes.
  - In `gui/src/browser.rs`:
    - `pub fn list_dir(dir: &str) -> Result<Vec<crate::model::BrowseEntry>, ()>` — semantics below.
    - `pub fn parent_of(path: &str) -> String`
    - `pub fn start_dir(import_value: &str, data_dir: &str) -> String`

**Implementation brief:**
1. Create `gui/src/browser.rs` with module doc comment (style: other modules have `//!` docs) and `use` of `crate::model::BrowseEntry`. This module MAY use `std::fs`, `std::path::Path`.
2. `list_dir(dir)`: `std::fs::read_dir(dir)`; on any error -> `Err(())`. For each entry: `entry.file_name()` to `String` via `to_str()`; **skip the entry entirely when the file name or the full path is not valid UTF-8**. Directory-ness: `entry.file_type()` (do NOT follow symlinks — a symlink is a file; `Err` from `file_type()` counts as file). Full path = `dir.trim_end_matches('/').to_string() + "/" + name` — except when `dir` is exactly `"/"`, the path is `"/" + name`. On `read_dir` success with zero usable entries -> `Ok(vec![])`.
3. Sorting: stable ordering — directories first, then files; within each group ascending by `name` byte order (`str::cmp`). Single `sort_by` with tuple key `(u8 is_not_dir, &name)`.
4. `parent_of(path)`: Linux path semantics only. Strip trailing `/`s (but keep root). No `/` in the remainder -> return `"."`. Otherwise cut after the last `/`; if the prefix is empty -> `"/"`. Examples (pin exactly): `"/x/y/z.pdf" -> "/x/y"`, `"/a" -> "/"`, `"rel" -> "."`, `"/" -> "/"`, `"a/" -> "."`.
5. `start_dir(import_value, data_dir)`: if `import_value` is empty -> `data_dir.to_string()`. Else if `Path::new(import_value).is_dir()` -> `import_value.to_string()`. Else -> `parent_of(import_value)`.
6. Add `#[cfg(test)] mod tests` in browser.rs. Test-only helper creating a temp dir: `std::env::temp_dir().join(format!("phin-browser-{}-{}", std::process::id(), <ns from std::time::SystemTime>))`, `std::fs::create_dir_all`, and `remove_dir_all` at the end of each test (also at start, ignore error, to avoid stale leftovers).
7. Add `pub mod browser;` to `gui/src/lib.rs` (amended: not main.rs — see Current state).

**Pinned decisions:** decision 4 (I/O lives in browser.rs, types in model.rs); decision 5 (sort/hidden/UTF-8/error semantics).

**Edge cases / failure modes:**
- Missing dir -> `Err(())` (view shows the error row). Permission-denied mid-listing of `dir` itself -> `Err(())`; unreadable SUBdirs are just entries (their listing is attempted on navigation) — do not recurse in browser.rs.
- Non-UTF-8 entry names -> skipped, never panicked.
- `dir == "/"` -> entries must read `/root/x`, not `//root/x`.
- Symlinked directory entry -> listed as file (no traversal possible from here).
- Empty string arg to `list_dir` -> `Err(())` naturally (read_dir fails).

**Tests / acceptance criteria (unit tests in browser.rs):**
- `lists_directories_first_then_files_sorted_by_name`: temp dir with files `b.txt`, `a.txt` and dirs `z_dir`, `a_dir` -> names in order `["a_dir", "z_dir", "a.txt", "b.txt"]`, `is_dir` flags correct, `path` values equal `format!("{}/{}", temp_dir_str, name)`.
- `hidden_files_are_listed`: file `.hidden` appears.
- `missing_dir_yields_unit_error`: `list_dir("/no/such/phin-dir-does-not-exist")` == `Err(())`.
- `parent_of_matches_pinned_table`: the five examples from step 4, each `assert_eq!`.
- `start_dir_pinned_cases`: empty value -> data dir; value = an existing temp dir -> that dir; value = `"/some/where/file.pdf"` (nonexistent) -> `"/some/where"`.
- `root_dir_listing_paths_have_no_double_slash`: `list_dir("/")` if Ok: assert no entry path starts with `"//"` (skip the assertion only if Err — tolerate permission).

**Success check:** `cargo test --workspace` green — the six new `gui::browser` unit tests appear in output (they run as bin-crate unit tests) and all prior tests still pass; `cargo fmt --all -- --check` clean (run `cargo fmt --all` first if needed — new files only, no reformatting of unrelated files).
**Review focus:** browser.rs must be egui/eframe-free; model.rs change is exactly the one `BrowseEntry` type (no Inputs changes yet — those are T2); no changes to core/proto/cli/tui; sort must be deterministic across runs.
**Out of scope:** Inputs/BrowseState fields, any view/main popup wiring, any Cargo.toml change, any doc change.
**References:** gui/tests/model_headless.rs:384-414; core/src/protocol/import_work.rs:575-582 (sort convention); gui/src/main.rs module-decl block.
