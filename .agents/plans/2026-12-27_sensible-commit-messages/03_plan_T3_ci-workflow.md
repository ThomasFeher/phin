---
type: plan-task
title: First CI workflow — commit-message check
id: T3
---
Plan: [03_plan.md](./03_plan.md)
# T3 - First CI workflow — commit-message check

**Depends on:** T2 (checker exists at `scripts/check-commit-msg.sh`)
**Provisional until:** - (all gate decisions answered 2026-12-27: D10)
**Size:** 1 new file, ~35 YAML LOC, one deliverable (the workflow), brief < 1,200 tokens — within budget.
**Why:** Spec decision 5c + D10=A: the repo's first CI workflow checks the TIP commit of every push and PR head, running the same shared checker (D8-A single source of truth). It is the universal enforcement layer: hooks are bypassable (`--no-verify`) and do not fire on cherry-pick/revert/rebase/am paths (research S3).
**Current state (verified):**
- No `.github/` anywhere (local + remote 404); Actions runs `total_count = 0` — this is genuinely the first workflow (research S4/S6).
- Workflow discovery: files must be in `.github/workflows/` with `.yml`/`.yaml` extension (research S4, quickstart.md:52-54).
- Event facts (research S4): push → `github.sha` = "Tip commit pushed to the ref"; pull_request → default checkout is the MERGE branch, `github.event.pull_request.head.sha` = head-branch tip ("To test only the head branch commits without simulating a merge, check out the head branch using `github.event.pull_request.head.sha`"); `actions/checkout` fetch-depth default 1 (sufficient for tip-only); `ubuntu-latest` standard runners free for public repos; `workflow_dispatch` adds a manual-run trigger.
- Checker contract (T2): `sh scripts/check-commit-msg.sh <message-file>` → exit 0 pass / 1 format violation / 2 usage error; pass-through for `Merge `/`fixup! `/`squash! `/`Revert "` first lines (D13), so merge/revert tips pass.
- `.gitignore` does not ignore `.github/` (research S6). Repo is public → free minutes (research S4). Current branch `commit_messages` == `main` == `c2592bc` (scout S7).
**Already done / do not redo:** No CI exists (research S4/S6) — nothing to migrate or reconcile. Do not add cargo fmt/test gates to this workflow (spec decision 5c scopes CI to commit messages; widening was not queued at the gate). Do not re-implement check logic in YAML — call the T2 script. Do not add a fixture self-test step (D9=B: no test artifact exists; the battery is reviewer-run locally).
**Files:**
- Create: `.github/workflows/commit-messages.yml`.
- Modify: none. Read first: `scripts/check-commit-msg.sh` (T2), `AGENTS.md` `# Commit messages` (convention naming).

**Interfaces:**
- Consumes: `scripts/check-commit-msg.sh <message-file>` (T2); `github.sha` (push), `github.event.pull_request.head.sha` (pull_request), `actions/checkout`.
- Produces: the `commit-messages` workflow (name shown in the GitHub Actions tab and available as a future required check); no repo symbols.

**Implementation brief:**
1. Create `.github/workflows/commit-messages.yml` (D10-A):
   - `name: commit-messages`
   - `on:` → `push` (all branches), `pull_request`, `workflow_dispatch`.
   - One job `check-commit-messages`: `runs-on: ubuntu-latest`.
   - Steps:
     a. Checkout: `uses: actions/checkout@v7` (version pin per research S4: docs reusables pin `@v6`, checkout README examples use `@v7` as of 2026-12-27 — at implementation time use the current major shown in the actions/checkout README; default fetch-depth 1 suffices for tip-only checking) with `ref: ${{ github.event.pull_request.head.sha || github.sha }}` — push/dispatch → `github.sha`; PR → head-branch tip, NOT the synthetic merge commit (research S4: checkout README:310-316).
     b. Tip check: `run: git log -1 --pretty=%B > "$RUNNER_TEMP/msg" && sh scripts/check-commit-msg.sh "$RUNNER_TEMP/msg"` — extracts the checked-out tip's full message (subject + body; no comment lines in this non-editor path) and runs the same checker the hook uses.
   - No `permissions:` block beyond default (read-only checkout); keep the workflow minimal.
2. Verify YAML structure locally with the grep assertions below (python3+PyYAML availability is UNVERIFIED on this host, so grep is the primary gate; the first real validation is the `workflow_dispatch` run).
3. Commit with a convention-following message, e.g. `ci: T3: add commit-messages workflow`.
4. Hand-off note (for the finalize summary, not a file): after push, the user can trigger Actions → commit-messages → Run workflow (`workflow_dispatch`) to see it green before any real commit depends on it.

**Pinned decisions:** D10 (tip-only scope; triggers push/pull_request/workflow_dispatch; no fmt/test gates) — as answered; checker contract pinned by T2/D8; D9=B (no self-test step).
**Edge cases / failure modes:** PR events check out the merge branch by default — the `ref:` expression must redirect to `head.sha` or the check validates a synthetic merge commit (research S4); `git log -1 --pretty=%B` on a shallow clone (fetch-depth 1) still yields the tip message — fine for tip-only; merge/revert tips pass via the checker's D13 pass-through; a fork PR with `pull_request` (not target) has a read-only GITHUB_TOKEN — checkout + run still work (no writes needed); if the user later wants range checking, `pull_request.base.sha` is UNVERIFIED in docs (research gaps) and fetch-depth 0 would be needed — out of scope here.
**Tests / acceptance criteria:**
- `test -f .github/workflows/commit-messages.yml` → exit 0.
- `grep -q 'workflow_dispatch' .github/workflows/commit-messages.yml` and `grep -q 'pull_request' .github/workflows/commit-messages.yml` and `grep -q 'push' .github/workflows/commit-messages.yml` → exit 0 (all three triggers present).
- `grep -q 'runs-on: ubuntu-latest' .github/workflows/commit-messages.yml` → exit 0.
- `grep -q 'scripts/check-commit-msg.sh' .github/workflows/commit-messages.yml` → exit 0 (the T2 checker is referenced).
- `grep -q 'pull_request.head.sha' .github/workflows/commit-messages.yml` → exit 0 (PR ref redirection present).
- Optional if PyYAML present: `python3 -c "import yaml; yaml.safe_load(open('.github/workflows/commit-messages.yml'))"` → exit 0 (UNVERIFIED availability; skip with a note if absent).
- End-to-end (user-observable, post-push): the Actions tab shows a green `commit-messages` run for the push that lands the workflow, and a manual `workflow_dispatch` run is green.
**Success check:** the grep/file assertions pass; final confirmation is the first green Actions run (push or workflow_dispatch).
**Review focus:** the PR-event ref redirection (head.sha vs merge branch); that no check logic is duplicated in YAML; that the workflow cannot fail on historical commits (tip-only honors decision 6); trigger set matches D10; no fmt/test gates leaked in.
**Out of scope:** cargo fmt/test gates (not queued at the gate); range checking of all PR commits (D10-B rejected shape); a fixture self-test step (D9=B); branch-protection required-check setup (needs GitHub auth; user's choice); any Rust code.
**References:** research S4 (events, checkout, runners, billing, server-side rulesets), S6 (first-workflow verification, .gitignore), S3 (hook bypass rationale); spec decision 5c; gate answers D8/D9/D10 in `02_decisions.md`.