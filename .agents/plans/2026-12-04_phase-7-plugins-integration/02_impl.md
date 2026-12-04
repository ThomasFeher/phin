# Implementation state
Plan: ./01_plan.md (read-only, never edit)
Plan format: detailed-v1
VCS: git | branch: main | base: 8925a0b552c3a52480ed6d637b3332a1895214d5 | plan commit: 4f95adf2d3220cbeda58a974b43067d5e5e1f274

## Item state
| id | status (TODO | DOING | REVIEW | DONE | BLOCKED(user-decision)) | cycles | commit (sha) | dsa (optional) |
|----|-------------------------------|--------|--------------|----------------|
| T1 | DONE | 1 | a29b7d5 | dev:01M90PKFTYR50XH4K73AWN7R27; rev:01M90S2QP3P3J9N3HHNTD6Q4XT |
| T2 | DONE | 1 | e17ea05 | dev:01M90VGEBP6BQDE4K7K9GBFGPN; rev:01M90XGK33PF6CYF5K6RZZM6TN |
| T3 | REVIEW | 1 |  | dev:01M90Z9KZ8N5DGJMF76AWZ7FGR; rev:01M9115717EGS2WN12WW4G2YPC |
| T2 | TODO | 0 |  |  |
| T3 | TODO | 0 |  |  |
| T4 | TODO | 0 |  |  |
| T5 | TODO | 0 |  |  |
| T6 | TODO | 0 |  |  |
| T7 | TODO | 0 |  |  |

## Findings log (implementation)

- [developer] D5 as literally written cannot resolve the example binary here: cargo 1.100 puts this repo's integration-test executables at `target/debug/build/<pkg>/<hash>/out/<test>-<hash>`, so `option_env!("CARGO_BIN_EXE_importer-rust")` is unset for `core` and `<dir of current_exe>/../importer-rust` does not exist; `plugin_bin` keeps D5's first check and then applies the sibling rule at each further ancestor of the executable's own directory (no `target/debug` guess, no PATH/`which`), panic text unchanged — source: T1-dev handoff (`dev:01M90PKFTYR50XH4K73AWN7R27`)
- [orchestrator] independently confirmed: `ls target/debug/build/core/186d6f4b47482059/out` → `import_lifecycle-186d6f4b47482059`; `target/debug/deps` contains NO `*lifecycle*` binary; `target/debug/importer-rust` exists. So the ancestor walk is required here, and it also affects T5's pinned `cli_bin`/`core_bin` wording ("parent of current_exe gone up to target/debug" would NOT reach `target/debug` from `build/tests/<hash>/out/`) — source: command output, 2026-12-04
- [developer] scratch-dir races: legs of different tests sharing one scratch dir name collide (reproduced), so the private leg helpers take a `tag` argument and scratch dirs are `<tag>-leg-<leg>`; the pinned public entry point `contract_legs(argv, name)` is unchanged — source: T1-dev handoff
- [developer] unpinned wire cases documented in code+README but untested: `extract` of a file that is not a statement reuses `bad-row` with text `importer-rust: <path> is not a phin-simple-statement file`; `unsupported-version` text `unsupported version: <value>`; a stdin read error ends the plugin — source: T1-dev handoff
- [developer] test 8 (`is_a_workspace_member_binary`) is `#[cfg(unix)]` because `PermissionsExt` is unix-only; the sample was mutated in test 6 by appending `not-enough-fields` as line 6 (the sample already carries its header, so no second header was inserted) — source: T1-dev handoff
- [reviewer] T1 APPROVE (cycle 1). Findings, all low/info: (1) `plugin_bin` residual hazard — `cargo test --test plugin_contract` from `core/` does NOT build the `plugins/importer-rust` member, so a STALE `target/debug/importer-rust` can be tested (test 8 checks existence+exec bit only); suggested one comment in test 8 naming `cargo build --workspace` as the freshness gate; (2) test 8 is `#[cfg(unix)]` so a non-unix gate would report 8 tests, not 9; (3) plan-gap: T1 §Tests 6 wording ("a header inserted") contradicts the pinned sample which already has a header on line 2 — implementation appends `not-enough-fields` as line 6 only, plugin reports `line 6`, equivalent behaviour, the plan wording is the defect; (4) info: the plugin binary is ~527 LOC vs the brief's ~150 estimate, and two wire branches (`extract` on a non-statement file → `bad-row` text `importer-rust: <path> is not a phin-simple-statement file`; `unsupported-version` text `unsupported version: <value>`) are untested by the harness; (5) keep orchestration state (`02_impl.md`, `briefs/`) out of the task-file count — done — source: rev:01M90S2QP3P3J9N3HHNTD6Q4XT
- [reviewer] independently confirmed the cargo layout fact: the test binary runs as `target/debug/build/core/<hash>/out/plugin_contract-<hash>` and `target/debug/deps/` holds no integration-test executables → the D5 ancestor walk is needed and correct — source: rev:01M90S2QP3P3J9N3HHNTD6Q4XT
- [orchestrator] T1 committed as `a29b7d5` (`7.1: importer plugin example in Rust + shared contract harness`), staged paths: `Cargo.toml`, `Cargo.lock`, `plugins/importer-rust/`, `core/tests/plugin_contract.rs`, plan dir — source: command output
- [developer] T2 gate: `cargo test --workspace` 541 passed / 0 failed (539 + 2 new); `cargo test --test plugin_contract` from `core/` 11/0; `cmp` of the two samples identical; fmt clean; `find . -name 'test-scratch*'` empty; no `__pycache__`/`.pyc`; exec bit `755` on disk (file untracked, so the commit must record mode `100755`) — source: dev:01M90VGEBP6BQDE4K7K9GBFGPN
- [developer] behaviour change to a T1 harness helper: `contract_legs`' scratch tag was hardcoded `"contract"`, and three legs-runs in one process deleted each other's sample copies (observed as `probe … Unsupported`); the tag is now `"{name}-contract-<seq>"` from `static CONTRACT_SEQ: AtomicU32` — source: dev:01M90VGEBP6BQDE4K7K9GBFGPN
- [developer] added `example_dir_of(name)` so each example's legs copy that example's own `sample/statement.csv` (the brief pins `contract_legs(argv, name)` with no sample argument); `sample_copy`/`sample_copy_with_bad_row` now take `(sub, example_dir, expected_name)`; T1 call sites behaviour-unchanged — source: dev:01M90VGEBP6BQDE4K7K9GBFGPN
- [developer] `ensure_ascii=False` added to `json.dumps` (beyond the brief's pinned call) so non-ASCII output matches `serde_json`; amounts bounded to i64; `sys.stdin` read with locale encoding (no forced UTF-8) — flagged as a deliberate non-change — source: dev:01M90VGEBP6BQDE4K7K9GBFGPN
- [developer] `importer.py` is 415 lines (~348 non-blank) vs the brief's "≈70 LOC" estimate; parity proven by a 17-request × 12-variant differential against the Rust example (byte-identical except the example's own `name`/`plugin` slot) — source: dev:01M90VGEBP6BQDE4K7K9GBFGPN
- [reviewer] T2 APPROVE (cycle 1), findings all low/info: (1) two residual text-slot drifts vs Rust for JSON the core never sends (`v` larger than f64 → Rust prints `1e+20`; `1e400`/`NaN`/`Infinity` accepted by `json.loads` but rejected by serde_json) — not required by brief or harness; (2) sizing deviation from the brief: `importer.py` 415 lines / 348 non-blank vs "≈70 LOC", README 42 vs "≈20"; (3) `ensure_ascii=False` deviation verified necessary; (4) locale-encoding stdin read not reproducible as a drift (python3 3.14 uses UTF-8 stdio even under `LC_ALL=C`); (5) `example_dir_of` panics for an unknown identity — T3 must add an entry if it reuses `sample_copy` — and the reviewer verified wire parity over 55 request lines × 26 row variants, the 100755 mode via a throwaway repo, and that all 9 T1 tests keep their names/assertions with `contract_legs` signature unchanged — source: rev:01M90XGK33PF6CYF5K6RZZM6TN
- [orchestrator] T2 committed as `e17ea05` (`7.2: importer plugin example in Python`); `git ls-files -s` confirms `importer.py` recorded as mode `100755` — source: command output
- [developer] T3 gate: `cargo test --workspace` 547/0 (541 + 6 new); `cargo test --test plugin_contract` from `core/` 17/0; `cargo build --workspace` builds `target/debug/analysis-rust` (mode 0755); fmt clean; scratch empty; no leftover child; manual two-request loop proof shows ONE process answering both (table+end, then bare end) — source: dev:01M90Z9KZ8N5DGJMF76AWZ7FGR
- [developer] **plan-wording defect (T3 §Tests 4):** the pinned assertion `l.start_with('|')` does not compile ("no method named start_with"); implemented as `starts_with('|')` with the rest of the assertion (`count() == 5`) unchanged — source: dev:01M90Z9KZ8N5DGJMF76AWZ7FGR
- [developer] brief ambiguity resolved literally: an ABSENT `year` key ⇒ `invalid-request` (the core always sends `year`, so no host path is affected); JSON `null` ⇒ all years; a non-number/non-null `year` ⇒ `invalid-request`; an unknown analysis NAME is declined with a bare `end` BEFORE any validation — source: dev:01M90Z9KZ8N5DGJMF76AWZ7FGR
- [developer] `tests_store`'s `categories.csv` = the two preamble `#` lines of `testdata/categories.csv` + one root row `;food` (empty-parent encoding read off `testdata/`, never written); extra store-hygiene assertions in `analysis_store(tag)` (`complaints.is_empty()`, `entries.len() == 5`, `corrupt_lines == 0`); `plugin_bin` and `example_dir_of` untouched — the analysis crate ships no `sample/` — source: dev:01M90Z9KZ8N5DGJMF76AWZ7FGR

## Decision log (implementation)
| # | decision | rationale | decider (agent|user) | status (JUSTIFIED | NEEDS_USER resolved) |
| I1 | Cross-package binary resolution walks up the ancestors of `current_exe()`'s directory applying the sibling rule at each (T1's `plugin_bin`), instead of the plan's single-step "parent of current_exe" form. | Verified in this environment: integration-test binaries live at `target/debug/build/<pkg>/<hash>/out/`; the single-step form cannot find `target/debug/<bin>`. D5's stated intent ("Never assume `target/` layout beyond that", no PATH search, panic naming the path) is preserved; only the pinned one-step arithmetic is widened. Must be applied to T3's `plugin_bin` usage and T5's `cli_bin`/`core_bin` as well. | agent | JUSTIFIED |
| I2 | Use `starts_with('|')` for T3's pinned test-4 assertion (the plan's `l.start_with('|')` does not compile — "no method named start_with"); the rest of the assertion (`count() == 5`) is unchanged. | Mechanical plan typo, not a behaviour choice; the assertion's meaning is identical. Recorded so the plan-wording defect is visible instead of silently adapted. | agent | JUSTIFIED |

## Plan amendments

## Run notes

- Brief extraction: `briefs/T1.md` … `briefs/T7.md` hold the global context + that task's section verbatim (extracted by script from `01_plan.md`, content unmodified) so subagents never read the whole plan. Regenerate only if the plan changes (it does not: read-only).
- T1 dispatch: developer run `01M90PKFTYR50XH4K73AWN7R27` (name `T1-dev`), cycle 1.
- T1: dev cycle 1 → 539/0 green; reviewer APPROVE cycle 1 (`01M90S2QP3P3J9N3HHNTD6Q4XT`); task commit `a29b7d5`.
- T2: brief `briefs/T2.md` + binding addendum (decision I1 + carried reviewer findings), cycle 1. Developer run `01M90VGEBP6BQDE4K7K9GBFGPN` (name `T2-dev`).
- T2 dev cycle 1 → 541/0, plugin_contract 11/11; reviewer run `01M90XGK33PF6CYF5K6RZZM6TN` (`T2-rev`) dispatched.
- T2: reviewer APPROVE cycle 1; task commit `e17ea05` (mode 100755 recorded).
- T3: brief `briefs/T3.md` + binding addendum (I1, `example_dir_of` guard, `CONTRACT_SEQ`), cycle 1. Developer run `01M90Z9KZ8N5DGJMF76AWZ7FGR` (name `T3-dev`).
- T3 dev cycle 1 → 547/0, plugin_contract 17/17; reviewer run `01M9115717EGS2WN12WW4G2YPC` (`T3-rev`) dispatched.

- VCS pre-flight: git repo, branch `main` (never changed), base `8925a0b552c3a52480ed6d637b3332a1895214d5`. Plan dir was untracked and is NOT ignored (`git check-ignore` no hit) → committing the plan dir is the first action of the run. Tree clean outside the plan dir (only `?? .agents/plans/2026-12-04_phase-7-plugins-integration/`), so no NEEDS_USER for foreign changes.
- Commit conventions read from history: task commits use the master-plan id + title (`4.2: bank statement parser (bank A)`, `T1: 5.1 analysis result data type …`); this plan's D12 pins `<7.x id>: <title>`; state commits are `plan(02_impl): …` / `state: …`.
- Gate: `cargo test --workspace` at the repo root, serial; concurrent runs need separate `CARGO_TARGET_DIR`s. `cargo fmt --all -- --check` clean before each commit; reformatting in its own commit.
