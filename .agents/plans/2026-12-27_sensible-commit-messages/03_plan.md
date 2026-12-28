---
type: plan-overview
title: Sensible commit messages (issue #25)
---
Spec: [00_spec.md](./00_spec.md)
Research: [01_research.md](./01_research.md) · Decisions: [02_decisions.md](./02_decisions.md)
# Plan
Date: 2026-12-27
Goal: Adopt a Conventional-Commits + per-plan-task-ID commit-message convention, document it, enforce it (local hook + first CI workflow), and answer issue #25.
Plan format: detailed-v4
Plan status: ready

## At a glance

**User-facing changes**
- Committing in this repo changes shape: new commit headings follow `<type>(<scope>): T<n>: <description>` (type from a fixed 11-word list, scope optional, `T<n>` = the per-plan task id — recommended for plan-task commits but advisory, since the machine cannot tell plan commits from ad-hoc ones; whole heading ≤ 72 chars), then a blank line, then an optional body saying what was done and why. Git-generated messages (merge subjects, `Revert "..."`, `fixup!`/`squash!`) pass the checker untouched. Before: free-form headings up to 3,126 chars with test/reviewer evidence crammed into line 1 (`gui: … (T7, issue #18; cargo test … 786 passed … reviewer APPROVE)`); after: short conventional headings, evidence dropped, bodies carry what/why.
- Entry points: any `git commit` — a new `commit-msg` hook rejects malformed messages locally once the one-time install step (`git config core.hooksPath .githooks`) has been run; the repo's first GitHub Actions workflow (`commit-messages`) checks pushed commits and appears as a check on pushes/PRs. The convention itself is documented in a new `# Commit messages` section of `AGENTS.md`, and the conflicting Ground Rule 7 in `doc/implementation/plan.md` is deleted (rule 8 renumbered → 7).
- GitHub issue #25 receives an answer comment (posted by the agent, left open — closure is yours).

**Architectural changes**
- New files: `scripts/check-commit-msg.sh` (the message checker), `.githooks/commit-msg` (thin hook wrapper), `.github/workflows/commit-messages.yml` (first CI workflow). Modified files: `AGENTS.md` (new `# Commit messages` section), `doc/implementation/plan.md` (Ground Rule 7 deleted at line 34; rule 8 renumbered → 7 — scout S7 confirmed no living doc cites rule numbers).
- No automated test artifact (D9=B): the checker ships with a reviewer-run manual battery documented in its task brief.
- No dependency additions/removals, no schema/data/format migration, no breaking changes to any Rust code. Local repo config changes: `core.hooksPath=.githooks` (reversible, repo-local). Existing commits are untouched (out of scope per decision 6).

**Estimated size**
- ~150-220 production LOC (medium confidence — the sh checker dominates; docs and YAML are small; no test-script artifact per D9=B), 5 files (+1 optional plan-dir note file under the D11-C fallback), 4 tasks; per-row detail in the Timeline.

**User interactions**
- None - fully unattended (D12=B: no review barriers; you review the committed convention post-hoc per the acceptance direction). Longest unattended stretch: T1..T4 (~185 LOC) — the whole plan. If `gh` auth is unavailable at T4 time, the D11-C fallback turns T4 into a user interaction (you paste the answer text).

**Risks / UNVERIFIED**
- `gh` CLI auth state unverified — if absent, T4 falls back to producing the answer text for you to paste (D11-C); nothing else is blocked.
- python3+PyYAML availability unverified — T3's success check is grep-based regardless; the YAML parse is optional sugar.
- GitHub branch protection / required checks uninspectable without auth (401) — not needed by this plan; if you later want the `commit-messages` check to gate merges, that is a repo-settings action on your side.
- Server-side rulesets commit-message regex exists but is Enterprise-only (repo plan unverified) — not an alternative assumed by this plan.

**Prerequisites**
- None for T1–T3 (local git 2.98.0 + POSIX sh suffice). GitHub auth (gh CLI or token) for T4 — D11=A posts via gh; if unauthenticated the task falls back to the D11-C file (no plan blocker).

## Context (applies to every task)

- Goal / success shape: the convention is written in `AGENTS.md`, a local hook + the first CI workflow enforce it, and issue #25 is answered — acceptance per spec decision 7: "convention documented and reviewed by me, the user, issue #25 answered".
- Non-goals: rewriting/changing existing commits (the 125 >72-char historical subjects stay); editing historical `.agents/plans/<date>_<slug>/` artifacts (frozen records); any Rust product code change.
- Architecture / conventions:
  - Repo: Rust cargo workspace, 8 members `proto, core, cli, tui, gui, plugins/importer-rust, plugins/analysis-rust, tests` (`Cargo.toml:3-12`), edition 2024 everywhere, resolver 3; no `[profile]` sections (research S6).
  - Living docs: `AGENTS.md` (17 lines; sections `# Important files` :1, `# Formatting` :9, `# Concurrency` :15; only commit rule today is `AGENTS.md:12` reformatting-in-own-commit), `doc/implementation/plan.md` (Ground Rules :5-38; rule 7 at **:34**), `README.md` (research S2). Everything under `.agents/plans/<date>_<slug>/` is a historical artifact except the current plan dir (research S2).
  - Enforcement terrain: no `.github/`, no `.githooks/`, no `scripts/`, no Makefile/justfile/xtask, 0 `*.sh`, 0 `build.rs`, `core.hooksPath` unset, `.git/hooks/` only `*.sample`; remote `/contents/.github` → 404; Actions runs total_count 0 (research S6). `.gitignore` (`/target`, `*.bak`, `*.phiptmp`, `.phin-export-*/`) does not ignore `.githooks/` or `.github/` (research S6).
  - Git host facts: git 2.98.0 local; current branch `commit_messages` (== `main` == `c2592bc` per scout S7 — the research recorded `gui_graphs` pre-merge); default branch `main`; remote `origin git@github.com:ThomasFeher/phin.git`; repo public; issue #25 open, 0 comments (research S6).
  - History format facts (census, research S1): 231 commits all-refs / 229 on HEAD; dominant style `<area>: <desc> (T<n>, issue #N; <evidence>)`; first word lowercase 96/96; mixed tense; `prefix: T<n>` ordering precedent ×27; trailing `(T<n>` ×31 all spaced; 36/231 commits without any task-id token; 7 merges (48–696-char subjects); 1 revert (`196a19a`); 0 fixup!/squash!; 144/231 bodies, all 12 newest empty; 125/231 subjects >72 chars, median 75, max 3126.
  - Hook mechanics (research S3): commit-msg hook gets `$1` = message-file path, non-zero exit aborts; invoked by `git commit` (incl. --amend/--fixup/--squash), `git merge`, `git pull` (merge), `rebase -i` reword; NOT by cherry-pick, revert, plain rebase, pull --rebase, am (custom hooksPath); bypassable via `-n`/`--no-verify`/hooksPath=/dev/null; editor-path message files contain `#` comment lines that the hook must strip; hook cwd = working-tree top level; relative `core.hooksPath` resolves against the worktree top level and silently no-ops in worktrees lacking `.githooks/`.
  - CI mechanics (research S4): workflows must live in `.github/workflows/` (`.yml`/`.yaml`); push `github.sha` = tip commit; pull_request default checkout = merge branch, `github.event.pull_request.head.sha` = head tip; `actions/checkout` fetch-depth default 1, `0` = all history; `ubuntu-latest` standard runners free for public repos; `workflow_dispatch` enables manual runs; server-side rulesets commit-message regex is Enterprise-only (repo plan unverified).
- Build / test / lint commands: `cargo fmt --all` (must be clean before committing, `AGENTS.md:11`); `cargo fmt --all -- --check`; `cargo test --workspace` **serially** (`AGENTS.md:13`); no existing script/test tooling for repo tooling (research S6) — the new checker is verified by a reviewer-run manual battery (D9=B; no test artifact).
- Environment facts: host git 2.98.0; current branch `commit_messages` (== `main` == `c2592bc` as of the gate; the research's `gui_graphs` fact is pre-merge — amended by scout S7); global `~/.gitconfig` sets `merge.ff=false` (so `git merge --squash` is fatal — the manual battery must not use `--squash` merges; research S3); `gh` CLI auth state UNVERIFIED (bears on T4 only).
- Global decisions: D1–D13 in `02_decisions.md` (`status: resolved`) bind all tasks — all answered at the gate 2026-12-27: D1-A (11 fixed types), D2-A (10 optional scopes), D3-C (`<type>(<scope>): T<n>: <description>`, ≤72 covering the whole heading), D4-A (lowercase imperative, no trailing period), D5-B (`T<n>` advisory — convention + human review, not machine-enforced; shape validated when present), D6-A (optional body, blank-line separation, 72-wrap advisory), D7 (rule 7 deleted from plan.md; rule 8 renumbered → 7), D8-A (shared sh checker + thin wrapper), D9-B (no test artifact — reviewer-run manual battery), D10-A (tip-only CI; push all branches + pull_request + workflow_dispatch), D11-A (agent posts the issue answer, left open; D11-C fallback if no auth), D12-B (no review barriers), D13-A (pass-through: `Merge `/`fixup! `/`squash! `/`Revert "` skip all checks; `revert:` type fully checked).
- Definitions: **task** = one deliverable with one success-check gate and one fresh-reviewer gate; **brief** = this global context + one task file; **budget** = split/merge signals (context share 10-20%, 1-5 files, 600-1,200-token brief, ~150 LOC warning). Domain: `T<n>` = per-plan task id from the active `.agents/plans/<dir>/03_plan*.md` task files (e.g. `T3`); Conventional Commits (CC) 1.0.0 = `<type>[optional scope]: <description>` + optional body + optional footers (https://www.conventionalcommits.org/en/v1.0.0/).

## Timeline

| id | kind | title | depends on | files | success check / user test | size | notes |
|----|------|-------|------------|-------|---------------------------|------|-------|
| T1 | task | [T1 - Document the commit-message convention](./03_plan_T1_document-convention.md) | - | AGENTS.md; doc/implementation/plan.md | grep/diff assertions (T1 brief) | 2 files / ~40 LOC / ~1,200 tokens | D1–D7, D13 |
| T2 | task | [T2 - commit-msg hook + shared checker](./03_plan_T2_commit-msg-hook.md) | T1 | scripts/check-commit-msg.sh; .githooks/commit-msg | reviewer-run manual battery + wrapper check (T2 brief) | 2 files / ~110 LOC / ~1,500 tokens | D5, D8, D9, D13 |
| T3 | task | [T3 - First CI workflow — commit-message check](./03_plan_T3_ci-workflow.md) | T2 | .github/workflows/commit-messages.yml | grep assertions (T3 brief); first green Actions run | 1 file / ~35 LOC / ~1,000 tokens | D10 |
| T4 | task | [T4 - Answer issue #25](./03_plan_T4_answer-issue25.md) | T3 | (optional) issue25-answer.md in plan dir | API: answer comment present on issue #25 | 0–1 files / ~0 LOC / ~900 tokens | D11 |
| T5 | task | [T5 - Align body blank-line wording with the checker](./03_plan_T5_body-blank-wording.md) | T2 | AGENTS.md | grep assertions + checker behavior cases (T5 brief) | 1 file / ~1 LOC / ~900 tokens | reflection follow-up (C2): documents the checker's actual body-blank behavior |

## Findings log (planning)

- [scout S1] Dominant history format `<area>: <desc> (T<n>, issue #N; <evidence>)`; first word lowercase 96/96; `prefix: T<n>` precedent ×27; trailing `(T<n>` ×31 all spaced; 36/231 commits without any task-id token; 7 merges (48–696 ch); 1 revert (`196a19a`); 0 fixup!/squash!; 125/231 subjects >72 ch, median 75, max 3126 — git log census (research S1)
- [scout S1/S6] 231 commits all-refs but 229 on HEAD at research time; `main` tip differed from HEAD then — CI trigger scope was a live decision, resolved by D10=A — `git rev-list --count`
- [scout S2] Ground Rule 7 at `doc/implementation/plan.md:34` (spec's ":27-28" stale): "Commit per task, message = task id and title (e.g. `2.4 transaction id`)"; plan.md + AGENTS.md are living docs; `.agents/plans/<date>_<slug>/` are frozen artifacts — verbatim reads (research S2)
- [scout S2] AGENTS.md is 17 lines (`# Important files` :1, `# Formatting` :9, `# Concurrency` :15); no commit-message section; :12 reformatting rule is the only commit rule — verbatim read (research S2)
- [scout S3] commit-msg hook: `$1` = message file, non-zero exit aborts; invoked by commit/amend/fixup/squash/merge/pull-merge/rebase-reword; NOT by cherry-pick/revert/rebase/am; bypassable (`-n`, hooksPath=/dev/null); editor-path messages contain `#` comment lines to strip; hook cwd = top level; worktrees silently skip missing hooksPath — git-scm.com/docs/githooks + empirical lab git 2.98.0 (research S3)
- [scout S3] `core.hooksPath` = single dir replacing `$GIT_DIR/hooks`, relative → worktree top level; `.githooks/` convention undocumented on git-scm.com (mechanism documented) — git-config(1)/githooks(5) (research S3)
- [scout S4] push `github.sha` = tip; PR default checkout = merge branch, `head.sha` = head tip; checkout fetch-depth default 1; `ubuntu-latest` free for public repos; `workflow_dispatch` for manual runs; rulesets commit-message regex is Enterprise-only — docs.github.com fetched 2026-12-27 (research S4)
- [scout S5] Standard format = git-commit(1) DISCUSSION (CURRENT wording "no more than 50 characters"; spec's "(less than 50 character)" is pre-2.3x); Tim Pope 50/72; Beams 7 rules; CC 1.0.0 type list open; Angular body mandatory except docs (tension with optional-body choice); GitMoji active; NO named convention mandates task IDs in headings — git-scm.com, tbaggery.com, chris.beams.io, conventionalcommits.org, angular contributing-docs, gitmoji.dev (research S5)
- [scout S6] No `.github/`/`.githooks/`/`scripts/`/Makefile/xtask locally or remotely (404); Actions runs total_count 0; 0 `*.sh`, 0 `build.rs`; `core.hooksPath` unset; `.gitignore` does not block `.githooks/`/`.github/`; default branch `main`; issues #7/#8/#10/#19 all exist (open); issue #25 open, 0 comments — ls/find/git/API (research S6)
- [scout S6] Host: git 2.98.0; global `merge.ff=false` (breaks `--squash` merges in tests); amend-to-empty refused without `--allow-empty` — git --version / empirical (research S3/S6)
- [scout S7, Part B] No living doc outside the current plan dir cites rule 7/8 by number or plan.md line numbers (all other hits frozen historical artifacts) → rule-8 renumbering is safe; current branch `commit_messages` == `main` == `c2592bc` (gui_graphs merged + deleted); plan.md unchanged (rule 7 at :34, 387 lines, clean tree) — wid 01MAWTXF221TYVJ0Z0N9SWTS9N (research, Part B amendments)

## Decision log (planning)

Finalized from the queue at the gate 2026-12-27 (`02_decisions.md`, `status: resolved`). All decisions: decider = user, resolved at the gate.

| # | decision | rationale | decider (agent|user) | status (JUSTIFIED | NEEDS_USER resolved) |
|---|----------|-----------|----------------------|----------------------------------|
| D1 | Fixed 11-type CC vocabulary (build, ci, chore, docs, feat, fix, perf, refactor, revert, style, test) | covers history's reformat/revert/chore kinds; CC leaves the list open; fixed list enables hook/CI type-checking | user | JUSTIFIED-from-queue |
| D2 | Scope optional, fixed 10 (proto, core, cli, tui, gui, plugin, docs, plan, state, agents) | matches CC optionality + the repo's real areas; `plugin` covers both plugin crates | user | JUSTIFIED-from-queue |
| D3 | Heading `<type>(<scope>): T<n>: <description>` (double delimiter); ≤72 covers the whole heading | user's decision-3 wording (prefix after the conventional prefix); unambiguous; resolves the spec's 72-char-scope detail | user | JUSTIFIED-from-queue |
| D4 | Lowercase first word, imperative mood (advisory), no trailing period | matches 96/96 lowercase history + Angular summary rule; the two machine-checkable parts go in the hook | user | JUSTIFIED-from-queue |
| D5 | `T<n>` required only for plan-task commits — ADVISORY (convention + human review), not machine-enforced; shape validated when present | machine cannot tell plan-task commits from ad-hoc ones; user chose advisory over enforceable-universal | user | JUSTIFIED-from-queue |
| D6 | Body fully optional; blank-line separation machine-checked; what/why + 72-wrap advisory | issue #25 "optional long body" + decision 4; blank line is the enforceable part (Pope: "critical") | user | JUSTIFIED-from-queue |
| D7 | Ground Rule 7 removed entirely from plan.md (line 34 deleted; rule 8 renumbered → 7) | plan.md is a historical/superseded doc; scout S7: no living doc cites rule numbers; "commit per task" removed with it | user | JUSTIFIED-from-queue |
| D8 | One shared POSIX-sh checker + thin `.githooks/commit-msg` wrapper; CI runs the same script | single source of truth for hook+CI; conventional for git hooks; no new deps | user | JUSTIFIED-from-queue |
| D9 | No automated test artifact — reviewer-run manual battery (exact commands + expected exit codes in T2 brief) | user: tests would be over-engineering; check changes rarely, is used regularly, errors surface fast | user | JUSTIFIED-from-queue |
| D10 | CI checks the TIP commit only; triggers push (all branches) + pull_request (head sha) + workflow_dispatch; ubuntu-latest; no fmt/test gates | honors decision 6 (history out of scope — main carries 124 >72 subjects); user switched off gui_graphs during the gate; fmt/test gates outside decision-5c scope | user | JUSTIFIED-from-queue |
| D11 | Agent posts the issue-#25 answer (gh if authenticated, else D11-C fallback file), leaves the issue open | acceptance met without taking the closure decision; GitHub auto-close fires only via a closing keyword the plan's commits don't carry | user | JUSTIFIED-from-queue |
| D12 | No review barriers — fully unattended plan; acceptance review post-hoc | user: change trivial enough not to warrant barriers | user | JUSTIFIED-from-queue |
| D13 | Pass-through (skip all checks) for first lines starting `Merge `, `fixup! `, `squash! `, `Revert "`; `revert:` type fully checked | keeps git's default merge/fixup/revert workflows working without `--no-verify`; hook fires on merge/fixup, CI checks pushed tips | user | JUSTIFIED-from-queue |

No checkpoints (D12=B, ratified at the gate): the plan runs fully unattended; the acceptance review ("documented and reviewed by me") happens post-hoc at completion. No prototypes proposed: with D1–D6/D13 resolved at the gate, the checker is mechanical; D9=B scopes verification to a manual battery.

## Coverage check

| requirement / user goal | task(s) | how verified |
|-------------------------|---------|--------------|
| Convention adopted + documented in AGENTS.md (decision 1) | T1 | grep assertions (T1 brief); user reviews post-hoc (D12=B) |
| Heading shape `<type>(<scope>): T<n>: <desc>`, ≤72 whole heading (D3) | T1, T2 | T2 battery: valid shapes pass; 72/73-char boundary; malformed `T<n>` fails |
| Fixed type list (D1) + optional scope list (D2) | T1, T2 | T2 battery: unknown type/scope fail |
| Style: lowercase first word, no trailing period (D4) | T1, T2 | T2 battery: uppercase/trailing-period fail |
| Body optional, blank-line separation (D6) | T1, T2 | T2 battery: glued body fails; blank-separated body passes |
| `T<n>` advisory; shape validated when present (D5=B) | T1, T2 | T2 battery: T<n>-less headings pass; malformed `T<n>` fails |
| Mechanically generated messages pass through (D13) | T1, T2, T3 | T2 battery: Merge/`Revert "`/fixup!/squash! pass; `revert:` fully checked |
| Versioned commit-msg hook + install step (decision 5b, D8) | T2 | battery + wrapper integration check; `git config --get core.hooksPath` → `.githooks` |
| CI workflow — repo's first — checks messages (decision 5c, D10) | T3 | grep assertions + first green Actions run (push/workflow_dispatch) |
| Ground Rule 7 removed from plan.md (D7) | T1 | grep: "Commit per task" gone; rule 8 renumbered → 7; diff touches only lines 34-36 |
| Issue #25 answered (acceptance, decision 7) | T4 | API comment check (or D11-C file + user posts) |
| Convention reviewed by user (acceptance, decision 7) | post-plan | D12=B: post-hoc review at completion; no Timeline barrier |
| Existing commits untouched (decision 6) | T3 | tip-only check design; no task rewrites history |

## Handoff

Status: ready
Next: ./04_impl.md