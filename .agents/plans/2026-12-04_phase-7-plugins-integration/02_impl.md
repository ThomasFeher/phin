# Implementation state
Plan: ./01_plan.md (read-only, never edit)
Plan format: detailed-v1
VCS: git | branch: main | base: 8925a0b552c3a52480ed6d637b3332a1895214d5 | plan commit: 4f95adf2d3220cbeda58a974b43067d5e5e1f274

## Item state
| id | status (TODO | DOING | REVIEW | DONE | BLOCKED(user-decision)) | cycles | commit (sha) | dsa (optional) |
|----|-------------------------------|--------|--------------|----------------|
| T1 | REVIEW | 1 |  | dev:01M90PKFTYR50XH4K73AWN7R27; rev:01M90S2QP3P3J9N3HHNTD6Q4XT |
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
- [orchestrator] `git diff --stat` after T1-dev: only `Cargo.lock` (+7) and `Cargo.toml` (`2 +-`, the members line) modified; untracked = `plugins/importer-rust/`, `core/tests/plugin_contract.rs` (+ `briefs/`, `02_impl.md`) → no production module touched — source: command output

## Decision log (implementation)
| # | decision | rationale | decider (agent|user) | status (JUSTIFIED | NEEDS_USER resolved) |
| I1 | Cross-package binary resolution walks up the ancestors of `current_exe()`'s directory applying the sibling rule at each (T1's `plugin_bin`), instead of the plan's single-step "parent of current_exe" form. | Verified in this environment: integration-test binaries live at `target/debug/build/<pkg>/<hash>/out/`; the single-step form cannot find `target/debug/<bin>`. D5's stated intent ("Never assume `target/` layout beyond that", no PATH search, panic naming the path) is preserved; only the pinned one-step arithmetic is widened. Must be applied to T3's `plugin_bin` usage and T5's `cli_bin`/`core_bin` as well. | agent | JUSTIFIED |

## Plan amendments

## Run notes

- Brief extraction: `briefs/T1.md` … `briefs/T7.md` hold the global context + that task's section verbatim (extracted by script from `01_plan.md`, content unmodified) so subagents never read the whole plan. Regenerate only if the plan changes (it does not: read-only).
- T1 dispatch: developer run `01M90PKFTYR50XH4K73AWN7R27` (name `T1-dev`), cycle 1.

- VCS pre-flight: git repo, branch `main` (never changed), base `8925a0b552c3a52480ed6d637b3332a1895214d5`. Plan dir was untracked and is NOT ignored (`git check-ignore` no hit) → committing the plan dir is the first action of the run. Tree clean outside the plan dir (only `?? .agents/plans/2026-12-04_phase-7-plugins-integration/`), so no NEEDS_USER for foreign changes.
- Commit conventions read from history: task commits use the master-plan id + title (`4.2: bank statement parser (bank A)`, `T1: 5.1 analysis result data type …`); this plan's D12 pins `<7.x id>: <title>`; state commits are `plan(02_impl): …` / `state: …`.
- Gate: `cargo test --workspace` at the repo root, serial; concurrent runs need separate `CARGO_TARGET_DIR`s. `cargo fmt --all -- --check` clean before each commit; reformatting in its own commit.
