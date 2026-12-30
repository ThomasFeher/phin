---
type: spec
title: Sensible commit messages (issue #25)
status: frozen
---

Promoted-from: .agents/plans/2026-12-27_sensible-commit-messages/00_spec.md (local scratch; frozen original)

# Spec

## Request (verbatim)

GitHub issue #25 — https://github.com/ThomasFeher/phin/issues/25 (title: "Sensible commit messages", labels: enhancement, good first issue, state: OPEN):

> Some commit messages have a much too long heading. All commit messages should follow the common sense:
> * short heading:
>   * task ID
> * empty line
> * optional long body
>
> Has that format a certain name?
> Are there additional commonly used formats we could use here?

## Goal

Adopt a sensible commit-message convention for the repo: Conventional Commits structure with the per-plan task ID (`T<n>`) as a prefix after the conventional prefix, heading at most 72 characters, empty line, optional body describing what was done and why. Document the convention in `AGENTS.md`, enforce it with a versioned `commit-msg` hook (plus install step) and a CI check, and answer the two questions asked in issue #25. Existing history is out of scope.

## Desired behavior

- New commit headings follow the Conventional Commits prefix (`<type>(<scope>): …`), then the task ID `T<n>`, then a short description; the whole heading is at most 72 characters (decisions 2, 3).
- Headings carry no test/reviewer evidence; that evidence is dropped. The optional body instead describes what was done and why (decision 4).
- The convention is documented in `AGENTS.md` (decision 1).
- A versioned `commit-msg` hook with an install step (setting `core.hooksPath`) enforces the format locally (decision 5b).
- A CI workflow — the repo's first — checks commit messages (decision 5c).
- Issue #25 receives an answer to its two questions: the described format is the standard/default git commit message format (git-commit(1); Tim Pope's "A Note About Git Commit Messages", 50/72 rule); commonly used named alternatives are Conventional Commits, the Angular convention, and GitMoji; no named convention mandates a task ID in the heading (scout S4).

## Acceptance direction

- "convention documented and reviewed by me, the user, issue #25 answered" (decision 7, verbatim).

## Non-goals

- Rewriting or otherwise changing existing commits: "existing commits are out of scope" (decision 6). The 125 historical subjects over 72 chars stay as they are.

## Constraints & tradeoff priorities

- None stated by the user (decision 8: "none").

## Initial scan (facts that shaped the interview)

Initial scan 2026-12-27 via the plan-scouts workflow (wid `01MAWD5MTN72C5VE22J11NAJJ3`; scouts S1–S4, read-only, dsa `maxRunning: 1`).

### Repo state

- [scout S1/S2] The only written commit-message rule: Ground Rule 7, `doc/implementation/plan.md:27-28` — "Commit per task, message = task id and title (e.g. `2.4 transaction id`)"; restated in the phase-4 plan (`.agents/plans/2026-11-23_phase-4-import-extraction/01_plan.md:44`, G7) and phase-7 briefs (`.agents/plans/2026-12-04_phase-7-plugins-integration/briefs/T1.md:15,53`, D12). It predates the `T<n>`/issue-number era and is contradicted in practice.
- [scout S1] History: 231 commits (2026-11-08 → 2026-12-27); 125 subjects >72 chars, median length 75. Worst offenders put whole reports on line 1 with no blank line: `b3743a5` (3126 ch), `95d7793` (2736), `38ce2e1` (1657), `ec8de35` (1626), `191601c` (1438) — all phase-6 era, 2026-12-01. Merge subjects up to 696 ch (`c2592bc`).
- [scout S1] Four style eras: bare sentences → `N.M: title` (master-plan row ids) → `T<n>: …` (per-plan task ids) → current `<area>: <desc> (T<n>, issue #N; <evidence>)`, where the parenthetical now carries test/reviewer evidence (e.g. "cargo test … 786 passed … reviewer APPROVE") and bodies are empty (all commits 2026-12-25→27; 144/231 overall have bodies).
- [scout S1] Subject-prefix census: `plan:` 38, `state:` 24, `T<n>:` 65, `core:` 10, `gui:` 8, `plugin:` 3, `cli:` 3, `tui:` 2, `docs:` 2, plus singletons (`protocol:`, `agents:`, `hygiene:`, `format:`, `chore:`, `notes:`). No Conventional-Commits `feat`/`fix` prefixes anywhere.
- [scout S1] "Task ID" candidates present in history: GitHub issue numbers (`issue #21`, `fixes #1`…), per-plan task ids `T1`–`T32` (from `03_plan_T*.md` briefs; subtasks `T12a-d`), master-plan row ids `1.1`–`7.6` (what rule 7 literally means), plan-dir slugs (cited in old bodies only, e.g. `e59bd7c`). Also decision ids `D1`–`D40`, amendments `A1`–`A12`/`C1`–`C8`, user rulings `I2`–`I5`. Issue #25 appears nowhere in history.
- [scout S2/S3] No CI: `.github/` does not exist (no workflow files anywhere). No hooks: `.git/hooks/` contains only `*.sample`; `git config core.hooksPath` unset. No `CONTRIBUTING*`, `CHANGELOG*`, `.editorconfig`, commitlint/husky config, `.gitmessage`, or `commit.template` — all verified absent. No Makefile/justfile/xtask/`scripts/`/`.cargo/` — no existing home for a check script.
- [scout S3] Repo layout: workspace members `proto`, `core`, `cli`, `tui`, `gui`, `plugins/importer-rust`, `plugins/analysis-rust`, `tests` (`Cargo.toml:3-12`); docs in `doc/` (architecture = source of truth per plan.md rule 6; `doc/implementation/plan.md` = rules); agent-workflow artifacts in `.agents/plans/<YYYY-MM-DD_slug>/` (16 dirs; no index/README anywhere under `.agents/`).
- [scout S1/S3] AGENTS.md commit-adjacent rules only: `cargo fmt --all` before committing, reformatting in its own commit, `cargo test --workspace` serially (`AGENTS.md:11-16`). No message-format rule.

### External (scout S4, web sources)

- The format described in the issue (short heading + blank line + optional body) is the standard/default git commit message format: git-commit(1) DISCUSSION — "a single short (less than 50 character) line summarizing the change, followed by a blank line and then a more thorough description" — https://git-scm.com/docs/git-commit
- Named guidance: Tim Pope, "A Note About Git Commit Messages" (50/72 model; "The blank line separating the summary from the body is critical") — https://tbaggery.com/2008/04/19/a-note-about-git-commit-messages.html ; Chris Beams, "Seven rules of a great Git commit message" — https://chris.beams.io/posts/git-commit/
- No established convention name mandates "task ID in the heading"; issue/PR references are treated as a metadata dimension (Beams). UNVERIFIED: whether a widely-named task-ID-prefix convention exists (e.g. Jira `PROJ-123` style) — not fetched.
- Commonly used named formats: Conventional Commits 1.0.0 (`<type>[optional scope]: <description>` + body + footers; types fix/feat map to SemVer) — https://www.conventionalcommits.org/en/v1.0.0/ ; Angular convention (same header + mandatory body) — https://github.com/angular/angular/blob/main/contributing-docs/commit-message-guidelines.md ; GitMoji (emoji type prefixes) — https://gitmoji.dev/
- Issue #25 verified live: title "Sensible commit messages", state OPEN — https://api.github.com/repos/ThomasFeher/phin/issues/25

### Scan gaps

- UNVERIFIED: GitHub remote settings beyond the local checkout (e.g. branch protection, required checks) — not inspectable from the filesystem; would be verified via the GitHub repo-settings API.
- UNVERIFIED: whether issues #7/#8/#10/#19 exist (0 hits in history); the "#5" reference in history is ambiguous (issue ref vs test fixture).

## Open assumptions (for targeted research in /plan)

> All resolved at the gate 2026-12-27 — see `## Gate amendments`: type/scope vocabulary → D1=A, D2=A; rule 7 → D7 (removed entirely); `T<n>` applicability → D5=B + D13=A; body optionality → D6=A; heading style → D3=C + D4=A; hook mechanics → D8=A + D13=A; CI mechanics → D10=A; issue #25 closure → D11=A.

- The exact Conventional-Commits type vocabulary and scope vocabulary for this repo: the user chose "Conventional Commits + task id" but did not fix the type list (fix/feat/…?) or the scope list (candidate scopes observed in history: core, gui, cli, tui, plugin, proto, protocol, docs, plan, state, agents, hygiene, format, chore, notes — S1/S2). /plan proposes; the user reviews per the acceptance direction.
- Whether `doc/implementation/plan.md` Ground Rule 7 (and the D12/G7 restatements in plan briefs) should be amended to point at the new AGENTS.md convention or left as-is: the user named AGENTS.md as the convention's home (decision 1); rule 7's example (`2.4 transaction id`) is a master-plan row id, a different identifier from the chosen `T<n>`.
- Whether every commit must carry a `T<n>` id: commits outside a plan context (reformatting, plan-doc chores, merges, fixups, reverts) carry no `T<n>` in current practice (S1); the user did not state whether the format is universal or has exemptions, and which commit kinds the hook/CI should exempt.
- Body optionality: the issue says "optional long body"; the user said the body describes what was done and why (decision 4) but did not state whether it is required.
- Heading style details not stated by the user: capitalization/tense after the prefix (history uses lowercase, descriptive present tense; Beams recommends imperative), spacing between the conventional prefix and `T<n>`, and confirmation that the 72-char limit covers the whole heading including the task ID.
- Hook mechanics: versioned hooks directory path and install step (e.g. `.githooks/` + a documented `git config core.hooksPath` command), check implementation language (no scripts/tooling exists to extend — S3), and hook behavior on merge/fixup commits.
- CI mechanics: this would be the repo's first workflow (no `.github/` exists — S3); what it validates (single head commit vs PR commit range), runner choice, and whether it also enforces the AGENTS.md cargo fmt/test gates.
- Whether issue #25 is closed after the answer comment is posted, or left open for the user.

## Clarifications

One batched interview (spec protocol); the user's answers verbatim:

- "1: b + c, AGENTS.md 2: c + task id, max length: 72 3: T<n> position prefix after conventional commit prefix 4: dropped, describe what was done and why instead 5: b and c 6: existing commits are out of scope 7: convention documented and reviewed by me, the user, issue #25 answered 8: none"

Mapping to the questions asked: 1 = deliverable shape & home → convention + enforcement tooling, and answer the two questions on issue #25; convention lives in AGENTS.md. 2 = heading format → Conventional Commits, plus task id; max heading length 72. 3 = task ID meaning → `T<n>` (per-plan task id), positioned as a prefix after the conventional commit prefix. 4 = body & evidence → evidence dropped; body describes what was done and why instead. 5 = enforcement → versioned commit-msg hook + install step, and the first-ever CI workflow. 6 = existing commits out of scope. 7 = acceptance: convention documented and reviewed by the user; issue #25 answered. 8 = no constraints/tradeoff priorities stated.

## Gate amendments

Applied 2026-12-27 at the decisions gate (`02_decisions.md`, `status: resolved`; all 13 entries answered). This section is the canonical amendment record; the frozen spec is never edited again by any later phase.

- D1=A: the Conventional-Commits type list is fixed to 11: `build, ci, chore, docs, feat, fix, perf, refactor, revert, style, test` (the spec left the vocabulary open).
- D2=A: the scope is optional, from a fixed 10: `proto, core, cli, tui, gui, plugin, docs, plan, state, agents` (both plugin crates → `plugin`).
- D3=C: the exact heading template is `<type>(<scope>): T<n>: <description>` (double-colon delimiter; scope omitted → no parens); the ≤72-char cap covers the whole heading (type + scope + `T<n>` + description), resolving the spec's unstated confirmation detail.
- D4=A: heading style: lowercase first word, imperative mood (advisory — not machine-checkable), no trailing period.
- D5=B (amendment): the `T<n>` requirement is ADVISORY — required for plan-task commits by convention + human review, not machine-enforced (the machine cannot tell plan-task commits from ad-hoc ones); the checker validates the `T<n>` shape (`T<digits>[letter]?`, e.g. `T3`, `T12d`) when present but never requires it. Amends "then task ID `T<n>`" in Desired behavior.
- D6=A: the body is fully optional; when present it must start after a blank line (machine-checked); what/why content + 72-char wrap are advisory.
- D7 (custom, amendment): Ground Rule 7 is removed entirely from `doc/implementation/plan.md` (delete line 34; renumber rule 8 at lines 35-36 → 7 — scout S7 confirmed no living doc cites rule numbers). Resolves the "amend or leave rule 7" assumption; "commit per task" is removed with it (not relocated).
- D8=A: enforcement = one shared POSIX-sh checker `scripts/check-commit-msg.sh <message-file>` (exit 0 pass / non-zero fail + stderr reason) + thin `.githooks/commit-msg` wrapper + the same checker in CI; install via `git config core.hooksPath .githooks`.
- D9=B (amendment): no automated test artifact — the checker is verified by a reviewer-run manual battery (exact commands + expected exit codes in the T2 brief); rationale: the check changes rarely, is used regularly, and errors surface fast.
- D10=A: CI checks the TIP commit only (push: `github.sha`; pull_request: `github.event.pull_request.head.sha`); triggers `push` (all branches) + `pull_request` + `workflow_dispatch`; `ubuntu-latest`; no cargo fmt/test gates (outside the decision-5c scope).
- D11=A: the agent posts the issue-#25 answer (via `gh` if authenticated, else the D11-C fallback file) and leaves the issue open; closure is the user's — GitHub auto-close fires only via a closing keyword (e.g. `closes #25`) on a default-branch landing, and the plan's commits carry none.
- D12=B (amendment): no review barrier — the plan runs fully unattended; the acceptance review ("documented and reviewed by me") happens post-hoc at completion. Rationale: the change is trivial enough not to warrant barriers.
- D13=A: mechanically generated messages pass through the checker (all checks skipped) when the first line starts with `Merge `, `fixup! `, `squash! `, or `Revert "`; the `revert:` type (Angular form) is fully checked. Keeps git's default merge/fixup/revert workflows working without `--no-verify`.

## Handoff

Status: ready
Next: ./01_research.md
Open questions for planning: see "Open assumptions" — type/scope vocabulary, `T<n>` applicability & exemption policy, plan.md rule 7 amendment, body optionality, heading style details, hook & CI mechanics, issue #25 closure.

Frozen: 2026-12-27 at the decisions gate (`02_decisions.md`, all 13 entries answered; see `## Gate amendments`). All open questions resolved.