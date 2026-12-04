# Implementation state
Plan: ./01_plan.md (read-only, never edit)
Plan format: detailed-v1
VCS: git | branch: main | base: 3a03a607dbccb1a665f3f8997e81fe6a2fa54ce3 | plan commit: ba92c19 (this file's edits are carried by later task commits)

## Item state
| id | status (TODO | DOING | REVIEW | DONE | BLOCKED(user-decision)) | cycles | commit (sha) |
|----|-------------------------------|--------|--------------|
| T1 | DONE | 2 | 38ce2e1 |
| T2 | DONE | 2 | b3743a5 |
| T9 | DONE | 2 | 01ee2f2 |
| T10 | DONE | 1 | 48ba95e |
| T3 | DONE | 2 | 95d7793 |
| T4 | DONE | 2 | 3a5876f |
| T5 | DONE | 1 | d739f62 |
| T6 | DONE | 1 | 6e6440a |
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


## Findings appended (T3)
- [developer|reviewer] `core::protocol::refine_work::RefineWork` wired at BOTH production construction sites (`core/src/main.rs:289` daemon, `:368` pipe) - the only two places the Work chain is built (`transport.rs` uses `wired_nowhere()` only in its own tests). Order for T4: `RefineWork::new(data_dir, AnnotationWork::new(data_dir, AnalysisWork::new(data_dir)))` at those two lines.
- [developer|reviewer] The brief's `Tree::is_valid` does not exist; the API is the free function `category::is_valid(&Tree, &str)` (core/src/domain/category.rs:220). `rules/90-learned.txt` is created by `fs_atomic::write_atomic`'s `ensure_directory()` (no explicit `create_dir_all`), is loadable by `view::load_rules` (suffix filter `.rules`/`.txt`, `.bak` siblings excluded, lexical/numeric-prefix order), and `classify` scans rules in reverse so the newest learned rule wins; the file only grows (D10 dedupes exact lines only).
- [developer|reviewer] Wire fact: `ErrorReason::Other(s)` renders `code` as the literal `s`. T3's cycle 2 added a THIRD code beyond D6's two: `invalid-parameter` (a parameter carrying a line break; reachable via `append_override`'s `CodecError`, previously mis-reported as `io`), documented in core-protocol.md's error section. Decision I2 below.
- [reviewer] `refine_work` scratch parents (`test-scratch-refine-work`, `test-scratch-set-category-lifecycle`, port base 42001) still lack the `p<pid>` segment T2 introduced — same issue-#11 mechanism, folded into T9. T4's lifecycle test must pick a different port base and its own module-private parent (`test-scratch-annotation-lifecycle`).
- [developer] INCIDENT (cycle 2, disclosed): a stray `cargo fmt` reformatted every workspace file. Recovery was verified by the orchestrator: `git status` shows only the five T3 paths, `git diff --stat` shows only main.rs (42 lines: the 5-line-per-site D5 wiring + doc), mod.rs (1 line), core-protocol.md (7 lines: one paragraph); `cargo fmt --check` lists `refine_work.rs` among the un-formatted files, i.e. the house style survived. Gate re-run after recovery: 501 passed / 0 failed.

## Decision log (implementation)
| I2 | Map a malformed user parameter to `ErrorReason::Other("invalid-parameter")` instead of `io`, and delete the unreachable `i64::try_from` overflow branch in `RefineWork` | Reviewer proved the codec path is reachable from the wire (`set-category` with a CR/LF `reason` answered `code: io`); `io` is documented as "a file could not be read or written", and the overflow branch would have reported `io` AFTER the override was already written (a half-applied command with a misleading code). D6 is silent on this case, so the choice is the orchestrator's; the code is documented in core-protocol.md in the same commit (rule 6) | agent | JUSTIFIED |

## Implementation handoff — T4 (6.3: `list-pending` + `confirm-annotation`, R002; + issue #9 fixtures)
- Files (per brief): `core/src/technical/store_sidefiles.rs` (`ReplaceOutcome`, `replace_annotation`, `last_wins_annotations`, shared `render_annotation_line`/`append_rendered_line` helpers reused by `append_annotation`); `core/src/protocol/annotation_work.rs` NEW (`AnnotationWork`: list-pending fold→filter→sort→payload; confirm link→0.9+ref / reject→empty+0.0; `unknown-annotation`/`unknown-transaction` refusals); `core/src/protocol/mod.rs`; `core/src/protocol/refine_work.rs` (fallback widened to `Box<dyn interpret::Work>`, `new<F: Work + 'static>` — deviation, see I3); `core/src/main.rs` (chain at both sites + docs); `core/tests/annotation_lifecycle.rs` NEW (process test, port base 42011); `core/tests/transport_lifecycle.rs` (child A pin now `"error:import|result"`); `core/tests/import_lifecycle.rs` (`annotations >= 10`, `linked == 1` exact, store read-back); `cli/tests/cli_lifecycle.rs` (same counter widening — predicted side effect on T2's test); `core/src/technical/mbox.rs` + `mail_annotate.rs` (fixture-count assertions 8→9, 9→10; test hunks only); `testdata/generate.py` + `testdata/mail_paypal.mbox` (issue #9: January REWE receipt −3999 @ 2024-01-05, paypal mbox only); `doc/architecture/core-protocol.md` (draft note replaced, 4 test-example markers, `unknown-annotation` paragraph).
- Numbers (implementer + reviewer re-ran per-suite): proto 35, core-lib 415 (9 annotation_work + 14 store_sidefiles + flush-arm), import 4, transport 4, set-category 1, annotation-lifecycle 1, bins 4, cli 43+6 — all ok. Determinism: `generate.py` twice → byte-identical and reproduces the tree (sha256); `testdata/` diff = generate.py + mail_paypal.mbox only; `transactions.csv` byte-identical; exactly one `;-3999;` row (unique single-candidate link → Linked 0.9).

## Findings appended (T4)
- [cycle-1 REQUEST_CHANGES] [BLOCKER→cycle 2] The two NEW files (`annotation_work.rs`, `annotation_lifecycle.rs`) are rustfmt-formatted while the whole repo is deliberately non-rustfmt (reviewer verified: both pass `rustfmt --edition 2024 --check`; adjacent modules fail it). T3 precedent: new `refine_work.rs` shipped in house style. Turbofish convention (`Vec::<T>`/`Option::<T>`) also violated inside the new files. Convert both to house style in cycle 2. RULE FROM NOW ON: never run `cargo fmt` in this run (second fmt accident, restored by the developer; orchestrator verified scope via `git status`/`git diff --stat` before review).
- [minor→FIXED by orchestrator] `last_wins_annotations(rows: &Vec::<Annotation>)` widened to `rows: &[Annotation]` (the pinned plan signature) before the T4 commit; core-lib 415 green after.
- [minor, plan gap] The plan's T4 Files list omits `refine_work.rs`, yet the pinned chain requires the fallback widened (T3's concrete `AnalysisWork` field can't accept `AnnotationWork`). `Box<dyn interpret::Work>` is the minimal sound fix; T3 behavior pinned green by reviewer re-runs. See I3.
- [reviewer-confirmed non-issues] `replace_annotation` does NOT reuse `append_annotation`'s base-id skip (base-match on LAST row, append-only last-wins); shared render helpers preserve `append_annotation` byte behavior; D8 filter exact (`ref.is_empty() && confidence == CONF_PENDING`), sorted, corrupt line→one warn; doc test-example markers pinned by the codec doc-pin test (proto 35 green); relink legal; Skipped→result+bytes-unchanged; unknown→fail+whole-dir snapshot unchanged; mbox/mail_annotate diffs test-hunks only; link.rs/view.rs untouched; transport child-A pin exact-equality, WiredNowhere uses in transport.rs intact; cli counters widened per T2's own comment (`>=10`, exact `linked == 1`), nothing relaxed; hygiene `find . -name 'test-scratch*'` (deeper, no target) empty.

## Decision log (implementation)
| I3 | `RefineWork`'s fallback field is `Box<dyn interpret::Work>` (`new<F: interpret::Work + 'static>`) | (a) keep concrete `AnalysisWork`; (b) enum of fallbacks; (c) `Box<dyn Work>` | (a) cannot accept `AnnotationWork` at all; (b) machinery without need; (c) minimal, preserves T3 semantics exactly (set-category tests green) | plan Files list omitted `refine_work.rs` — plan gap, recorded; the chain compiles at both sites |

## Decision log (implementation)
| I4 | The workspace adopts plain rustfmt (default settings, edition 2024) as THE formatting; the historical non-rustfmt "house style" is retired | (a) keep house style, restyle new files; (b) switch to rustfmt globally | user: custom formatting was never requested; the mixed-format detour is not worth the churn | T4 committed with mixed formatting; FOLLOW-UP commit runs `cargo fmt --all` across the workspace and adds an AGENTS.md note pinning rustfmt; `cargo fmt` is now CORRECT to run (it was the earlier accidents' tool only because the standard was then house style); future tasks: stage the reformat commit separately from task commits |

### Follow-up commit c7d9fd8 — workspace reformat (user decision I4)
- `cargo fmt --all` across the whole workspace (54 files), AGENTS.md pins rustfmt (default settings, edition 2024) as THE formatting; reformat commits stay separate from task commits.
- Two forced adjustments rode this commit: the transport flush-latch SOURCE-SCAN test now scans formatting-agnostically (same pinning intent: Err arm within two lines of the flush call, latch within two lines of the arm opener); the dead `exists` test helper in annotation_work.rs was removed.
- Gate at this commit: `cargo fmt --all -- --check` clean; workspace cargo test 488 passed / 0 failed / 0 warnings.
- EFFECT ON ALL LATER TASKS: the tree is rustfmt-clean; task briefs replace the "non-rustfmt house style" instruction with "format with cargo fmt --all before finishing; commit must keep cargo fmt --check clean". Turbofish convention (plan §style) unchanged.

## Findings appended (T9-cycle-1, verdict REQUEST_CHANGES)
- [BLOCKER|HIGH] `import_work.rs scratch/scratch_release`: parent-level race — `scratch()` swallows ENOENT and runs on with a missing dir when a sibling's empty-check-then-rm of the transiently-empty `p<pid>` root races its `create_dir_all`; reviewer reproduced 2 failures in 6 genuinely-overlapping concurrent rounds (separate CARGO_TARGET_DIRs!). Fix: robust creation (bounded retry loop like transport_cfg.rs:1039-1070, or fail-fast when the leaf is missing after create_dir_all) at ALL 19 sites; plus a dead-pid sweep of sibling `p<pid>` dirs at scratch() entry (also reclaims crash residue — the hygiene gate otherwise stays broken until manual rm; reviewer-verified residue).
- [moderate] lifecycle `free_port`: OS-assigned port not checked against DEFAULT_PORT 47623 (inside this host's 32768-60999 range — the new comment's claim is false); adopt transport.rs's `port != DEFAULT_PORT` retry.
- [info] GATE HARNESS LESSON: two concurrent `cargo test --workspace` in ONE target dir serialize behind the build lock — the concurrent gate MUST use separate CARGO_TARGET_DIRs to measure real overlap (implementer's "instrumented overlap" run was same-target — invalid).

## Implementation handoff — T9 (issue #11: concurrency-safe test suite)
- 22 files (all test-only except mail_annotate's temp name): p<pid> segments under EVERY module-private scratch parent (18 modules + 4 lifecycle tests + the three T2 sites extended in cycle 2, deviation ACCEPTED — they are #11 sites too, test-only); helper pair `create_scratch_dir` (sweep -> <=5 bounded create attempts with leaf VERIFY -> fail-loud panic) + `sweep_dead_scratch_segments` (/proc-liveness-checked, whole-name `p<digits>` only, own pid skipped, no-/proc no-op) at 24 creation sites; OS-assigned `free_port` with bounded `!= transport_cfg::DEFAULT_PORT` retry in all FIVE lifecycle files (cli_lifecycle's retry added in the fix-up); honest probe-TOCTOU comments (the cycle-1 texts claimed the race was gone — reviewer measured 7/600 same-port hand-offs, comments now say RARE-but-present, RESIDUAL recorded for a follow-up issue).
- mail_annotate (production, allowed by A3): `phin-invoice-<hash16>-p<pid>.pdf`; docs+test updated; TEMP_FILE_LOCK kept.
- Gates (reviewer-measured): serial 515/0, 0 warnings; 3+1 rounds x 2 TRULY-overlapping concurrent workspace runs (separate CARGO_TARGET_DIRs, per-binary overlap proven) all 515/0; per-binary concurrent pairs of all 5 lifecycle binaries x3 green; hygiene find empty after serial AND concurrent; fmt clean. Orchestrator re-ran one concurrent pair after the fix-up: both exit 0, 15/15 ok-targets each, hygiene 0.
- CYCLE LOG: cycle 1 REQUEST_CHANGES (import_work parent race 2/6 flake reproduced; DEFAULT_PORT gap; residue; target-dir gate lesson) -> cycle 2 APPROVE (reviewer's own gates above).

## Findings appended (T9 residuals -> follow-up issue)
- [residual] bind(:0) probe -> daemon-bind window: two concurrent runs can still be handed the same ephemeral port (measured 7/600 probes). Not #11's mechanism (fixed-base collisions ARE gone) — file as a follow-up GitHub issue (fix: bounded daemon-bind retry, or hold the probe socket open across the bind).

## Implementation handoff — T10 (A4: detached daemon stdio)
- core/src/technical/transport.rs `SpawnByArgv::start`: `Stdio::null()` on all three child streams + type doc stating the defect; doc sentence in core-protocol.md discovery step 3 and architecture.md:249 (rule 6, A4-authorized); cli/tests/cli_lifecycle.rs new `t10_a_piped_cli_stdout_drains_though_a_spawned_daemon_lives` (spawn path via free_port, piped stdout, reader thread + recv_timeout(3 s), bounded try_wait, exit-0 + rendering assertions, daemon shutdown + lock + cleanup on every path).
- ANTI-FAKE PROOF: fix removed → test FAILED in 3.51 s (both implementer and reviewer independently); fix restored → green.
- Gates (implementer + reviewer): workspace 15/15 ok-targets, 0 warnings; proto 35; cli 43+7; fmt clean; hygiene clean.
- CYCLE LOG: cycle 1 APPROVE (no findings beyond infos).

## Implementation handoff — T5 (6.4: TUI plain terminal REPL)
- tui/{Cargo.toml (deps cli+proto; dev-dep core — internal edges only), src/lib.rs, src/model.rs (SessionModel/handle_line/CommandRunner BY-VALUE (A5)/split_words), src/main.rs (thin REPL; D11 two startup flags, defaults keep REPL alive, else exit 2; Daemon runner drops client on Lost/Ended → reopen before next command), tests/tui_lifecycle.rs (8 scripted model tests w/ doc-example import session + 1 process test, per-T9 scratch/port machinery)}.
- Disclosed decisions accepted in review: Ended → `ended: daemon shut down` + client drop; one out-entry per event (multi-line analyze block stays ONE entry, pinned); usage error → complaint + full usage table; only BARE exit/quit ends the REPL (`exit now` → unknown-verb usage, alive); reopen-on-lost scripted half + code-reviewed main::Daemon (failed reopen → lost: line, REPL alive, next line retries); stdin read-ERROR → exit 1 (EOF → 0 as pinned).
- Reviewer (cycle 1, APPROVE): verified no financial logic, render_event verbatim, D9 (exit keeps lock; shutdown verb ends daemon, lock gone; both pinned in process test), current fixture counters (added=14, linked never pinned there), D11 live-verified (bare invocation starts REPL with defaults; bad flag exit 2), T9 conventions, 18 suites green 0 warnings, fmt clean, hygiene clean.
- CYCLE LOG: cycle 1 APPROVE; nit (panic string `({status}` → `({status})`) applied by orchestrator pre-commit.

### A6 — T6 version fact (pre-verified by the orchestrator)
- `cargo add --dry-run` resolves eframe v0.38.0 / egui v0.38.0 (NOT the plan's 0.31 guess — the plan's own escape hatch applies: "cargo add takes the current compatible pick; record the resolved version"). `cargo add eframe egui -p gui` + `cargo build -p gui` on this machine: compiles in 44 s (dev profile), zero errors — plan rule 8's stop-condition NOT triggered; proceed with eframe.

## Implementation handoff — T6 (6.5: GUI egui model/view)
- gui/{Cargo.toml (cli/proto/serde_json + eframe/egui 0.38.0 per A6; NO core edge — D4), src/lib.rs, src/model.rs (headless UiModel/apply_event/Inputs/dispatch_requests, zero egui/eframe/I-O strings — grep-pinned test), src/view.rs (thin draw(&mut Ui,&UiModel,&mut Inputs)), src/main.rs (eframe 0.38 run_native + App::ui; D11 flags verbatim-mirrored from tui; EAGER open at startup → failure = status label, window opens; reopen on Lost/Ended; D9 no shutdown), tests/model_headless.rs (5 acceptance + tables-as-json; no window)}.
- Deviations (reviewer-verified TRUE): eframe 0.38 API (`App::ui`, `run_native`) supersedes the plan's outdated `run_native_app`; `draw` signature per 0.38 immediate mode with post-draw dispatch + request_repaint; Inputs gained `confirm_ref` (ConfirmTarget::Id needs the link id — without it a non-reject confirm is unconstructible) and dropped data_dir_field (startup flag, D11); empty required fields send NOTHING.
- Review (cycle 1 APPROVE, both nits non-actionable): model purity pinned; D4 edges only cli/proto/serde_json/egui/eframe; D9 shutdown only in comments; D11 startup functions byte-identical to tui; eager-open matches the plan's edge-case wording; Cargo.lock = pure eframe-graph additions.
- CYCLE LOG: cycle 1 APPROVE.

## Completion — all ten tasks DONE
- Final-state gate at completion (orchestrator): `cargo fmt --all -- --check` clean; serial `cargo test --workspace` 530/0; CONCURRENT pair with separate target dirs — both exit 0, 21/21 ok-targets each, zero FAILED, hygiene find clean (the #11 bar stays met at the final tree).
- Finding→Issue mapping: residual port-probe race (T9 reviewer findings 1-2) filed as GitHub issue #13; issue #11 closed by commit 01ee2f2 (`fixes #11`), issue #9 by 3a5876f, #1 by ec8de35, #6 by 191601c — all closings land with the push.
- Task→commit map: T7 ec8de35, T8 191601c, T1 38ce2e1, T2 b3743a5, T3 95d7793, T4 3a5876f, T9 01ee2f2, T10 48ba95e, T5 d739f62, T6 6e6440a; formatting standard c7d9fd8 (AGENTS.md, decision I4).
