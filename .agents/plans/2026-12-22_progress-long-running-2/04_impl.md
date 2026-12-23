---
type: plan-implementation-state
title: Progress for long-running commands (issue #21) — implementation state
---
# Implementation state
Plan: ./03_plan.md (overview; task briefs are 03_plan_T<n>_<slug>.md; no prototype briefs in this plan)
Plan format: detailed-v3
VCS: git | branch: main | base: 0260bf64fcfb68200aae681874dd4a81ccf7ea69 | plan commit: 349f8eb

## Item state
| id | status (TODO | DOING | REVIEW | USER_REVIEW | DONE | BLOCKED(user-decision)) | cycles | commit (sha) | dsa (optional) |
|----|-------------------------------|--------|--------------|----------------|
| T1 | DONE | 1 | 1fd8833 | dev:01MAHE528VM76VJBKVA7BADVKB/dev-t1; rev:01MAHH2Y1W1A302800FCQQF29N/rev-t1 |
| T2 | REVIEW | 1 | | dev:01MAHJAGAXRNHNGW47Q6TJSZR5/dev-t2; rev:01MAHN006D237FGD43VJZC8B4K/rev-t2 |
| T3 | TODO | 0 | | |
| T4 | TODO | 0 | | |
| T5 | TODO | 0 | | |
| T6 | TODO | 0 | | |
| T7 | TODO | 0 | | |

<!-- Checkpoint B1 (kind: review, ref T4, position after T4) is a user barrier on the T4 row; no separate row. -->

## Findings log (implementation)
- [developer] T2: brief internal contradiction (step 3 "every ~2 MB when total unknown" vs step 4/edge-cases/acceptance "content_length None ⇒ milestone-only, no byte counters") — developer implemented the latter (majority + pinned acceptance); 2 MB fallback left dead deliberately — source: dev-t2 handoff
- [developer] T2 extensions beyond pinned interfaces: `PhaseStream::progress_with_unit` (T1 `progress` delegates, pins untouched); `ureq_fetch` now `pub(crate)` and production `classifier_for` routes through `ensure_model_with(…, &ureq_fetch)` because the text-only `ensure_model` adapter would drop byte events; `ensure_model` public signature preserved — source: dev-t2 handoff
- [reviewer] T1 APPROVE cycle 1: PhaseStream invariants + tree→scoring→tables→result ordering + OnceLock-once tree phase all implemented and test-pinned; diff confined to the 4 briefed core files; verified old pins pass unchanged (no [classifier] in those fixtures); seam and progress-before-error judged acceptable — source: rev-t1
- [reviewer] note for T4/T5: UI must tolerate progress frames before an `error` terminal (classifier-configured + unknown analysis name now emits tree/scoring progress before error) — source: rev-t1 finding 2
- [reviewer] note for T4/T5: scoring report can legitimately end done < total (blank texts unresolved; short encoder vectors); UI must not wait for done==total to close a phase — source: rev-t1 finding 3
- [reviewer] note: report TABLES phase is cancel-blind inside the table loop (pre-loop cancel check intact); pre-existing out-of-scope cancel-plumbing matter — source: rev-t1 finding 4
- [developer] brief's assumed pin churn for analysis_work pins (:2058-2076, :2154, :2795-2801, :2911-2918, :3437-3446/:3532-3557) does not occur: those fixture stores have no [classifier] configured, so tree/scoring phases legitimately don't exist and the pins pass unchanged (progress_of == [(1,1,"")] is now the byte-identical TABLES-phase frame) — source: T1 dev handoff, cargo test -p core green
- [developer] added test-only seam `AnalysisWork::classifier_encoder_test` (+ `PhaseStubEncoder`), pattern copied from existing `classifier_fetch_test`; needed for stub-model acceptance tests without a real model — source: T1 dev handoff (addition beyond pinned Interfaces list)
- [developer] interpretation: PhaseStream with total==0 answers Ok(()) silently (no later TotalPassed(0)); no T1 caller passes (done>0, total=0) — source: T1 dev handoff
- [developer] new (allowed) wire shape: classifier-configured + unknown analysis name now streams progress lines before the interpreter's error event (progress-before-terminal is doc-allowed) — source: T1 dev handoff

## Decision log (implementation)
| # | decision | rationale | decider (agent|user) | status (JUSTIFIED | NEEDS_USER resolved) |
|---|----------|-----------|-----------------------|------------------------------------------|
| 1 | Gate check passed: detailed-v3 plan accepted (frozen 00_spec.md, resolved 02_decisions.md, task index 1:1 with T1–T7 files, checkpoint B1 review after T4 references existing T4) | format gate per implement skill | orchestrator | JUSTIFIED |
| 2 | Untracked legacy directory `.agents/plans/2026-12-22_progress-long-running/` (00_task.md + 01_research.md only, abandoned pre-v3 attempt at same issue) is dirty OUTSIDE the plan dir | VCS pre-flight rule 4: must not sweep foreign changes into task commits; staging is path-scoped so risk is nil, but user must decide commit/stash/leave | user | NEEDS_USER resolved: user said "Leave as-is, it is obsolete and can be ignored" — directory left untouched, never staged |
| 3 | T1 dispatched to durable developer run (cycle 1) | task index order, T1 has no dependencies | orchestrator | JUSTIFIED |

## Plan amendments
### A1 - T2 (format ambiguity in brief)
The T2 brief's Files-section line for cli/src/render.rs is garbled about the byte-render format; the pinned example in brief step 6 is authoritative: `progress analyze 211/470 MiB model.safetensors` ("MiB" once after the counters). Dispatched T2 with that clarification; no plan-doc rewrite needed (step 6 already carries the literal). Decider: orchestrator, source: T2 brief internal text. Logged for the record.

## User review log (implementation)
