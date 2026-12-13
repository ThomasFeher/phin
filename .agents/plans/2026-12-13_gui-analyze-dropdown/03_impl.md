---
type: plan-implementation-state
title: GUI analyze drop-down listing built-ins + plugin names — implementation state
---
# Implementation state
Plan: ./02_plan.md (overview; task briefs are 02_T<n>_<slug>.md; optional prototype briefs are 02_proto_<slug>.md)
Plan format: detailed-v2
VCS: git | branch: main | base: f502376483b838689efd5bed9ec5d956a2854acf | plan commit: c00dd48b8a42fb71c514276346f5a279e0ce0dc1

## Item state
| id | status (TODO | DOING | REVIEW | USER_REVIEW | DONE | BLOCKED(user-decision)) | cycles | commit (sha) | dsa (optional) |
|----|-------------------------------|--------|--------------|----------------|
| T1 | DONE                          | 1      | 7a0a60c8b118 | dev:01M9R1KG6YTW79KE4XX3F1RQRF/tasks:0; rev:01M9R2DBJ6DGMSNQV2NYH8XRR3/tasks:0 |
| T2 | DONE                          | 1      | ef5bc84e5937 | dev:01M9R2VYMYES8950HH7CMQ8NXY/tasks:0; rev:01M9R4QD5ZG021BDAJS0EYJ2YM/tasks:0 |
| T3 | DONE                          | 1      | f08b77426665 | dev:01M9R7XE4WYN91G077QKPT7YHB/tasks:0; rev:01M9R9FHCTDXZB4QH7ABTQKMKC/tasks:0 |
| T4 | DONE                          | 1      | 06b13af2e4fa | dev:01M9RAFCP0E42693TKDP8VJMXX/tasks:0 (gen3-6); rev:01M9RH577M8B78ZTKQHD1EJ32G/tasks:0 |

## Findings log (implementation)
- [developer] T2: CMD_ANALYSE is actually a private const (brief said "pub like CMD_ANALYSE" — new consts made pub per interfaces); plugin-analyse-response doc block is actually two lines (table+end), but the explicit single-fenced-line instruction was followed for the new markers — dev handoff, reviewer accepted
- [developer] T2: warning shape implemented as house shape `analysis plugin {name} reported: {text}` (matches ask_one) instead of brief sketch `"{name}: {text}"` — reviewer: intentional, satisfies "contains plugin name"
- [reviewer] T2 gate re-run: cargo test --workspace all ok (core lib 441); fmt clean; dispatch provably untouched (zero deletion lines in analysis_host diff) — reviewer run 01M9R4QD5ZG021BDAJS0EYJ2YM
- [reviewer] T3 gate re-run: cargo test --workspace green (core lib 446, 5 new list_analyses_* tests); fmt clean; diff additions-only 426/0 — decision-22 dispatch and refusal text byte-unchanged — reviewer run 01M9R9FHCTDXZB4QH7ABTQKMKC
- [reviewer] T3 info: `config: {issue:?}` is a 5th user-visible ConfigIssue rendering alongside the four config_issue_text renderers pinned by tests/tests/config_renderer_parity.rs — plan gap, brief pinned the text; reviewer suggests optional follow-up to unify, not part of this plan
- [reviewer] T3: cli cli_lifecycle t2_error_exit_of_an_unknown_analysis flake not reproducible (5x standalone + full workspace runs all ok) — pre-existing environment flake, not attributable to the diff
- [developer] T1: adding list-analyses also required updating the fifth positional test `appending_a_row_to_the_command_table_validates_the_new_command_with_no_other_change` (commands.rs) — its pins (documented 9→10, appended 10→11, archive position 9→10) shift because list-analyses took position 9 — dev handoff, verified by reviewer
- [reviewer] T1 gate re-run: cargo test --workspace all suites ok; cargo fmt --all -- --check clean — reviewer run 01M9R2DBJ6DGMSNQV2NYH8XRR3
- [reviewer] T2 low/cosmetic: plugin-protocol.md Versioning paragraph wraps mid-phrase across the inserted sentence — left as-is, renders fine

- [reviewer] T4 gate re-run: cargo test --workspace all 29 suites ok (gui model_headless 7/7 incl. new fold test); fmt clean; architecture.md diff = only the pinned sentence; corruption token absent; no new deps; fetch_analyses 1 def + 1 call — reviewer run 01M9RH577M8B78ZTKQHD1EJ32G
- [reviewer] T4 nits: view.ts section filters hardcode builtin/plugin literals (as pinned by brief Interfaces); empty plugin section shows header when no plugins (as pinned) — none required
- [orchestrator] T4 run instability: local model emitted malformed tool calls repeatedly (T4 dev gen1/gen2 sealed with zero work at 185/513 output tokens; orchestrator's own sends corrupted twice). Recovery: same-session follow-ups in small steps (gen3-6) completed the task; cycles still counted as 1 internal cycle — the corrupted seals produced no review-worthy change

## Decision log (implementation)
| # | decision | rationale | decider (agent\|user) | status |
|---|----------|-----------|------------------------|--------|
| I1 | T4 developer kept in the same durable run via small-step follow-ups instead of re-spawning, despite two corrupted no-op seals | sealed calls were not failed — same session survived and later generations produced clean work; re-spawn would have lost context | agent | JUSTIFIED |
| I2 | Reviewer given its three context parts via steer sends (brief, global context, handoff) | orchestrator's single large run payload emitted corrupt tokens; short sends landed cleanly | agent | JUSTIFIED |

## Plan amendments

## User review log (implementation)
<!-- No checkpoints in this plan (decision 4: user declined barriers). -->
