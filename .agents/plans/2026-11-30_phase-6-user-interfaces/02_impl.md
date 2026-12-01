# Implementation state
Plan: ./01_plan.md (read-only, never edit)
Plan format: detailed-v1
VCS: git | branch: main | base: 3a03a607dbccb1a665f3f8997e81fe6a2fa54ce3 | plan commit: ba92c19 (this file's edits are carried by later task commits)

## Item state
| id | status (TODO | DOING | REVIEW | DONE | BLOCKED(user-decision)) | cycles | commit (sha) |
|----|-------------------------------|--------|--------------|
| T1 | DOING | 1 | |
| T2 | TODO | 0 | |
| T3 | TODO | 0 | |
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
