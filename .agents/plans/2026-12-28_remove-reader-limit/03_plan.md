---
type: plan-overview
title: Remove the transport reader limit (issue #27)
---
Spec: [00_spec.md](./00_spec.md)
Research: [01_research.md](./01_research.md) · Decisions: [02_decisions.md](./02_decisions.md)
# Plan
Date: 2026-12-28
Goal: Make the transport deliver result frames of any legitimate size — remove PENDING_MAX_BYTES at both reader sites, delete the now-dead cap machinery and cap tests, rewrite the interface doc's bound paragraph.
Plan format: detailed-v4
Plan status: ready

## At a glance

**User-facing changes**
- Large results no longer lose the connection: `phin-cli --data-dir=<store> list-unclassified` on a store with a few hundred unclassified transactions (result frame ~93 KiB) exits 0 and prints the FULL listing. Before: exit 1 with `phin: pending text exceeded 65536 bytes without a line end (65537 bytes)`.
- GUI: after analyzing a comparable store, the "assign categories" window shows the unclassified entries instead of the false "nothing unclassified", and the status no longer shows `lost: pending text exceeded …` (the listing arrives, `assign.entries` fills).
- TUI: same failure class removed (it shares the CLI transport client).
- No entry-point changes: no new commands, flags, or screens; the wire format is unchanged.

**Architectural changes**
- `core/src/technical/transport.rs`: removes `PENDING_MAX_BYTES` and both enforcement checks (`StreamText::read_text` :541-551, handshake `read_answer_line` :1659-1661) plus the now-unreachable handshake cap machinery (`AnswerLine::TooLong`, `Attempt::PendingFull`, the `TooLong→PendingFull` wiring :1488-1490, the `refuse` arm :1055-1063) and the cap-only test helpers/tests. The pending buffer now grows to the peer's largest legitimate frame. `SessionFailure::NotAtEndpoint` and all 7 of its variants STAY (6 non-cap producers); no interface outside transport.rs changes.
- `doc/architecture/core-protocol.md`: the "Unknown input" size-bound paragraph (:481-485) is rewritten to state that frames / the pending buffer have NO maximum size (user decision Q3; discharges ground rule 6 of doc/implementation/plan.md).
- No breaking wire/protocol change, no protocol-version bump, no dependency change, no data/schema migration. No CLI/GUI/TUI/proto code changes — the GUI symptom disappears as a consequence of oversized frames arriving.

**Estimated size**
- ~50-150 production LOC changed (deletions and doc rewrites dominate; no new production code), high confidence (every site scout-verified at HEAD 7841552), 2 files, 1 task; plus ~240 test/helper lines removed. Per-row detail in the Timeline.

**User interactions**
- None - fully unattended (no checkpoints; ratified at the gate, D2=A). Longest unattended stretch: T1 (~50-150 production LOC, ~240 test lines removed) — the entire plan. You act only at the gate (D1-D4, now answered) and at acceptance afterwards (run the repro + the GUI check).

**Risks / UNVERIFIED**
- The issue's 93,827-byte frame measurement is unverified at HEAD; the repro run in the success check verifies it (the gate is exit 0 + full listing, not the exact byte count).
- The O(n²) terminator scan loses its "bounded by 65_536" premise — accepted at the gate (D3=A); the optimization is recorded as follow-up FU-1; a debug-build repro may take tens of seconds.
- After the two cap tests are deleted, NO test pins the unbounded reader behaviour — the tradeoff you accepted at spec Q2 (deletion over rewriting).

**Prerequisites**
- Rust toolchain + cargo (workspace builds as-is); `python3` for the issue's repro CSV generator.

## Context (applies to every task)
- Goal / success shape: the transport delivers result frames of any legitimate size; the issue's 400-row repro exits 0 with the full listing; the GUI assign-categories window shows entries; `cargo fmt --all -- --check` clean and `cargo test --workspace` passing.
- Non-goals (spec Q5, confirmed): chunking the list payload into per-item frames; merely raising the cap; GUI `lost:` visibility improvements (#21 territory); editing historical cap mentions in past plan documents (8 files, listed in research); touching the UTF-8 decode granularity (T15, fixed in `460acfe`); reworking the `Lost`/`Ended` drop-client convention.
- Architecture / conventions: transport is loopback-only and handshake-gated (nonce from the lock file) — the security envelope that makes an unbounded pending buffer acceptable in practice (spec Constraints). `proto::codec::Framing.partial` is unbounded by design (codec stays pure); its unboundedness is pinned at proto/src/codec.rs:662-696. transport.rs tests use long lowercase sentence-names (`a_`/`an_`/`the_`); all transport test helpers are `#[cfg(test)]`-inline; there is no shared test-utils crate. core-protocol.md records changes with "Fixed here (plan item X, accepted in Y)" markers; only fenced examples after `<!-- test-example id= -->` markers are machine-checked (proto/src/codec.rs:999).
- Build / test / lint commands: `cargo fmt --all` (then `cargo fmt --all -- --check` must be clean); `cargo test --workspace` — run SERIALLY, never two cargo-test invocations at once (AGENTS.md: daemon lifecycle / plugin-contract tests race on shared fixtures).
- Environment facts: HEAD `7841552` (clean tree except the untracked plan dir); every line cite in this plan was scout-verified at that HEAD (research S1/S5); the cap and the one-byte reads both originate in commit `6d16e8f`.
- Global decisions: spec Q1 — cap removed at BOTH reader sites, constant gone entirely; spec Q2 — the two cap tests are DELETED, not rewritten; spec Q3 — core-protocol.md:481-485 rewritten to state the unbounded behaviour; spec Q4 — acceptance set is exactly {issue repro, GUI observable, fmt/test gates}, nothing added; spec Q5 — non-goals confirmed. Gate-resolved: D1=A (one-byte reads STAY; module-doc sentence rewritten), D2=A (no checkpoints — ratified), D3=A (O(n²) scan ACCEPTED; follow-up optimization task recorded, see Follow-ups), D4=A (T1 stays one task).
- Definitions: a task = one deliverable with one success-check gate and one fresh-reviewer gate; the brief = this section plus one task file; the Timeline row order is the execution schedule.

## Timeline
| id | kind | title | depends on | files | success check / user test | size | notes |
|----|------|-------|------------|-------|---------------------------|------|-------|
| T1 | task | [T1 - Remove the transport reader limit](./03_plan_T1_remove-reader-limit.md) | - | core/src/technical/transport.rs, doc/architecture/core-protocol.md | `cargo fmt --all -- --check` clean; `cargo test --workspace` passes (serial); the issue's 400-row repro exits 0 with the full listing | 2 files; ~50-150 prod LOC + ~240 test lines removed; brief ≈3.5k tokens (over the 1,600 signal; D4=A ratified) | - |
| T2 | task | [T2 - Scan the pending terminator once per byte](./03_plan_T2_scan-offset.md) | T1 | core/src/technical/transport.rs | `cargo fmt --all -- --check` clean; `cargo test --workspace` passes (serial, incl. the one new long-frame test); the 400-row repro exits 0 with the full listing at the non-scan floor wall time (scout baseline: debug 14.43 s → ~2.7 s, release 2.82 s → ~0.7 s) | 1 file; ~10-40 prod LOC + 1 named test | amendment C2; FU-1 pulled forward by the user (decisions I2/I3) |
| T3 | task | [T3 - Make the assign-window entries human-readable and the pane usable](./03_plan_T3_assign-window.md) | - | gui/src/view.rs | `cargo fmt --all -- --check` clean; `cargo test --workspace` passes (serial, count unchanged 785/0); user visual check: descriptions visible in the rows + taller entries pane | 1 file; ~5-15 LOC; no new tests | amendment C3; user-approved scope expansion (I4); scout-gui2 cites; visual acceptance post-commit |
| T4 | task | [T4 - Floor the assign-window content height](./03_plan_T4_assign-window-height.md) | T3 | gui/src/view.rs | `cargo fmt --all -- --check` clean; `cargo test --workspace` passes (serial, count unchanged 785/0); user visual re-check: window opens ~589 px tall with a ~500 px scrollable entries pane | 1 file; +1 line; no new tests | follow-up to user-reported T3 (I5); headless-verified vs egui 0.38 area.rs:739; visual acceptance post-commit |
| T5 | task | [T5 - Actually make the entries pane tall](./03_plan_T5_assign-pane-height.md) | T4 | gui/src/view.rs | `cargo fmt --all -- --check` clean; `cargo test --workspace` passes (serial, count unchanged 785/0); user visual re-check: entries pane ~520 px tall (~9-13 rows, was 3-4), window fits the viewport | 1 file; 2 edits (horizontal→horizontal_top + set_max_width 400); no new tests | follow-up to T4 (I6); faithful-harness-verified by scout-t5 on the REAL code; the 20 px horizontal band was the cap |
| T6 | task | [T6 - Document the egui GUI layout gotchas in AGENTS.md](./03_plan_T6_agents-gui-note.md) | T5 | AGENTS.md | `git diff --name-only` → AGENTS.md only; the new section is well-formed + both gotchas/fixes accurate; `cargo fmt --all -- --check` clean | 1 file; docs-only; no code, no tests | persistence reflection (user-accepted; amendment C4); the egui gotchas learned across T4/T5 |

## Findings log (planning)
- [scout S5] HEAD = 7841552, clean tree; spec scan is the current HEAD — zero material citation drift (minor range corrections in research §HEAD state)
- [scout S1] `PENDING_MAX_BYTES` @ transport.rs:257; site 1 check :541-551 (message :548); site 2 check :1659-1661 → `AnswerLine::TooLong` :1660
- [scout S1] `AnswerLine::TooLong` constructed only :1660, matched only :1488; `Attempt::PendingFull` produced only :1489, consumed only :1055-1063 → both fully dead after removal; `SessionFailure::NotAtEndpoint` keeps 6 non-cap producers (stays); `failure_text` @ cli/src/session.rs:380 is exhaustive over SessionFailure (variant set unchanged → no edit)
- [scout S1/S2] cap-only helpers `StreamerSpec` :4589-4597, `StreamingPeerJob` :4603-4607, `streamer_work` :4610-4655, `start_streaming_peer` :4658-4678 — users are ONLY the two cap tests; `reader_over` :4916-4929 and `SplitLinePeerJob` family :4844-4910 survive (T15 tests :4932/:4993 use them)
- [scout S1/S2] "pending text exceeded" has zero assertions anywhere; the cli :504/:561 and gui model_headless :276-279 pins are generic Lost conventions, not cap pins; no test mentions `TooLong`
- [scout S3] core-protocol.md `## Unknown input` :473; bound paragraph :481-485 (end of file) verbatim in research; no fenced examples in the section → prose rewrite cannot trip the codec doc-as-test pin; ONLY size bound in any doc outside .agents/plans/ (exhaustive grep); ground rules 6/7 @ doc/implementation/plan.md:30-35 verbatim
- [scout S4] module-doc bullet (a) :138-142 + sentence (b) :161-164 verbatim; T15 rationale = dead test clause + decision-39 deadline clause; reads are 1-byte (:489-490, :1641-1642), deadline re-armed per read (:479-488); terminator scan :552 after every read → O(n²) per frame, previously accepted "bounded by 65_536" (2026-12-15 03_impl.md:55)
- [scout S4] stale "plan 3.4 pending BUDGET" comment :4683-4686 cites a budget that never existed (interpret.rs git history empty); :4757 "4096 OVER" vs 73_728 (= +8_192) mismatch real; both originate in 6d16e8f; both die with the deleted tests
- [scout S4] spec's reference list omits concept refs :83-84 ("and capped"), :4620, :4758, :4763 — the first survives (doc pass), the rest die with deleted code
- [scout S4] spec open item settled: the interpret.rs "65_536-LINE pending BUDGET" never existed in that file's history (`git log -S` empty)

## Decision log (final — rewritten from the resolved queue)
| # | decision | rationale | decider (agent\|user) | status (JUSTIFIED \| NEEDS_USER resolved) |
|---|----------|-----------|------------------------|-------------------------------------------|
| D1 | one-byte reads: KEEP (A) — widening rejected | user answered A (per recommendation): the issue asks cap removal only; widening reopens the accepted decision-39/T15 design; module-doc sentence (b) rewritten without the dead test clause | user | JUSTIFIED-from-queue |
| D2 | no checkpoints — JUSTIFIED rationale ratified | user answered A: single mechanical task with a crisp success check; acceptance = repro + GUI check; the fresh-reviewer gate covers the diff | user | JUSTIFIED-from-queue |
| D3 | O(n²) terminator scan: ACCEPT (A); follow-up optimization task to be created later | user answered "A, but note down to create a follow-up task to improve performance later": minimal fix now (issue wants no new machinery); the optimization is recorded in Follow-ups and the T1 commit body, to be created as its own task/plan later | user | JUSTIFIED-from-queue |
| D4 | T1 stays ONE task despite the oversized brief (ratified) | user answered A: one deliverable/success check/reviewer gate; ground rule 6 binds the doc rewrite; a same-file split serialises | user | JUSTIFIED-from-queue |
| Q1-Q5 | spec-clarification decisions (both sites / delete tests / rewrite paragraph / acceptance set / non-goals) | user answers recorded in 00_spec.md | user | JUSTIFIED (settled in spec) |

## Follow-ups (recorded at the gate)
- FU-1 (from D3, user): optimize the transport terminator scan — transport.rs:552 scans the whole pending buffer after every 1-byte read (O(n²) per frame; previously accepted "bounded by 65_536"). Candidate shape from research: track a scan offset so each byte is scanned once (a `\n` delimiter cannot span reads) → O(n) total, plus one named test. CREATE as a follow-up task/plan after this fix lands; noted in the T1 commit body.

## Coverage check
| requirement / user goal | task(s) | how verified |
|-------------------------|---------|--------------|
| Frames > 64 KiB arrive intact; connection no longer dropped (spec Goal) | T1 | issue repro exits 0 with the full listing (success check) |
| CLI repro: 400-row store → `list-unclassified` exit 0, full listing (spec Desired behavior / Acceptance) | T1 | success check runs the issue's repro verbatim |
| GUI "assign categories" shows entries; false "nothing unclassified" gone (spec Acceptance) | T1 (consequence — transport-only fix) | user acceptance after implement: analyze a comparable store, open assign-categories |
| Cap removed at BOTH reader sites; constant gone entirely (spec Q1) | T1 | grep `PENDING_MAX_BYTES` → zero hits; workspace compiles without it |
| Both cap tests deleted, not rewritten (spec Q2) | T1 | both test names absent; suite passes with no new tests |
| core-protocol.md bound paragraph rewritten (spec Q3; ground rule 6) | T1 | diff shows the rewrite at :481-485; codec doc-example test still passes |
| Module doc + every PENDING_MAX_BYTES reference updated (issue mandate) | T1 | greps in the success check + reviewer focus list |
| fmt + workspace tests clean (repo gates) | T1 | `cargo fmt --all -- --check`; `cargo test --workspace` (serial) |
| Non-goals respected (spec Q5) | T1 (Out of scope) | reviewer checks no chunking / cap raise / GUI-lost / historical-doc / decode-granularity / Lost-Ended changes |
| One-byte-read scope (spec open assumption) | T1 (step 6) | gate answered D1=A; step 6 pins the keep shape |
| O(n²) scan consequence (research S4) | T1 (step 9, edge cases) | gate answered D3=A; doc note in bullet (a); optimization recorded in Follow-ups (FU-1) |

## Handoff
Status: ready
Next: ./04_impl.md