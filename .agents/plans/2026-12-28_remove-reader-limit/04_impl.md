---
type: plan-implementation-state
title: Remove the transport reader limit (issue #27) — implementation state
---
# Implementation state
Plan: ./03_plan.md (overview; task briefs are 03_plan_T<n>_<slug>.md; optional prototype briefs are 03_plan_P<n>_<slug>.md)
Plan format: detailed-v4
VCS: git | branch: main | base: 7841552cafd0996bc3db976ef0952b8de5c35cc3 | plan docs: committed (source: AGENTS.md:33 "Commit `.agents/plans/` plan documents with the implementation.") | plan commit: this commit

## Item state
| id | status (TODO | DOING | REVIEW | USER_REVIEW | DONE | BLOCKED(user-decision)) | cycles | commit | dsa (optional) |
|----|-------------------------------|--------|--------------|----------------|------|
| T1 | DONE | 1 | this commit | dev:01MAYFP70VH94PXBWD1VNQZ5MM/dev-t1; rev:01MAYH2JH60WAHZVCD52ACH65R/rev-t1 |

## Findings log (implementation)
- [developer] plan-internal contradiction: step 8's draft doc wording ("The former 65 536-byte bound …") would violate T1's own acceptance gate (`grep -n "65 536\|65536\|65_536" doc/architecture/core-protocol.md` → zero hits); resolved for the mechanical gate — the doc now says "64 KiB" (= 65 536 bytes exactly), claim (iii) kept in substance — source: dev handoff Notes (cycle 1) + 03_plan_T1 step 8 vs Tests/acceptance
- [developer] repro measured at HEAD: 400-row store, one consistent data-dir, release build exit 0 in 2.7 s with a 93,794-byte frame carrying 400 unique transaction ids (issue said ~93,827 — same magnitude; the plan's UNVERIFIED risk is now measured); debug build also exit 0, 14.8 s (matches D3=A "tens of seconds" expectation) — source: dev handoff Success check
- [developer] minor cite drift: `refuse`'s `PendingFull` arm spans :1055-1064 (brief cited :1055-1063); removed in full, no other cite mismatched (ff0ba98 added plan docs only, so the 7841552 scout cites hold) — source: dev handoff Notes
- [developer] diff is pure deletion: 38 insertions / 310 deletions, all insertions doc/comment; only the two intended files modified; nothing staged/committed — source: dev handoff
- [orchestrator] plan docs committed ff0ba98 before any implementation (committed mode, AGENTS.md:33); the brief's step-11 commit is owned by the orchestrator after review
- [reviewer] VERDICT APPROVE, zero findings — independently re-ran the full success check: `cargo fmt --all -- --check` exit 0; `cargo test --workspace` (one serial invocation) exit 0, 35 suites 784 passed / 0 failed (T15 tests, transport_lifecycle 6/6, import_lifecycle 5/5 ok; deleted cap test names absent; `#[test]` count 42→40, no new tests); repro (fresh 400-row store, one consistent data-dir, release build) exit 0 — 93,794-byte single-line frame (> old 65,536 limit), 400 unique transaction ids by count, stderr 0 bytes, zero `pending text exceeded`; both acceptance greps zero-hit; steps 1-9 of the brief verified against the diff — source: rev:01MAYH2JH60WAHZVCD52ACH65R/rev-t1 handoff
- [reviewer] reviewer confirmed amendment C1 wording: the literal "65 536-byte" remaining in transport.rs module-doc bullet (a) is correct per step 6 (the `.rs` grep gate does not forbid it); core-protocol.md's "64 KiB" keeps claim (iii)'s substance with the zero-hit grep satisfied
- [reviewer] PRE-EXISTING repro gotcha (not a regression, daemon lifecycle out of scope): the spawned repro daemon outlives the CLI exit (`--idle-timeout=900`) and keeps port 47998 bound — a re-run must free the port first or the handshake times out; both dev and reviewer hit/cleaned this
- [reviewer] immaterial count drift: developer reported 38 ins / 310 del for transport.rs; actual combined two-file diff is 37/309

## Decision log (implementation)
| # | decision | rationale | decider (agent|user) | status (JUSTIFIED | NEEDS_USER resolved) |
|---|----------|-----------|------------------------|-------------------------------------------|
| I1 | step 8 draft resolved to the "64 KiB" wording — the mechanical acceptance grep wins over the illustrative draft | the plan was internally contradictory (draft literal fails T1's own zero-hit grep gate); 64 KiB = 65 536 bytes exactly so claim (iii) is kept; the draft itself says "adjust for fit, keep claims exact"; spec Q4 pins the acceptance set | developer (resolution) / orchestrator (ratified) | JUSTIFIED |

## Plan amendments
### C1 - T1: step 8 draft wording amended to "64 KiB" (cycle 1)
- What changed: the draft-shape sentence in step 8 of 03_plan_T1_remove-reader-limit.md now reads "The former 64 KiB bound was a resource limit of this transport, not a rule of the protocol, and is removed (issue #27)." (was "65 536-byte"), with a bracketed amendment note.
- Reason: the draft literal would violate T1's own acceptance gate (`grep -n "65 536\|65536\|65_536" doc/architecture/core-protocol.md` → zero hits); 64 KiB = 65 536 bytes exactly, so claim (iii) is kept verbatim in substance; the draft explicitly granted "adjust for fit, keep claims exact".
- Source: developer handoff Notes (cycle 1, dev:01MAYFP70VH94PXBWD1VNQZ5MM/dev-t1); 03_plan_T1 step 8 vs Tests/acceptance criteria.
- Decider: developer resolved, orchestrator ratified (mechanical gate is binding; spec Q4 acceptance set is fixed). Logged as decision I1.

## User review log (implementation)
<!-- append-only. The newest `pending` entry is the review packet shown on resume. -->
<!-- This plan has no checkpoints (Timeline: task rows only; no-checkpoints ratified at the gate, D2=A); section intentionally empty. -->