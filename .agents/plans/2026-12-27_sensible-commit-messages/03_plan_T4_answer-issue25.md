---
type: plan-task
title: Answer issue #25 (the two convention questions)
id: T4
---
Plan: [03_plan.md](./03_plan.md)
# T4 - Answer issue #25 (the two convention questions)

**Depends on:** T3 (so the answer can truthfully cite both enforcement layers)
**Provisional until:** - (all gate decisions answered 2026-12-27: D11)
**Size:** 0-1 files (the answer comment; optionally `issue25-answer.md` in the plan dir only under the D11-C fallback), ~0 production LOC, brief < 1,200 tokens — within budget.
**Why:** Spec acceptance (decision 7): "issue #25 answered". Issue #25 asks two questions: (1) "Has that format a certain name?" (the short-heading/blank-line/optional-body format), (2) "Are there additional commonly used formats we could use here?" The answer content is fixed by the spec's desired behavior + research S5 facts + the final committed convention.
**Current state (verified):**
- Issue #25: https://github.com/ThomasFeher/phin/issues/25 — state OPEN, title "Sensible commit messages", labels `enhancement` + `good first issue`, **0 comments** as of research (S5/S6, fetched 2026-12-27). Body verbatim in `00_spec.md:10-18`.
- Answer facts (research S5, all with URLs): the described format IS the standard/default git commit message format — git-commit(1) DISCUSSION CURRENT wording: "a single short (no more than 50 characters) line summarizing the change, followed by a blank line and then a more thorough description" (https://git-scm.com/docs/git-commit); Tim Pope's 50/72 note ("The blank line separating the summary from the body is critical…", https://tbaggery.com/2008/04/19/a-note-about-git-commit-messages.html); Beams' seven rules (https://chris.beams.io/posts/git-commit/). Named alternatives: Conventional Commits 1.0.0 (https://www.conventionalcommits.org/en/v1.0.0/), the Angular convention (body mandatory except docs — do NOT cite it as support for the optional-body choice), GitMoji (active, ~16.8k stars, https://gitmoji.dev/). No named convention mandates a task ID in the heading (CC: refs are footers; Angular: footer "Fixes #<issue number>"; Beams: metadata at the bottom; Jira-style prefixes exist only as team-level tooling, no named standard).
- Quote-drift fact (research S5): the spec's "(less than 50 character)" git quote is the pre-~2.3x man-page wording; the CURRENT git-scm.com wording is "(no more than 50 characters)" — the posted answer must use the current wording or cite the version.
- Auth state: `gh` CLI authentication on this host UNVERIFIED (research gaps) — check `gh auth status` at implementation time; if unauthenticated and no token, fall back to D11-C (produce the text for the user).
- Closure mechanics (D11 rationale, user): GitHub auto-close fires only when a commit/PR landing on the default branch carries a closing keyword (e.g. `closes #25`); the plan's task commits carry none, so the issue stays open until the user closes it or merges with such a keyword — consistent with D11=A (leave open).
**Already done / do not redo:** The answer content is researched — do not re-research. Issue #25 had 0 comments at research time (re-check at post time in case the user commented). Do NOT close the issue (D11=A). Do not reply to other issues (#7/#8/#10/#19 exist but are out of scope).
**Files:**
- Create (only if D11-C fallback): `.agents/plans/2026-12-27_sensible-commit-messages/issue25-answer.md` — the final answer text for the user to paste.
- Modify: none. Read first: `00_spec.md` (Desired behavior + Gate amendments), `01_research.md` (S5 findings), `AGENTS.md` `# Commit messages` (T1 — the answer cites the COMMITTED text).

**Interfaces:**
- Consumes: the convention as committed in T1 (`AGENTS.md` `# Commit messages`), the enforcement as committed in T2/T3 (`.githooks/commit-msg`, `.github/workflows/commit-messages.yml`), research S5 quotes/URLs.
- Produces: one GitHub issue comment on issue #25 (or, D11-C fallback, `issue25-answer.md`); no repo symbols.

**Implementation brief:**
1. Re-check issue state: `gh issue view 25 --repo ThomasFeher/phin --comments` (or API) — confirm still open and note any new comments.
2. Check posting ability: `gh auth status` — if authenticated, proceed to post; else check for a `GITHUB_TOKEN`-style API token; if neither, switch to the D11-C fallback (step 6).
3. Compose the answer comment (content fixed by spec + S5; cite the COMMITTED convention, adjust if the final text differs):
   - Q1 ("Has that format a certain name?"): Yes — it is the standard/default git commit message format, documented in git-commit(1) DISCUSSION (quote the CURRENT wording: "a single short (no more than 50 characters) line … followed by a blank line and then a more thorough description"); reinforced by Tim Pope's "A Note About Git Commit Messages" (50/72; blank line "critical") and Chris Beams' "Seven rules of a great Git commit message".
   - Q2 ("additional commonly used formats"): Conventional Commits 1.0.0 (`<type>[optional scope]: <description>` + body + footers; type list open); the Angular convention (same header, mandatory body except docs, footer for issue refs); GitMoji (emoji type prefixes; active project). Note: no named convention mandates a task ID in the heading — issue/ticket refs are conventionally footers/metadata (CC example "Refs: #123"; Angular "Fixes #<issue number>"; Beams: references at the bottom).
   - What this repo adopts: Conventional Commits structure + the per-plan task ID as a `T<n>: ` element after the prefix (`<type>(<scope>): T<n>: <description>`, ≤72 chars; `T<n>` recommended for plan-task commits, advisory elsewhere), body optional (what/why), documented in `AGENTS.md` `# Commit messages`, enforced by a versioned `commit-msg` hook (`.githooks/`, install via `git config core.hooksPath .githooks`) and a CI workflow (`.github/workflows/commit-messages.yml`) checking pushed commit tips. Mention the commits that landed the convention (T1/T2/T3 short SHAs).
   - Keep it concise (a forum comment, not an essay); link the sources by URL.
4. Post (D11-A): `gh issue comment 25 --repo ThomasFeher/phin --body-file <file>` (or API POST). Leave the issue OPEN — say so in the finalize summary (closure is the user's; auto-close would need a `closes #25` keyword on a default-branch landing, which the plan's commits don't carry).
5. Verify: `gh issue view 25 --comments` (or `GET /repos/ThomasFeher/phin/issues/25/comments`) shows the new comment.
6. D11-C fallback (no auth): write the final comment text to `.agents/plans/2026-12-27_sensible-commit-messages/issue25-answer.md`, tell the user in the finalize summary to paste it at https://github.com/ThomasFeher/phin/issues/25, and mark the task's success check as user-pending.
7. Commit any created file (D11-C only) with a convention-following message, e.g. `docs: T4: record issue 25 answer text`.

**Pinned decisions:** D11 (agent posts via gh if authenticated, else D11-C fallback; issue left open) — as answered; answer content pinned by spec decision + research S5 (cite current git wording, not the stale one) + the committed T1 convention.
**Edge cases / failure modes:** no gh auth → D11-C fallback (do not fail the plan); user commented on #25 since research → answer should acknowledge/reply in-thread rather than duplicate; posting succeeds but verification fails (rate limit) → retry once, then report; the answer must describe the enforcement as committed (read the final AGENTS.md text, not the draft briefs); do not claim Angular supports the optional body (its body is mandatory except docs — S5 tension).
**Tests / acceptance criteria:** `gh api repos/ThomasFeher/phin/issues/25/comments --jq '.[].user.login'` (or equivalent) lists a new comment authored by the posting identity; OR (D11-C) `test -f .agents/plans/2026-12-27_sensible-commit-messages/issue25-answer.md` and the user confirms posting.
**Success check:** issue #25 carries the answer comment (API-verified), or the D11-C file exists and the user has been told to post it.
**Review focus:** the answer quotes the CURRENT git-commit(1) wording (not "(less than 50 character)"); the named-formats list matches S5 (CC/Angular/GitMoji) and does not overclaim (no named convention mandates task IDs in headings); the repo-adoption paragraph matches the final committed convention (D3=C shape, D5=B advisory `T<n>`); the issue was left open.
**Out of scope:** closing the issue (D11=A); changing the convention; any Rust code; replying to other issues.
**References:** research S5 (all quotes + URLs), S6 (issue state, API), spec Desired behavior + Gate amendments + decision 7; gate answer D11 in `02_decisions.md`.