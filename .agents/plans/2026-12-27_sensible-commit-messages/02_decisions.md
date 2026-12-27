---
type: decisions-gate
title: Sensible commit messages (issue #25) — decisions
status: resolved
---
Spec: [00_spec.md](./00_spec.md)
Research: [01_research.md](./01_research.md)
Draft plan: [03_plan.md](./03_plan.md)

# Decisions gate

Answer each entry: set `Status: answered` and fill `Answer` (option letter or
your own decision) plus `Rationale` if you want it on record. Then re-run
`/plan` on this directory. Or resume `/plan` and walk the queue interactively —
answers are written here immediately; this file is canonical.

Recommendations below are the planner's (autonomy envelope empty — nothing is
decided until you answer). Task briefs are drafted in the recommended fallback
shape and marked provisional until the relevant `D<n>` resolve.

## Queue

### D1 - Conventional-Commits type vocabulary [kind: design]
Question: Which commit-message types may the convention use in the `<type>` position?
Context: CC 1.0.0 leaves the type list open ("Additional types are not mandated"; research S5). Angular's 8 types: build|ci|docs|feat|fix|perf|refactor|test (S5). Repo history has 0 `feat`/`fix` prefixes but uses `docs:` ×2, `chore:` ×1, plus `format:` (reformat commit `c7d9fd8`) and 1 revert `196a19a` (S1). Issue #25 does not mention types.
Options:
- A: Fixed list of 11: `build, ci, chore, docs, feat, fix, perf, refactor, revert, style, test` — hook/CI reject unknown types — consequence: strict, self-documenting; covers every commit kind seen in history (reformat-only `c7d9fd8` → `style`, revert `196a19a` → `revert`, Cargo.lock tracking `bc23d20` → `chore`); adding a type later is an AGENTS.md edit.
- B: Angular's 8 only (`build, ci, docs, feat, fix, perf, refactor, test`) — `chore`/`revert`/`style` commits would have to map onto these (chore→docs? revert→no type?) — consequence: smaller list, awkward for reverts/chores/reformats that exist in history.
- C: Open vocabulary (any lowercase noun type, per CC spec) — convention documents only the common ones — consequence: hook/CI cannot validate the type; enforcement limited to shape/length/task-id.
Recommendation: A — the repo's history contains reformat-only and revert commits that need honest types, and a fixed list is what makes hook/CI type-checking possible (CC itself leaves the list open, so fixing it is a repo choice, not a spec violation).
Affects: 00_spec.md Desired behavior; T1 (convention doc), T2 (hook regex), T3 (CI), T4 (issue answer).
Status: answered
Answer: A
Rationale:

### D2 - Scope vocabulary and optionality [kind: design]
Question: Which scopes may appear in `(<scope>)`, and is the scope required?
Context: CC: scope is OPTIONAL, "a noun describing a section of the codebase surrounded by parenthesis" (S5). History: only 10/229 HEAD commits carry a scope, all with non-CC type words (`plan(02_impl):` ×7, `plan(ledger):` ×2, `core(docs):` ×1) (S1/S6). Workspace members: proto, core, cli, tui, gui, plugins/importer-rust, plugins/analysis-rust, tests (S6). History area prefixes: core, gui, cli, tui, plugin, docs, plan, state, protocol, agents, hygiene, format, chore, notes (S1). qoomon cheatsheet: "Do not use issue identifiers as scopes" (S5) — consistent with `T<n>` living in the description, not the scope (D3).
Options:
- A: Optional scope; documented vocabulary = workspace areas + doc areas: `proto, core, cli, tui, gui, plugin, docs, plan, state, agents` (plugins both → `plugin`; `tests` → `core` or omitted) — hook/CI validate scope membership when present.
- B: Optional scope, free-form noun (no validated list) — convention suggests the vocabulary — hook/CI validate only shape.
- C: Scope required on every commit — forces `gui:`, `docs:`-style precision — consequence: verbose for cross-cutting commits; diverges from history (95/229 bare `type:`).
Recommendation: A — matches the repo's real areas, keeps CC optionality, and is enforceable; `plugin` covers both plugin crates (history uses `plugin:` ×3).
Affects: 00_spec.md Desired behavior; T1, T2, T3.
Status: answered
Answer: A
Rationale:

### D3 - Exact heading shape and T<n> placement/punctuation [kind: design]
Question: What is the exact heading template, and does the 72-char limit cover the whole heading including the task ID?
Context: User decision 3: "`T<n>` position prefix after conventional commit prefix" (00_spec.md). History precedent: 27 commits use `prefix: T<n> …` ordering (e.g. `b1087c2` "plan(02_impl): T6 DONE …"); 96 commits use trailing `(T<n>, issue #N; …)` (S1). Spacing before `(` is always spaced (31/31); space after colon universal (S1). The spec lists "confirmation that the 72-char limit covers the whole heading including the task ID" as unstated (00_spec.md:73).
Options:
- A: `<type>(<scope>): T<n> <description>` — scope omitted → `<type>: T<n> <description>`; single spaces; ≤72 chars INCLUDING type, scope, `T<n>`, and description — consequence: matches decision 3 verbatim and the 27-commit `prefix: T<n>` precedent; trailing-parenthetical style ends.
- B: `<type>(<scope>): <description> (T<n>)` — task id in a trailing parenthetical — consequence: closer to the 96-commit trailing style, but contradicts decision 3 ("prefix after the conventional commit prefix").
- C: `<type>(<scope>): T<n>: <description>` — double delimiter — consequence: unambiguous but noisy; no history precedent.
Recommendation: A — the user's decision-3 wording, existing precedent, and the cleanest regex; the 72-char cap counted over the entire heading (confirming the spec's open detail).
Affects: 00_spec.md Desired behavior; T1, T2, T3, T4.
Status: answered
Answer: C
Rationale:

### D4 - Heading style: capitalization, tense, trailing period [kind: design]
Question: Beyond length, what style rules apply to the heading text?
Context: History: first word lowercase 96/96 area-prefix subjects; tense mixed (imperative, descriptive present, noun phrase, past); trailing period only in 5 ancient report commits (S1). Angular summary rule: "imperative, present tense… don't capitalize the first letter… no dot (.) at the end" (S5). Beams rules 3-5: capitalize, imperative, no period (S5). Tim Pope: "Capitalized, short (50 chars or less) summary" (S5).
Options:
- A: lowercase + imperative mood + no trailing period (Angular summary rule; matches 96/96 lowercase history) — convention documents it; hook checks lowercase first word + no trailing period (tense not machine-checkable).
- B: Beams-style: capitalize first word + imperative + no period — diverges from all 96 history examples.
- C: No style rule beyond the 72-char limit — hook stays shape-only — consequence: mixed style persists.
Recommendation: A — matches existing history and Angular; the two machine-checkable parts (lowercase first word, no trailing period) go in the hook, tense stays advisory.
Affects: 00_spec.md Desired behavior; T1, T2, T3.
Status: answered
Answer: A
Rationale:

### D5 - T<n> applicability and exemptions [kind: scope]
Question: Must EVERY commit carry a `T<n>` task id, or are commit kinds exempt — and which?
Context: Spec open assumption (00_spec.md:70): commits outside a plan context (reformatting, plan-doc chores, merges, fixups, reverts) carry no `T<n>` in current practice. History: 36/231 commits have no task-id token (16 plan/state ledger, 7 docs/plan chores, 10 code commits with bare `#N`, 1 reformat, 1 chore, 1 merge); 7 merges (48–696-char subjects); 1 revert; 0 fixup!/squash! (S1). Hook/CI can only detect message-shape exemptions (merge/revert/fixup prefixes), not "is this commit part of a plan" (S3: hook sees only the message file).
Options:
- A: Universal `T<n>` with message-detectable exemptions: merge commits (first line starts `Merge`), revert commits (`revert:` type or `Revert "` form), `fixup!`/`squash!` prefixes may omit `T<n>`; every other commit must carry `T<n>` — consequence: ad-hoc non-plan commits (reformat, ledger chores) must also carry a `T<n>` or be exempted by the user separately; strictly enforceable by hook+CI.
- B: `T<n>` required only for plan-task commits; all other commits (merges, reverts, reformat, chores, ledger) exempt — consequence: hook/CI cannot tell plan-task commits from ad-hoc ones, so this is advisory only (human review), not enforceable.
- C: No exemptions — every commit including merges/reverts must carry `T<n>` — consequence: merge/revert messages become unnatural; contradicts git practice (merge subjects are generated).
Recommendation: A — the only option hook+CI can actually enforce; the exemption list matches the message-detectable kinds S1/S3 found in history (merge, revert, fixup/squash); ad-hoc commits either take the next free `T<n>` of their plan context or the user widens the exemption list at this gate.
Affects: 00_spec.md Desired behavior; T1, T2, T3, T4.
Status: answered
Answer: B
Rationale:

### D6 - Body: optionality and rules [kind: scope]
Question: Is the commit body optional or required, and what rules apply to it?
Context: Issue #25: "optional long body" (00_spec.md:14). User decision 4: evidence dropped; body "describes what was done and why" (00_spec.md) — necessity unstated (00_spec.md:71). Angular: body MANDATORY except docs, min 20 chars (S5) — tension if Angular is cited as support. git/Tim Pope/Beams: blank line then optional body wrapped at 72 (S5). History: 144/231 have bodies, median 1382 chars, all 12 newest empty (S1).
Options:
- A: Body fully optional; when present: must start after a blank line, free-form, describes what+why, wrap at 72 (advisory, not enforced) — consequence: matches issue #25 and decision 4; hook enforces only the blank-line separation.
- B: Body required for `feat`/`fix`, optional otherwise — consequence: more documentation, but Angular's mandatory-body rule still doesn't match (it exempts only docs); adds a type-conditional rule to hook+CI.
- C: Angular-style: required except docs/chore, min 20 chars — consequence: heaviest; diverges from issue #25's "optional".
Recommendation: A — the issue and decision 4 both point at optional-with-guidance; the blank-line-before-body check is the one machine-enforceable body rule (S5: "The blank line … is critical").
Affects: 00_spec.md Desired behavior; T1, T2, T3.
Status: answered
Answer: A
Rationale:

### D7 - Ground Rule 7 in doc/implementation/plan.md [kind: scope]
Question: Should the live Ground Rule 7 (`doc/implementation/plan.md:34`, "Commit per task, message = task id and title (e.g. `2.4 transaction id`)") be amended to point at the new AGENTS.md convention, or left as-is?
Context: Spec open assumption (00_spec.md:68): user named AGENTS.md as the convention's home (decision 1); rule 7's example uses master-plan row ids (`2.4`), a different identifier from `T<n>`. plan.md is a LIVING doc (checkboxes ticked by commits) (S2). Historical `.agents/plans/` restatements (phase-1..7, D12/G7) are frozen artifacts — never edited (S2). User decisions already amended rule 7 in narrow scopes (phase-5 decision 8, phase-6 D26) without touching plan.md (S2). Note: the spec's line cite ":27-28" is stale — rule 7 is at line 34 (S2).
Options:
- A: Amend plan.md:34 rule 7 to keep "Commit per task" and point at the AGENTS.md `# Commit messages` section for the message format (one-line edit; no duplication) — consequence: single source of truth; living doc stops contradicting the convention.
- B: Leave rule 7 untouched — consequence: a live written rule with a conflicting example remains; agents reading plan.md get mixed signals (it already caused 4 style eras, S1).
- C: Amend rule 7 AND add a supersession note elsewhere — consequence: more churn than A for the same effect.
Recommendation: A — plan.md is living and agent-facing; a one-line pointer removes the contradiction without duplicating the convention. Historical plan artifacts stay frozen.
Affects: 00_spec.md Desired behavior / open assumptions; T1.
Status: answered
Answer: Remove the rule from plan.md entirely.
Rationale: plan.md was for the initial implementation plan that is already finished. So this is more a historic document that will be superseded.

### D8 - Checker implementation: language and sharing [kind: design]
Question: In what language is the message checker implemented, and do the hook and CI share one implementation?
Context: Repo has 0 shell scripts and 0 build.rs (S6) — no precedent either way; git hooks are conventionally shell (Pro Git: "any properly named executable scripts will work", S3). A Rust xtask/crate would add workspace weight for a ~80-line check. Hook and CI must agree on rules (single source of truth avoids drift). CI runs on ubuntu-latest with `sh` available (S4).
Options:
- A: One POSIX-sh checker `scripts/check-commit-msg.sh <message-file>` (exit 0 pass / non-zero fail + reason on stderr) + thin `.githooks/commit-msg` wrapper (execs the checker with `$1`) + CI runs the same script — consequence: single source of truth, versioned, testable; sh is the git-hook lingua franca; no new deps.
- B: All logic inline in `.githooks/commit-msg`; CI invokes the hook file directly with a temp message file — consequence: one less file, but hook file doubles as CI library (awkward arg contract, `$1` semantics).
- C: Rust binary (xtask or new workspace member) invoked by both — consequence: type-safe, but adds a workspace member + build step for a trivial check; repo has no xtask precedent (S6).
Recommendation: A — single source of truth for hook+CI, conventional for git hooks, no new dependencies or workspace weight.
Affects: 00_spec.md Desired behavior (enforcement shape); T2, T3.
Status: answered
Answer: A
Rationale:

### D9 - Checker test harness [kind: scope]
Question: How is the checker verified — automated fixture tests, manual testing only, or a Rust integration test?
Context: No repo-tooling test precedent (`tests/` member is Rust product integration tests, S6). The plan skill requires each task a named success check; manual "commit a bad message" testing is not a reproducible gate. Fixture tests are cheap in sh (write message to temp file, run checker, assert exit code).
Options:
- A: `scripts/test-commit-msg.sh` with named fixture cases (valid shapes, over-length, missing `T<n>`, missing blank line, bad type, bad scope, exemptions, comment-line stripping) — success gate for T2: script exits 0 — consequence: reproducible local gate; CI can run it too (T3).
- B: Manual test commands only, documented in AGENTS.md/convention — consequence: no automated gate; verification depends on the reviewer running commands.
- C: Rust integration test in the `tests` member shelling out to the checker — consequence: uses existing test infra but drags repo tooling into the product test crate and needs cargo for a sh check.
Recommendation: A — a sh fixture script matches D8-A, gives T2 a real command gate, and is runnable in CI.
Affects: T2 (success check), T3 (CI self-test step).
Status: answered
Answer: B
Rationale: Tests would be over-engineering. The check is supposed to changed sparingly and can easily be verified manually. It is in fact used regularly, so errors should surface fast.

### D10 - CI workflow: what it validates and when it runs [kind: design]
Question: What does the CI workflow check (tip commit vs full range), and which events trigger it?
Context: Spec decision 5c: "A CI workflow — the repo's first — checks commit messages" (00_spec.md); existing commits out of scope (decision 6). A strict range check would fail immediately: a PR from `gui_graphs` would carry 124 >72-char historical subjects (S1/S6); current branch is `gui_graphs`, not `main` (S6). push: `github.sha` = tip commit (S4); pull_request: `github.event.pull_request.head.sha` = head tip, default checkout = merge branch (S4). `pull_request.base.sha` UNVERIFIED in docs (S4/research gaps). workflow_dispatch allows manual test runs. Public repo → standard runners free (S4). Server-side rulesets metadata-restriction regex exists but is Enterprise-only (S4) — repo plan UNVERIFIED.
Options:
- A: Check the TIP commit only — push: `github.sha`; pull_request: `github.event.pull_request.head.sha`; triggers: `push` (all branches) + `pull_request` + `workflow_dispatch`; runner ubuntu-latest; runs the D8 checker on the tip message — consequence: never drags historical commits into scope (honors decision 6); gap: a push of N commits only checks the Nth (hook covers the rest locally; `--no-verify` middle commits would slip).
- B: Check the full PR/push range (`base..head`, fetch-depth 0) — consequence: strictest, but fails today on `gui_graphs`' 124 historical subjects unless history is reconciled first; contradicts "existing commits are out of scope" in practice.
- C: push to `main` only + pull_request — consequence: feature-branch pushes unchecked until PR time; slower feedback for the solo-branch workflow actually in use (`gui_graphs`).
Recommendation: A — honors decision 6, gives immediate feedback on every pushed commit, and `workflow_dispatch` lets the user validate the workflow on demand; the hook (T2) is the per-commit local layer, CI is the pushed-boundary backstop.
Affects: 00_spec.md Desired behavior (CI); T3.
Status: answered
Answer: A
Rationale: gui_graphs was the previous feature branch I forgot to switch away from during planning of this task. I did that now, so it should not be an issue anymore.

### D11 - Issue #25: who posts the answer, and close or leave open [kind: scope]
Question: How is issue #25 answered — agent posts via gh/API and closes, agent posts and leaves open, or the plan produces the text for the user to post?
Context: Acceptance direction: "issue #25 answered" (00_spec.md:36). Issue #25: OPEN, 0 comments, labels enhancement + good first issue (S5/S6). Posting needs GitHub auth — `gh` CLI auth state UNVERIFIED on this host (research gaps); API writes need a token. Closing is a repo-administration choice. Answer content is specified by the spec + S5 facts (standard git format w/ CURRENT git-commit(1) wording "no more than 50 characters" — the spec's "(less than 50 character)" is the pre-2.3x wording; CC/Angular/GitMoji; no named convention mandates task IDs in headings; this repo now uses CC + `T<n>` per AGENTS.md, enforced by hook + CI).
Options:
- A: Agent posts the answer comment (via `gh` if authenticated, else API token if available, else falls back to C and says so) and LEAVES the issue open for the user — consequence: acceptance met; user keeps closure control.
- B: Agent posts the answer AND closes the issue referencing the convention commit — consequence: fully done in one pass; closure may be premature if the user wants to review the convention first (R1).
- C: Plan produces the final answer text (delivered as a file + in the finalize summary); user posts/closes manually — consequence: zero auth dependency; user does one paste.
Recommendation: A — posts the answer (acceptance) without taking the closure decision; falls back to C automatically if no auth is available (checked at implementation time via `gh auth status`).
Affects: 00_spec.md Desired behavior / acceptance; T4.
Status: answered
Answer: A
Rationale: issue will be closed automatically when merge commit is pushed or PR is merged

### D12 - Checkpoint: user review barrier after the convention doc [kind: checkpoint]
Question: Should the plan pause for user review of the convention text before building enforcement on top of it?
Context: Acceptance direction: "convention documented and reviewed by me, the user" (00_spec.md:36) — user review of the convention is an explicit acceptance element. The hook regex (T2), CI (T3), and issue answer (T4) all encode the convention decided at this gate (D1–D6); a wrong convention means rework in all three. No prototype is proposed: with D1–D6 resolved at the gate and the D9 fixture tests, the hook is mechanical and testable without a user-facing prototype.
Options:
- A: Review barrier R1 after T1 (convention doc committed, user reads the new `# Commit messages` section + rule-7 amendment, approves or requests changes); T2, T3, T4 provisional until R1 — consequence: one user pause early; enforcement built only on an approved convention; longest unattended stretch after R1 = T2..T4.
- B: No checkpoint — fully unattended; user reviews everything at the end (acceptance review happens post-hoc) — consequence: fastest; risk of rework across T2–T4 if the convention text is off.
- C: Review barrier after T3 (convention + enforcement reviewed together, before the issue answer) — consequence: T2/T3 built on an unreviewed convention; rework window is larger.
Recommendation: A — matches the acceptance wording ("documented and reviewed by me"), and R1 is the cheapest point to catch a convention error before three tasks encode it.
Affects: Timeline (R1 row); T2, T3, T4 (provisional marks); 00_spec.md acceptance direction.
Status: answered
Answer: B
Rationale: Change is trivial enough to not have review barriers in between.

### D13 - Mechanically generated messages: checker pass-through [kind: design]
Question: Under D5=B (T<n> advisory), how should the checker/hook treat mechanically generated commit messages that structurally cannot satisfy the heading format — merge subjects (`Merge branch ...`), git's default revert form (`Revert "..."`), and `fixup!`/`squash!` prefixes?
Context: D5=B exempts those kinds from the T<n> requirement but says nothing about the type/length/style checks (D1/D3/D4/D6 = strict, all answered A). Facts: git runs the commit-msg hook on `git merge` (automatic merge commits) and `git commit --fixup`/`--squash`, but NOT on revert/cherry-pick/rebase (research S3); CI (D10=A) checks pushed tips, which are frequently merge commits; history's merge subjects are 48–696 chars with no CC type and capital `Merge` (S1); history's revert `196a19a` is `Revert "plan(ledger): …"` (74 chars, no valid type) (S1). Without an explicit pass-through the checker would reject these: every `git merge` would fail locally (or need `--no-verify`), fixup/squash commits could not be created, and pushed merge/revert tips would fail CI.
Options:
- A: Pass through outright (skip all checks) when the first line starts with `Merge `, `fixup! `, `squash! `, or `Revert "`; the `revert:` type (Angular form, in the D1 list) gets full normal checks; everything else gets full checks (type/scope/shape/≤72/style/blank-line; `T<n>` shape validated when present, presence advisory per D5=B) — consequence: git's default workflows keep working without `--no-verify`; matches the exemption list the D5-A draft carried.
- B: Pass through merge + fixup/squash only; `Revert "..."` must be rewritten to `revert: ...` — consequence: pushed revert tips fail CI until the message is amended (revert bypasses the hook locally, so the bad message lands anyway and CI catches it later).
- C: No pass-through — every message including merges/fixups must satisfy the format — consequence: strictest, but `git merge` and `git commit --fixup` fail locally without `--no-verify` or rewritten messages.
Recommendation: A — keeps git's default workflows (merge, fixup/squash, revert) working without `--no-verify`; the D5=B answer targeted the T<n> requirement, not these kinds' format; the checkable `revert:` type stays strict.
Affects: T1 (convention doc exemption list), T2 (checker), T3 (CI tip check), 00_spec.md Desired behavior (gate amendment).
Status: answered
Answer: A
Rationale: (gate answer, 2026-12-27, in-session; no written rationale)

## Validation notes (Part B, 2026-12-27)

- All 13 queue entries (D1–D12 answered offline, D13 answered in-session at the gate) carry a non-empty `Answer` + `Status: answered` — structurally valid. Cross-check against the spec and against each other found no contradiction: the D5=B interaction (mechanically generated messages) was recorded as **D13** and answered A; the queue re-validated clean — no open entries. D5=B, D7, D9=B, D12=B require spec amendments (T<n> advisory; rule 7 removed; manual verification only; no review barriers) — applied in `00_spec.md` `## Gate amendments` during the freeze of this run.
- D3 sub-question (does ≤72 cover the whole heading incl. `T<n>`): answered "C" without an explicit sub-answer — resolved by interpretation: the heading IS the first line, so ≤72 covers type+scope+`T<n>`+description (the only coherent reading of "heading at most 72 characters"). Correct here if wrong.
- D3=C ripples: template `<type>(<scope>): T<n>: <description>` (double delimiter); with `T<n>` absent (D5=B advisory) the form is `<type>(<scope>): <description>`; checker validates the `T<n>` shape (`T<digits>[letter]?` — history has subtasks `T12a-d`, S1) when present. Task briefs updated at finalize.
- D5=B ripples: the `T<n>` requirement is advisory (convention doc + human review), not machine-enforced.
- D7 (custom: remove rule 7 entirely): valid; rationale — plan.md is a historical/superseded doc. Mechanical detail settled by scout S7 (wid 01MAWTXF221TYVJ0Z0N9SWTS9N): no living doc outside the current plan dir cites rule 7/8 by number or plan.md line numbers (all other hits are frozen historical `.agents/plans/` artifacts) → T1 deletes the rule-7 line (plan.md:34) and renumbers rule 8 (lines 35-36) → 7, keeping the list contiguous; frozen artifacts untouched. "Commit per task" is removed with the rule (not relocated), per the answer's literal content.
- D9=B ripples: no `scripts/test-commit-msg.sh` artifact; T2's gate becomes a reviewer-run manual battery (exact commands + expected exit codes named in the brief); T3 drops its CI self-test step.
- D10 rationale records the user switching away from `gui_graphs` during the gate; scout S7 confirmed the post-switch state: current branch `commit_messages` (created from main for this task) == `main` == HEAD == `c2592bc` (the gui_graphs merge commit); the `gui_graphs` ref is deleted (merged); working tree clean except the untracked plan dir; plan.md unchanged (rule 7 still at :34, 387 lines). Research branch facts (S6) predate the switch. D10=A (tip-only) stands on decision 6 (history out of scope) — main itself carries the 124 >72-char subjects, so a range check would still fail on history.
- D11 rationale ("issue will be closed automatically when merge commit is pushed or PR is merged"): GitHub auto-close fires only when a commit/PR landing on the default branch carries a closing keyword (e.g. `closes #25`); the plan's task commits do not reference #25, so closure remains in the user's hands — consistent with D11=A (leave open).
- D12=B ripples: no Timeline checkpoint; R1 row removed at finalize; T2–T4 provisional marks cleared; "User interactions" becomes None - fully unattended; the acceptance review ("documented and reviewed by me") happens post-hoc at plan completion.
- Divergences from draft recommendations — D3=C, D5=B, D7-custom, D9=B, D12=B — all valid; the draft fallback shapes in the task files are rewritten to the answered options at finalize.
