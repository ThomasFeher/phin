---
type: plan-task
title: Document the commit-message convention in AGENTS.md
id: T1
---
Plan: [03_plan.md](./03_plan.md)
# T1 - Document the commit-message convention in AGENTS.md

**Depends on:** -
**Provisional until:** - (all gate decisions answered 2026-12-27: D1–D7, D13)
**Size:** 2 files modified, ~40 doc LOC, one deliverable (the convention text + the rule-7 removal), brief < 1,200 tokens — within budget.
**Why:** The convention's canonical home is `AGENTS.md` (spec decision 1); the live Ground Rule 7 (`doc/implementation/plan.md:34`) states a conflicting format with a different id scheme (master-plan row ids like `2.4`). Per D7 the rule is removed entirely (plan.md is a historical/superseded doc — user rationale at the gate). The user reviews the result post-hoc (D12=B: no barrier).
**Current state (verified):**
- `AGENTS.md` is 17 lines; sections in order: `# Important files` (:1), `# Formatting` (:9 — `cargo fmt --all` before committing :11, reformatting-in-own-commit :12, serial `cargo test --workspace` :13), `# Concurrency` (:15). No commit-message section exists; the only commit rule is :12. — research S2 (verbatim read).
- `doc/implementation/plan.md` (387 lines, clean tree, last touched `b60d617`): Ground Rules at :5-38 (8 rules); rule 7 at **:34**: `7. **Commit per task**, message = task id and title (e.g. `2.4 transaction id`).`; rule 8 at **:35-36** (spans two lines): `8. **If a decision in the architecture doc has to be changed to finish a task,` / `   stop and report** instead of inventing a decision.` — confirmed unchanged by scout S7 (Part B).
- Scout S7: NO living doc (`doc/` tree, `AGENTS.md`, `README.md`) outside the current plan dir cites rule 7/8 by number or plan.md line numbers — all other hits are frozen historical `.agents/plans/` artifacts → renumbering rule 8 → 7 breaks nothing. — research S7.
- Format facts the convention encodes (research S1): lowercase first word 96/96 history; evidence-in-heading practice (current era) is what spec decision 4 drops; 72-char cap chosen by user (spec decision 2).
**Already done / do not redo:** No commit-message doc exists anywhere (research S2/S6). Do not create new doc files — the convention lives in `AGENTS.md` only (decision 1). Do NOT edit historical `.agents/plans/<other>/` artifacts (frozen records, S2). Do not run `git config` here (install step is documented in T1, executed in T2). Do not relocate "commit per task" anywhere — D7 removes it with the rule.
**Files:**
- Modify: `AGENTS.md` — insert a new top-level section `# Commit messages` between `# Formatting` (ends :13) and `# Concurrency` (:15).
- Modify: `doc/implementation/plan.md` — delete line 34 (rule 7); renumber lines 35-36 (`8.` → `7.`).
- Read first: `AGENTS.md` (full), `doc/implementation/plan.md:5-38`, `02_decisions.md` (D1–D7, D13 answers + Validation notes).

**Interfaces:**
- Consumes: the answered gate decisions (D1 type list, D2 scope list, D3 heading template, D4 style, D5 advisory `T<n>`, D6 body rules, D7 removal, D13 pass-through).
- Produces: the `# Commit messages` section in `AGENTS.md` (canonical convention text) and the amended `doc/implementation/plan.md` Ground Rules list — consumed verbatim by T2 (checker rules), T3 (CI), and T4 (issue answer quotes the convention).

**Implementation brief:**
1. In `AGENTS.md`, add `# Commit messages` after the `# Formatting` section, using the same `*` bullet style. Content (final, per the answered decisions):
   - Format: heading `<type>(<scope>): T<n>: <description>` — scope optional (omit the parens entirely when absent, never write `feat():`); the task id `T<n>` is written as `T` + digits + optional letter (e.g. `T3`, `T12d`) — it is the per-plan task id from the active `.agents/plans/<dir>/03_plan*.md` task file. Whole heading ≤ 72 characters INCLUDING type, scope, `T<n>`, and description.
   - `T<n>` applicability (D5=B): plan-task commits carry `T<n>` (convention + human review — the machine cannot tell plan-task commits from ad-hoc ones, so its presence is NOT machine-enforced); non-plan commits (merges, reverts, reformatting, chores, ledger commits) need no `T<n>`.
   - Type list (D1=A, fixed): `build, ci, chore, docs, feat, fix, perf, refactor, revert, style, test` — other types rejected.
   - Scope list (D2=A, optional): `proto, core, cli, tui, gui, plugin, docs, plan, state, agents` — both plugin crates use `plugin`; omit scope for cross-cutting or non-code commits.
   - Style (D4=A): description in lowercase, imperative mood, no trailing period (tense is advisory — only lowercase + no-period are machine-checked).
   - Body (D6=A): optional; when present, separated from the heading by exactly one blank line (machine-checked); describes what was done and why — NOT test/reviewer evidence (that evidence is dropped, spec decision 4); wrap body lines at ~72 chars (advisory).
   - Mechanically generated messages (D13=A): messages whose first line starts with `Merge `, `fixup! `, `squash! `, or `Revert "` pass the checker untouched (git's default merge/fixup/revert messages); commits using the `revert:` type are checked like any other.
   - Enforcement + install: local enforcement via the versioned `commit-msg` hook in `.githooks/`, installed once per clone with `git config core.hooksPath .githooks`; CI backstop via `.github/workflows/commit-messages.yml` (checks the tip commit of pushes and PR head tips — pushes/PRs/workflow_dispatch). Note that the hook does not fire on cherry-pick/revert/rebase/`am` paths and is bypassable with `--no-verify`, so CI is the universal layer.
   - One worked example: `feat(gui): T3: add cashflow graph`; counter-example: the old 390-char `aee97dd` style (`gui: … (T7, issue #18; cargo test … reviewer APPROVE)`) — evidence belongs in the body or nowhere.
2. In `doc/implementation/plan.md`: delete line 34 (rule 7) entirely; renumber rule 8 (lines 35-36) to `7.` keeping its two-line form and indentation. No other line changes; do not touch the task-status legend (:38) or phases (:40+).
3. Verify the section renders as plain Markdown (no nested code fences that break the file) and that `git diff --stat` shows exactly 2 files.

**Pinned decisions:** D1 (11-type list), D2 (10 optional scopes), D3 (heading template + whole-heading 72 cap), D4 (style), D5 (`T<n>` advisory), D6 (body rules), D7 (rule-7 removal + renumber), D13 (pass-through list) — all as answered at the gate.
**Edge cases / failure modes:** Writing the format in two places would drift — plan.md gets NO convention text (rule removed, not relocated, per D7); empty scope parens (`feat():`) must be explicitly forbidden (T2 rejects them); the section must state that `T<n>` presence is advisory so future readers don't expect the hook to enforce it; historical `.agents/plans/` cites of rule 7 stay frozen/stale by design.
**Tests / acceptance criteria:**
- `grep -q '^# Commit messages' AGENTS.md` → exit 0.
- `grep -c '72' AGENTS.md` ≥ 1 and `grep -q 'core.hooksPath' AGENTS.md` → exit 0 (length cap + install step documented).
- `grep -q 'T<n>' AGENTS.md` → exit 0 (task-id rule documented).
- `grep -c 'Commit per task' doc/implementation/plan.md` → 0 (rule 7 removed); `grep -q '^7\. \*\*If a decision in the architecture doc' doc/implementation/plan.md` → exit 0 (old rule 8 renumbered to 7); `grep -c '^8\. ' doc/implementation/plan.md` → 0 (no rule 8 left).
- `git diff --stat` → exactly `AGENTS.md` and `doc/implementation/plan.md`; `git diff doc/implementation/plan.md` touches only lines 34-36.
**Success check:** the assertions above all pass and the change is committed with a message following the new convention (self-referential but honest: `docs: T1: document commit message convention`).
**Review focus:** the convention text is complete and unambiguous for a third party (no undefined terms); type/scope lists match D1/D2 exactly; the advisory nature of `T<n>` (D5=B) is explicit; the pass-through list (D13) matches the checker's; rule 7 is gone and the renumber is correct; no historical artifacts touched.
**Out of scope:** no hook/CI/script files (T2/T3); no historical `.agents/plans/` edits; no `git config` execution; no Rust code changes; no rewriting of existing commits; no relocation of "commit per task".
**References:** research S1 (history census), S2 (rule 7 + AGENTS.md verbatim), S7 (rule-number census + renumber safety), S5 (CC/Angular/Pope/Beams quotes); spec decisions 1-4 + Gate amendments in `00_spec.md`.