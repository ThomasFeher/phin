# Implementation state
Plan: ./01_plan.md (read-only, never edit)
Plan format: detailed-v1
VCS: git | branch: main | base: 3a03a607dbccb1a665f3f8997e81fe6a2fa54ce3 | plan commit: ba92c19 (this file's edits are carried by later task commits)

## Item state
| id | status (TODO | DOING | REVIEW | DONE | BLOCKED(user-decision)) | cycles | commit (sha) |
|----|-------------------------------|--------|--------------|
| T1 | DONE | 2 | 38ce2e1 |
| T2 | DONE | 2 | b3743a5 |
| T9 | TODO | 0 | |
| T10 | TODO | 0 | |
| T3 | DOING | 1 | |
| T4 | TODO | 0 | |
| T5 | TODO | 0 | |
| T6 | TODO | 0 | |
| T7 | DONE | 1 | ec8de35 |
| T8 | DONE | 1 | 191601c |

## Findings log (implementation)
- [developer|reviewer] T7 gate: `serve_one_connection` reads the first line via `StreamText` and replays it into `interpret::run_session` (new private `FirstRead`/`read_first_line`, `accepts_as_handshake`, `Replayed`); refusal writes exactly one `error` event code `handshake-required` (new public consts `HANDSHAKE_REQUIRED`/`HANDSHAKE_REQUIRED_TEXT`) then closes. New public `SessionEnd::HandshakeRefused` (only `serve_daemon` matches on `SessionEnd`) — source core/src/technical/transport.rs.
- [reviewer] T7 numbers: `cargo test` = 435 passed / 0 failed (cli 1, core lib 385, core bin 4, import_lifecycle 4, transport_lifecycle 4, gui 1, proto 35, tui 1); gate tests run via `cargo test -p core --lib`; hygiene gate empty — source: reviewer run output.
- [developer|reviewer] Pre-existing flakiness: `free_port` TOCTOU probes collide when two cargo-test suites run concurrently (GitHub issue #11 territory) — T7's new test port bases 58101/58211/58311/58411 are spaced 100 apart; full suite green serially 4x — source: transport.rs test helpers.
- [orchestrator] VCS pre-flight: repo is git, branch `main`, base `3a03a60`; tree clean outside the plan dir (no NEEDS_USER for pre-existing dirt); plan path not git-ignored (`git check-ignore` exit 1) → plan dir committed first as `ba92c19`.
- [orchestrator] Format gate passed: `Plan format: detailed-v1`, `## Task index` (8 ids T1..T8), `## Tasks` with exactly one `### Tn —` section per id (01_plan.md:68,109,146,190,237,275,313,348).
- [orchestrator] Execution order: T7 → T8 → T1 → T2 → T3 → T4 → T5 → T6. T7 is dependency-free and the plan says to run it "BEFORE Phase 6 multiplies interface processes"; T8 is dependency-free and its note says "if T8 runs first, T4 tests inherit the escaping for free". All code tasks run sequentially (one writer at a time).

## Decision log (implementation)
| # | decision | rationale | decider (agent|user) | status (JUSTIFIED | NEEDS_USER resolved) |
|---|----------|-----------|---------|---------|
| I1 | Run the tasks in the order T7, T8, T1, T2, T3, T4, T5, T6 (index order is T1..T8) | T7's own brief says to run it before Phase 6 multiplies interface processes; T8 before T4 so T4's tests inherit the `items` escaping; T7/T8 touch files T4 also edits (import_lifecycle.rs, core-protocol.md) so running them first avoids churn | agent | JUSTIFIED |

## Plan amendments

## Findings appended (T8)
- [developer|reviewer] T8 escaping: `items_to_text` escapes each item (backslash->doubled, pipe->backslash-pipe) before joining; `from_parts` splits on UNESCAPED `|` only and decodes `\\` and `\|` (private helpers `escape_item`, `split_items`; test-only `plain_join` copies the pre-fix join verbatim). Escape-free items render byte-identically; both mbox fixtures contain no `|` and no backslash (grep-verified) so annotation ids are unchanged — source core/src/domain/annotation.rs, doc/architecture/data-files.md.
- [reviewer] carried finding (NOT a T8 defect, out of scope): the annotation-ID payload `format!("{source}|{text}|{items_to_text(items)}")` (core/src/technical/mail_annotate.rs:412) still uses an unescaped `|` separator over `text`, so that hash input stays ambiguous when `text` contains `|`. Changing it would change ids → needs its own task/issue. No GitHub issue was created (the orchestrator does not write to GitHub unless the user asks).
- [reviewer] Concurrency caveat reconfirmed: two concurrent `cargo test --workspace` runs produce 8-9 transport/export/analysis failures (`free_port` TOCTOU); all pass serially — issue #11 (folded into T2) must fix this; until then run ONE suite at a time — source: reviewer runs.

## Findings appended (T1)
- [developer|reviewer] `core::technical::analysis_host::table_of_json` ALREADY EXISTS (phase-5 commit 90ad9ef) with signature `fn table_of_json(held: &Value) -> Result::<Table, String>` — the plan's T1 interface pin `-> Option::<Table>` ("add the inverse") is stale. Changing it would break its call site (analysis_host.rs:426) and its four typed-error tests, so the existing typed signature is kept and `cli::render::tables_of` consumes it. T1's analysis_host diff is test-only (`the_table_codec_round_trip_is_byte_identical`).
- [developer] cli interface facts for T2/T5/T6: `parse_invocation(argv)` takes the words AFTER the program name (callers pass `std::env::args().skip(1)`); the core-executable default reads the process's own `argv[0]` (with `current_exe()` fallback), not the slice; `UsageError::text()` and `FALLBACK_CORE_EXECUTABLE` are public (needed for exit-2 message / D2 default); empty `--data-dir=`/`--core-executable=` values are refused as `Usage` (never an empty path/executable reaches T2), and ANY empty occurrence is refused — `--data-dir= --data-dir=/x` is `Usage`, not `/x`; `render_event` is one line for every event EXCEPT an `analyze` result, which appends blank-line-separated two-space-indented markdown blocks; markdown blocks appear only for `cmd == "analyze"`.
- [reviewer] T1 cycle-2 gate: `cargo test --workspace` = 482 passed / 0 failed (proto 35, core 403, cli 42, tui 1, gui 1); `cargo test -p cli` = 41 lib + 1; hygiene empty. Pre-existing clippy failure at core/src/domain/annotation.rs:62 (clippy is not the gate).

## Plan amendments

### A1 — refines the T1 Interfaces entry (post-hoc record of an already-committed fact; T1 is DONE at 38ce2e1)
- reason: the plan's T1 "Current state" was stale — `table_of_json` already existed since phase 5 with a typed error signature.
- replacement fact (binding for T5/T6): the inverse of `json_of_table` is `core::technical::analysis_host::table_of_json(held: &serde_json::Value) -> Result::<core::domain::result::Table, String>`; there is no `Option::<Table>` version and none is to be added.


## Findings appended (T2)
- [developer|reviewer] `cli::session` interfaces (T5/T6 must rely on these): `Client::open(data_dir, core_executable) -> Result::<Client, String>`; `Client::run(Command /* CONSUMED, not `&Command` */, &mut dyn FnMut(&Event)) -> Outcome` — `proto::command::Command` has no `Clone` and `Message::Inbound` owns it, so the plan's pinned `&proto::Command` is unworkable; `Outcome { Done, Error, Ended, Lost }` — `Ended` is a FOURTH variant the plan did not pin, and it is a plan gap not a defect: `shutdown` has no terminal event (core-protocol.md:231-238), so with the pinned 3-variant enum the plan's own acceptance ("explicit shutdown via the CLI, exit 0") would be unreachable; `exit_code`: Done 0, Ended 0, Error 1, Lost 1, usage 2 in the interface main. The client makes NO filesystem call, never touches `state/core.lock` (D9); the run loop breaks on `TextRead::Done`/`Unreadable` (no hang at EOF).
- [reviewer] GitHub issue #11 is NOT closed by T2: the concurrent-double-run gate fails with 3-7 `core --lib` failures per round in at least four more modules — `technical::export` (scratch parent test-scratch-export, export.rs:386), `protocol::analysis_work` (test-scratch-analysis-work, :762), `technical::analyse_categories` (:385), `technical::mail_annotate` (shared content-hash temp files, :703-714). 11 of 13 `SCRATCH_PARENT` definitions still lack a per-process segment. The proven fix pattern is the `p<pid>` segment below the module-private parent (what T2 did for transport + fs_atomic). The plan's #11(b) remedy ("give fs_atomic a module-private scratch parent") was ALREADY in place and did not fix the flake — stale premise.
- [developer|reviewer] DEFECT (confirmed, out of T2 scope, in `core/src/technical/transport.rs` `SpawnByArgv::start`): the spawned daemon inherits the client's stdio, so the child keeps the client's stdout pipe open — `phin import | grep` / `$(phin ...)` hangs for the daemon's whole idle timeout (15 min default). Fix = `Stdio::null()` for the child + update its spawn tests. Must land BEFORE T5 (the TUI inherits the terminal). Tests currently use file redirection, which hides it.
- [reviewer] Hygiene-gate wording gap (pre-existing): `find . -maxdepth 1 -name 'test-scratch*'` from the repo root cannot see `core/test-scratch-*` / `cli/test-scratch-*` because tests run with cwd = package dir; the deeper find (`find . -name 'test-scratch*'`) is the real check and is empty.
- [reviewer] Pre-existing mutant gap (not caused by T2, not closed): replacing the read-deadline re-arm at transport.rs:320 with the full window passes all 32 transport tests (the accept-loop idle arm ends the daemon regardless of connection state, so no live window test sees it).
- [developer] `cli` bin test count went 1 -> 0 (the `cli_package_compiles` stub test died with the stub `main`); the binary is now covered by 6 real-process lifecycle tests. `CARGO_BIN_EXE_core` is not set for the `cli` package: the suite honours it via `option_env!` and otherwise uses the sibling of `CARGO_BIN_EXE_cli` (as the plan pinned).

## Plan amendments

### A2 — replaces part of T2 (the issue-#11 flake-check gate); T2 committed as DONE with cycles 2
- reason: measured fact, reproduced by the reviewer — the machine CAN fit two full `cargo test --workspace` suites, so the plan's fallback clause ("run the two named filters instead") does not formally apply, and the primary form is NOT green (3-7 core-lib failures per concurrent round, mechanism = shared scratch parents without a per-process segment, in at least 4 more modules). Fixing ~11 more sites is test-only but deserves independent review, and T2's file list is five files.
- replacement gate for T2 (what its commit message states, and nothing more): workspace `cargo test` fully green serially; the CONCURRENT form narrowed to the two named Phase-3 test filters × >= 3 rounds × 2 concurrent runs, all green; `refs #11` (never `fixes #11`) stays in the commit because T2 fixes the two named tests and the port-probe mechanism, not the whole issue.
- consequence: issue #11 stays OPEN and is closed by the new task T9 below.

### A3 — adds T9: close GitHub issue #11 across the remaining scratch parents (refs #11, or fixes #11 when green)
- reason: A2's measured fact; the plan's fold-in map (D25) assigned #11 to T2, which cannot carry it in its five files.
- brief (replacement task section, same fields as 01_plan.md):
  - Title: "T9: per-process scratch segments across the workspace test suites (GitHub issue #11)".
  - Files: `core/src/technical/export.rs`, `core/src/protocol/analysis_work.rs`, `core/src/technical/analyse_categories.rs`, `core/src/technical/mail_annotate.rs` (shared content-hash temp files), plus the remaining `SCRATCH_PARENT` sites that lack a per-process segment (11 candidates; enumerate and verify by reproduction), and `core/src/technical/transport.rs` / `fs_atomic.rs` only if a collision is reproduced there again.
  - Approach: the proven T2 pattern — a `p<pid>` segment BELOW the module-private parent, keeping the module-private rule and the hygiene gate intact; for `mail_annotate`, make the temp file name process-unique.
  - Success check: workspace `cargo test` serial green AND two concurrent `cargo test --workspace` rounds × 3 green (the plan's ORIGINAL #11 acceptance, which T2 could not meet); commit trailer `fixes #11` once that holds.
  - Do not touch production code.
  - Gate discipline: run exactly one suite at a time while working.

### A4 — adds T10: fix the spawned daemon's inherited stdio (defect found in T2 review)
- reason: `SpawnByArgv::start` (core/src/technical/transport.rs) spawns the daemon with INHERITED stdio; the child keeps the client's stdout pipe open, so piping or command-substituting the CLI (`phin import | grep`, `$(phin ...)`) blocks until the daemon's idle timeout. This breaks the usability of the CLI T2 just delivered and will be worse for the TUI (T5, inherits the terminal). Reviewer recommendation: schedule before T5.
- brief: modify `core/src/technical/transport.rs` (`SpawnByArgv::start`) to detach the child's stdio (`Stdio::null()` on stdin/stdout/stderr) and update its own spawn tests; add a test that proves a client whose stdout is a PIPE does not hang after spawning the daemon (e.g. read the pipe to EOF with a bounded deadline); check whether `core-protocol.md`/`architecture.md` need a sentence (rule 6). No other behaviour change.
- Success check: workspace `cargo test` green + the new pipe test green; commit subject `T10: ...`.
- Ordering: runs BEFORE T5 and T6.

### A5 — refines the T1 interface fact already recorded (T1 DONE at 38ce2e1): `cli::session` interface facts
- (see "Findings appended (T2)" first bullet — the pinned `&proto::Command` in T2's Interfaces line and the 3-variant `Outcome` are superseded by the committed shape.)
