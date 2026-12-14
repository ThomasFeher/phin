---
type: plan-overview
title: GUI import file/directory selector (issue #15) — in-app egui browser
---
Task: [00_task.md](./00_task.md)
Research: [01_research.md](./01_research.md)
# Plan
Date: 2026-12-14
Goal: Replace the GUI import free-text-only workflow with an in-app egui file/directory browser that fills the path field, keeping the field editable and the protocol untouched.
Plan format: detailed-v2

## At a glance

**User-facing changes**
- The GUI window's `import` row gains a `browse` button next to the path field and the `import` button. The path field stays free-typed (copy-paste still works); the selector is added, not substituted.
- Clicking `browse` opens an in-window listing panel (no native OS dialog, no new dependency): it starts at the data dir (or the folder containing the currently typed path), shows directories first then files, and navigates by clicking a directory.
- Clicking a file fills the `import` field with its absolute path; a `use this directory` button fills the field with the browsed directory itself; both close the panel. A `..` row steps up one directory. A `cannot list this directory` row appears on permission/missing-dir errors.
- Clicking `import` behaves exactly as before: empty field + click = no command; field + click sends `Command::Import(path)` to the daemon. Daemon, protocol, CLI, TUI are untouched.

**Architectural changes**
- New toolkit-free I/O module `gui/src/browser.rs` (list_dir / parent_of / start_dir) inside the `phin-gui` bin crate; pure data types `BrowseEntry` + `BrowseState` added to `gui/src/model.rs` (stays free of the 8 hygiene-gate substrings).
- `Inputs` gains one field `import_browse: BrowseState`; `view::draw` signature grows one parameter `data_dir: &str`; `gui/src/main.rs` passes `self.data_dir`. No `dispatch_requests` logic change.
- No breaking wire/protocol changes, no dependency additions/removals, no data/schema/format migrations. `doc/architecture/architecture.md` gains one sentence in the GUI white-box section.

**Estimated size**
- ~220-360 changed production LOC plus tests (~80-140 test LOC) (~medium confidence; new module + view wiring), 6 files, 2 tasks

**User interactions**
- B1 review barrier after T2 (run the GUI and test the selector by hand); after B1 feedback may shape a follow-up task. Longest unattended stretch: T1..T2 (~220-360 LOC, both tasks).

## Context (applies to every task)
- Goal / success shape: in `cargo run -p gui -- --data-dir <dir>`, the `import` row offers a `browse` button opening an in-app filesystem browser; picking a file or directory fills `inputs.import_path` with an absolute path; `cargo test --workspace` and `cargo fmt --all -- --check` stay green; existing dispatch tests ("empty fields run nothing") remain pinned.
- Non-goals: no OS drag-and-drop (user chose option A); no native dialog / `rfd` dependency (decision 1); no proto/core/cli/tui changes; the daemon already accepts a file **or** a directory (`core-protocol.md:143-150`; `enumerate_items` core/src/protocol/import_work.rs:583) — do not redo; no new startup flags (D11, gui/src/main.rs:196-240).
- Architecture / conventions:
  - Toolkit is egui/eframe 0.38.0 (gui/Cargo.toml:16-18; Cargo.lock:870-871); egui 0.38 has **no** built-in file dialog or FileBrowser (scout dnd#5). Architecture decision: "the GUI does not look native on any desktop" (doc/architecture/architecture.md:394-398) — an egui-drawn browser fits; a native dialog would not.
  - Model/view split: `gui/src/model.rs` imports no egui/eframe and does no I/O; enforced by substring test `model_module_does_not_import_eframe` (gui/tests/model_headless.rs:384-414) forbidding in model.rs source: `eframe`, `egui`, `std::fs`, `std::io`, `std::env`, `std::net`, `std::process`, `std::path`. Filesystem I/O lives in `gui/src/browser.rs` (a sibling module, NOT in main.rs or model.rs).
  - Component convention: reusable GUI piece = small private fn in `gui/src/view.rs` + a state field pair on `Inputs` (gui/src/model.rs:204-223) + (if it commands) a clause in `dispatch_requests` (model.rs:242). `dispatch_requests` is the only reader of `Inputs`.
  - `Inputs` is `#[derive(Debug, Default)]` (model.rs:204). Prior GUI-change precedent: commit 06b13af (analyze dropdown) touched view.rs +46, model.rs +63, main.rs +15, one new headless test, +1 doc sentence; `verb_field` kept as-is for other rows.
  - Immediate-mode rule: filesystem listing must run only on a state transition (button click / navigation), never per frame.
  - GUI process talks to the daemon only via `Command` (path string on the wire, `proto/src/command.rs:63`); the chosen path is machine-local (architecture.md "Local only" :36-37) — hence absolute paths are filled by the browser.
- Build / test / lint commands: `cargo test --workspace` (gate, README.md:29-37), `cargo build --workspace`, `cargo fmt --all -- --check` must stay clean (AGENTS.md; rustfmt default settings, edition 2024; keep any reformat in its own commit). Manual GUI run: `cargo run -p gui -- --data-dir <dir>`. No CI/Makefile.
- Environment facts: Linux target; no vendor dir / offline cargo config (scout rfd); `rfd` fetchable online but explicitly not used (decision 1); egui/winit vendored at ~/.cargo/registry/src/index.crates.io-*/{egui,egui-winit,eframe}-0.38.0.
- Global decisions (see Decision log): 1 no new dependency/egui-drawn browser; 2 field stays editable; 3 browse state on `Inputs` as `BrowseState`; 4 data types in model.rs, I/O in browser.rs; 5 listing rules (dirs-first name sort, hidden files included, non-UTF-8 entries skipped, missing/unreadable dir -> error row); 6 file pick = that file, dir pick = `use this directory` + navigation; 7 start dir = value's dir else data dir; 8 B1 review barrier after T2; 9 no prototype; 10 no skill harvesting.
- Definitions: task/brief/budget per skill protocol; "selector" = the browse popup; "listing refresh" = recomputing `listing` from `dir` inside view.rs via `browser::list_dir`.

## Task index
| id | title | depends on | files | success check | size |
|----|-------|------------|-------|---------------|------|
| T1 | [T1 - Headless browse module](./02_T1_browser-module.md) | - | Create gui/src/browser.rs; Modify gui/src/main.rs (mod decl), gui/src/model.rs (BrowseEntry type) | `cargo test --workspace` green incl. new `gui::browser` unit tests | 3 files, ~80-140 + ~70-110 test LOC |
| T2 | [T2 - Browse popup in import row](./02_T2_browse-popup.md) | T1 | Modify gui/src/model.rs, gui/src/view.rs, gui/src/main.rs, gui/tests/model_headless.rs, doc/architecture/architecture.md | `cargo test --workspace` + `cargo fmt --all -- --check` green; manual: `browse` fills field with absolute path (see T2 acceptance) | 5 files, ~140-220 + ~20-40 test LOC |

## Checkpoints
| id | kind | ref | position | user test | affects | decision |
|----|------|-----|----------|-----------|---------|----------|
| B1 | review | T2 | after T2 | `cargo run -p gui -- --data-dir /tmp/phin-15-demo`: open the browse popup, navigate to a folder with a known file, click the file, verify the field shows the absolute path; `use this directory` variant; then commit gate. Feedback may spawn a follow-up task. | none pending (follow-up tasks may be cut from feedback) | 8 |

## Findings log (planning)
- [scout dnd] egui 0.38.0 has no FileBrowser/file dialog; `Ui::dnd_drag_source` ui.rs:2904 / `Ui::dnd_drop_zone` ui.rs:2963 exist but are unused here — source: ~/.cargo/registry/src/index.crates.io-*/egui-0.38.0/src
- [scout dnd] OS drop plumbing exists (`i.raw.dropped_files`, `DroppedFile::path() -> &Path` absolute) — egui-0.38.0/src/data/input/dropped_file.rs:11-49, egui-winit-0.38.0/src/lib.rs:537-549 — deliberately NOT used this plan (user chose in-app browser only)
- [scout view-model] `Inputs` full definition, `dispatch_requests` import clause (`import_requested && import_path.len() > 0`), view.rs full file (verb_field :84-89, analyze_field :100-133), main.rs:130 `view::draw(ui, &self.model, &mut self.inputs)`, main.rs:172-182 NativeOptions — gui sources quoted verbatim by scout view-model
- [scout view-model] hygiene gate forbids exactly the 8 substrings in gui/src/model.rs source text — gui/tests/model_headless.rs:384-414
- [scout view-model] core already accepts file-or-directory; missing path -> `ErrorReason::Io` "no such path: {given}" — core/src/protocol/import_work.rs:455-478, :583-615; do-not-redo
- [scout rfd] `rfd` 0.18.0 is fetchable (cargo search OK, tarball HTTP 200) but absent from local cache; default features pure-Rust xdg-portal/wayland — not used (decision 1)
- [scout view-model] commit 06b13af diff pattern: view.rs replaces only the analyze row call, model adds fold, main +15, one new headless test, +1 architecture.md sentence — `git show 06b13af`
- [scout S2 research] egui-winit applies `with_drag_and_drop` only on Windows (egui-winit-0.38.0/src/lib.rs:2464-2466); irrelevant to this plan
- UNVERIFIED: whether eframe repaints continuously enough that the popup needs no `request_repaint` — verify by the manual B1 run (if a stale popup appears, add `ui.ctx().request_repaint()` after browse state transitions; this is acceptable follow-up feedback at B1)

## Decision log (planning)
| # | decision | rationale | decider (agent|user) | status |
|---|----------|-----------|----------------------|-----------------------|
| 1 | Selector = in-app egui-drawn browser; no new dependency (`rfd` rejected) | user explicitly chose option A; egui 0.38 has no built-in dialog; "no new GUI dependency" precedent + toolkit decision "GUI does not look native" (architecture.md:394-398); rfd blocking-dialog risk UNVERIFIED | user | NEEDS_USER resolved |
| 2 | `import_path` text field stays editable; selector added alongside | issue #15 wants "doesn't need to copy a path", not removal of typing; existing test pins empty-field+click = no command (model_headless.rs:340-350) | agent | JUSTIFIED |
| 3 | Browse state lives on `Inputs` as one `BrowseState` struct | repo convention: view state on `Inputs` (value+requested pairs), keeps `view::draw` stateless across frames; one field minimizes Inputs churn | agent | JUSTIFIED |
| 4 | `BrowseEntry`/`BrowseState` types in model.rs; all fs I/O in new `gui/src/browser.rs` | hygiene gate forbids `std::fs`/`std::path` substrings only in model.rs; data types stay toolkit-free there (model_headless.rs:384-414); I/O module is unit-testable | agent | JUSTIFIED |
| 5 | Listing: dirs first then files, each by name byte-asc; hidden files included; entries skipped unless path is valid UTF-8; unreadable/missing dir -> error row | mirrors core's deterministic sort (import_work.rs:575-582); wire is UTF-8 JSON so non-UTF-8 paths could not round-trip anyway; hidden files = least surprises | agent | JUSTIFIED |
| 6 | Clicking a file fills the absolute file path; picking a directory requires the `use this directory` button (clicking a dir navigates) | core accepts either a file or a dir; unambiguous one-click semantics; matches "directory selector" wording of the issue | agent | JUSTIFIED |
| 7 | Popup start dir: existing dir typed in `import_path`, else parent of the typed value, else `--data-dir` value | least-surprise default; needs only one new draw parameter (main.rs holds data_dir) | agent | JUSTIFIED |
| 8 | Review barrier B1 after T2, then pause | user chose "review of working selector"; no GUI lifecycle tests exist so final verification is the user's manual run anyway | user | NEEDS_USER resolved |
| 9 | No prototype | plan is small (2 tasks); the T2 slice *is* the runnable slice and ends at B1 | agent | JUSTIFIED |
| 10 | No skill-harvesting task | one-off UI feature, not a repeatable cross-task pattern | agent | JUSTIFIED |

## Coverage check
| requirement / user goal | task(s) | how verified |
|-------------------------|---------|--------------|
| issue #15: import input is a file **and directory** selector (no manual path copy) | T1 + T2 | unit tests (T1) + `cargo test --workspace` + manual GUI run at B1 |
| keep existing import dispatch semantics (empty = no command) | T2 (no dispatch change) | existing model_headless.rs:284-350 tests stay green |
| architecture.md stays source of truth | T2 | one-sentence GUI update inside T2 acceptance |
| no proto/core change needed (file-or-dir already supported) | - (do-not-redo) | core/tests/import_lifecycle.rs stays green under `cargo test --workspace` |

## Handoff
Status: ready
Next: ./03_impl.md
