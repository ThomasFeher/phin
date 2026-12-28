---
type: plan-implementation-state
title: Sensible commit messages (issue #25) — implementation state
---
# Implementation state
Plan: ./03_plan.md (overview; task briefs are 03_plan_T<n>_<slug>.md; optional prototype briefs are 03_plan_P<n>_<slug>.md)
Plan format: detailed-v4
VCS: git | branch: commit_messages | base: c2592bc2b91d69976b7701e4eb213d3f04201534 | plan docs: committed (source: user pre-flight answer 2026-12-27; recorded in AGENTS.md `# Plan documents`) | plan commit: this commit

## Item state
| id | status (TODO | DOING | REVIEW | USER_REVIEW | DONE | BLOCKED(user-decision)) | cycles | commit | dsa (optional) |
|----|-------------------------------|--------|--------------|----------------|
| T1 | DONE | 1 | this commit | dev:01MAWWTVJ5R0C2APP2X90ZBX4E/t1-dev; rev:01MAWX6N49129945SJAHDEAS57/t1-rev |
| T2 | DONE | 1 | this commit | dev:01MAWXH78P6JEBKY7MNDEJZXBW/t2-dev; rev:01MAXXACMAW5SY91TDCAYE0FW1/t2-rev |
| T3 | TODO | 0 | | |
| T4 | TODO | 0 | | |

## Findings log (implementation)
- [orchestrator] dsa extension installed (npm:pi-durable-subagents 1.8.4); no maxRunning/maxWipPerOrigin override in ~/.pi/agent/settings.json; plan is a sequential chain (T1→T2→T3→T4, one writer at a time) so no host-wide concurrency config needed — ~/.pi/agent/settings.json:10
- [orchestrator] pre-flight: branch commit_messages @ c2592bc; only dirty path is the untracked plan dir itself (expected under either mode); core.hooksPath unset; AGENTS.md contains no .agents/plans/ statement; .gitignore does not ignore .agents/plans/ (git check-ignore rc=1) — git status/check-ignore/ls-files
- [orchestrator] commit-message style precedent for pre-T1 bookkeeping commits: `plan: <desc> (issue #N; ...)` (209702d, e8ed2a4) and `agents: <desc> (T<n>, issue #N; ...)` (55d41af) — git log --oneline; T1's own commit switches to the new convention per the T1 brief success check (`docs: T1: document commit message convention`)
- [orchestrator] user pre-flight answer 2026-12-27: mode=committed + persist in AGENTS.md; line appended under new `# Plan documents` section: "Commit `.agents/plans/` plan documents with the implementation." — AGENTS.md (this run)
- [orchestrator] pre-flight commits: plan dir `375ed59` (9 files incl. 04_impl.md; header `plan commit: this commit`), AGENTS.md recording `66abeeb`; tree clean after both — git log
- [orchestrator] post-plan drift (benign, no amendment): AGENTS.md gained `# Plan documents` at end in 66abeeb → 21 lines; brief line refs 1-17 and T1 insertion point (between `# Formatting` and `# Concurrency`) unaffected; noted in T1 developer dispatch — git log / read AGENTS.md
- [orchestrator] edit-tool anomaly: first AGENTS.md edit reported success but did not land on disk (verified via read+bash); retry landed and was disk-verified before commit — bash tail/git status
- [developer] T1 cycle 1 handoff Status OK: AGENTS.md +12 (new `# Commit messages` section, 9 bullets, between `# Formatting` and `# Concurrency`); plan.md rule 7 deleted, old rule 8 renumbered → 7 two-line form kept; all 7 brief assertions pass; nothing committed/staged — handoff + git status/diff --stat verified by orchestrator
- [developer] reported deviation (not silent): brief's counter-example "390-char aee97dd" measures 392 chars (`git log -1 --format='%s' aee97dd | wc -c`); AGENTS.md states 392 (true value) — orchestrator accepts measured value; no plan amendment (trivial numeric detail, developer-reported)
- [developer] D3 consistency: 02_decisions.md D3 `Answer: C` matches brief's pinned D3-C; the entry's Recommendation line is pre-gate text (A) — no contradiction — handoff note
- [orchestrator] tree at review time: 3 dirty files — AGENTS.md (+12), doc/implementation/plan.md (3), 04_impl.md (orchestrator state, not T1 deliverable) — git status/diff --stat
- [reviewer] T1 cycle 1 verdict APPROVE, findings none: re-ran all 7 assertions + decision cross-checks (D1-D7/D13 verbatim match) + 392-char verification + renumber-safety grep + `# Plan documents` untouched; noted brief's "390" was the error, deviation stands; proposed T1 commit message conforms (44 chars) — handoff 01MAWX6N49129945SJAHDEAS57/t1-rev
- [orchestrator] T1 committed after reviewer APPROVE: staged AGENTS.md + doc/implementation/plan.md + plan dir (committed mode); commit message = brief's heading `docs: T1: document commit message convention` + concise what/why body + one-line success-check result (skill requires the check conveyed; convention body is what/why, not an evidence dump — reconciled here) — git commit
- [orchestrator] T1 committed `81fec8f` (AGENTS.md + plan.md + 04_impl.md); tree clean after — git log/status
- [orchestrator] T2 dispatched to developer (brief step 4 commit reserved to orchestrator per skill; developer runs install step `git config core.hooksPath .githooks` per brief step 3; hook will be active for the T2 commit — message `chore: T2: add commit-msg hook and checker` pre-verified conforming, 43 chars) — subagents run 01MAWXH78P6JEBKY7MNDEJZXBW/t2-dev
- [developer] T2 cycle 1 handoff Status OK: `scripts/check-commit-msg.sh` + `.githooks/commit-msg` created executable, `core.hooksPath=.githooks` installed repo-local (global untouched); battery as written 25/26 (p04 → 1 = brief/convention conflict, see C1; f01 rejects via `unknown type 'Feat'` — exit code matches); extra edge cases pass (CRLF, Unicode 72-char/73-byte via `wc -m` under C.UTF-8, leading/trailing blanks, 2 blank lines, subtask suffix, wrapper from subdir, `git hook run`); one bug found+fixed mid-run (grep on empty body input → false body-glued rejects, short-circuit guard added) — handoff 01MAWXH78P6JEBKY7MNDEJZXBW/t2-dev
- [orchestrator] p04 conflict resolution: battery case contradicted the committed convention (`state` is a D2 scope, not a D1 type; AGENTS.md type list rejects it; brief's own pinned regex rejects it) → amendment C1 (corrected to `chore(state): T12d: …`, already verified → 0 by developer as x07); NO code change needed; developer follow-up sent to re-run the full amended battery — see Plan amendments C1
- [orchestrator] body-blank ruling (developer's second note): AGENTS.md says "exactly one blank line (machine-checked)" but T2 brief + D6-A say 2+ blank lines acceptable (only separation enforced); implementation follows the brief (glued body rejected, 2+ pass) — accepted as correct; wording tension logged for post-hoc user review (D12=B), not a blocker, no amendment
- [orchestrator] durable state check after pi-quit pause notice: all three runs finished (t1-dev, t1-rev, t2-dev), none active/held — resume was a no-op; orchestration continued from the t2-dev handoff — subagents status
- [developer] T2 gen-2 (post-C1) handoff Status OK: full amended battery re-run, all 31 cases match (p01-p12 → 0 incl. corrected p04, f01-f11 → 1 with reasons, usage → 2, wrapper w1/w2, hooksPath); no code changes this turn (code was already convention-correct); amended brief verified on disk — handoff 01MAWXH78P6JEBKY7MNDEJZXBW/t2-dev@2
- [orchestrator] T2 reviewer dispatched (fresh context, amended brief + C1/body-blank rulings + hard no-commit rules): 01MAXXACMAW5SY91TDCAYE0FW1/t2-rev — subagents run
- [reviewer] T2 cycle 1 verdict APPROVE, findings none: independently reconstructed the battery in /tmp (cross-checked the developer's driver against the amended brief first); all 31 cases match; checker lists match AGENTS.md verbatim; POSIX `sh -n` clean + manual bashism review; wrapper = comments + one exec line (D8-A); no test artifact (D9=B); HEAD 81fec8f before/after (no commits created); hooksPath local-only; planned T2 commit message verified → 0 — handoff 01MAXXACMAW5SY91TDCAYE0FW1/t2-rev
- [reviewer] non-blocking observation (logged, no action): on a host lacking LC_ALL=C.UTF-8, `wc -m` would degrade to byte counting (over-strict for multibyte headings, never permissive) — benign given ASCII-dominant history; fallback documented in the checker's comments
- [orchestrator] T2 committed after reviewer APPROVE: staged scripts/check-commit-msg.sh + .githooks/commit-msg + plan dir (committed mode; includes C1 brief amendment + 04_impl.md); message = brief's heading `chore: T2: add commit-msg hook and checker` (43 chars, hook-verified → 0) + concise what/why body + one-line success-check result (same reconciliation as T1) — git commit

## Decision log (implementation)
| # | decision | rationale | decider (agent|user) | status (JUSTIFIED | NEEDS_USER resolved) |
|---|----------|-----------|----------------------|----------------------------------|
| 1 | plan-docs commit mode: COMMITTED — plan docs ride with implementation commits | AGENTS.md silent on .agents/plans/; .gitignore does not ignore it; user chose committed and accepted persisting the rule in AGENTS.md | user | JUSTIFIED (answered 2026-12-27: "1, and yes, persist that in AGENTS.md") |
| 2 | persist mode line in AGENTS.md as `# Plan documents` section | user explicit yes at pre-flight ("yes, persist that in AGENTS.md"); skill offer accepted; committed as 66abeeb | user | JUSTIFIED |
| 3 | T1 commit message: brief's heading `docs: T1: document commit message convention` + concise what/why body + one-line success-check result | skill requires the message to convey the success check; the convention body is what/why, not an evidence dump — reconciled by stating the check result in one line, no evidence dump | agent (orchestrator) | JUSTIFIED |

## Plan amendments

### C1 - T2 (battery case p04 corrected)
- What changed: T2 brief battery case p04 corrected from `state: T12d: record reflection outcome` to `chore(state): T12d: record reflection outcome` (subtask-suffix test preserved, now with a valid type+scope).
- Reason: the case as written contradicted the committed convention — `state` is a D2 **scope**, not one of the 11 D1 **types** (AGENTS.md `# Commit messages`, committed `81fec8f`: "Types (fixed list; anything else is rejected)"), and the brief's own pinned regex rejects `state:` as a type. The checker correctly exited 1 (`unknown type 'state'`); the battery case was wrong, not the code. The 24 historical `state:`-prefixed commits (e.g. `794d673`) are pre-convention style. Alternative (b) (make `state:` a valid type) rejected: it would contradict the user's own D1-A/D2-A gate answers.
- Source: developer handoff 01MAWXH78P6JEBKY7MNDEJZXBW/t2-dev Notes (reported, not reinterpreted); AGENTS.md:17 type list; D1-A/D2-A user gate decisions 2026-12-27; corrected heading verified → 0 by developer (x07).
- Decider: agent (orchestrator) — option (a) of the two offered; unambiguous from the user's gate decisions; flagged here for the user's post-hoc review (D12=B).

## User review log (implementation)
<!-- No P/R rows in this Timeline (D12=B): section kept empty by design. -->