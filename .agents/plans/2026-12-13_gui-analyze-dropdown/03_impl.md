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
| T2 | REVIEW                        | 1      |              | dev:01M9R2VYMYES8950HH7CMQ8NXY/tasks:0; rev:01M9R4QD5ZG021BDAJS0EYJ2YM/tasks:0 |
| T3 | TODO                          | 0      |              |                |
| T4 | TODO                          | 0      |              |                |

## Findings log (implementation)
- [developer] adding list-analyses also required updating the fifth positional test `appending_a_row_to_the_command_table_validates_the_new_command_with_no_other_change` (commands.rs) — its pins (documented 9→10, appended 10→11, archive position 9→10) shift because list-analyses took position 9 — dev handoff, verified by reviewer
- [reviewer] T1 gate re-run: cargo test --workspace all suites ok; cargo fmt --all -- --check clean — reviewer run 01M9R2DBJ6DGMSNQV2NYH8XRR3

## Decision log (implementation)
| # | decision | rationale | decider (agent|user) | status (JUSTIFIED | NEEDS_USER resolved) |

## Plan amendments

## User review log (implementation)
<!-- No checkpoints in this plan (decision 4: user declined barriers). -->
