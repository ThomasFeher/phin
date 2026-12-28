---
type: plan-task
title: commit-msg hook + shared checker
id: T2
---
Plan: [03_plan.md](./03_plan.md)
# T2 - commit-msg hook + shared checker

**Depends on:** T1 (convention text committed in `AGENTS.md`)
**Provisional until:** - (all gate decisions answered 2026-12-27: D5, D8, D9, D13; regex content pinned by D1–D4, D6 via the T1 convention text)
**Size:** 2 new files, ~110 sh LOC (checker ~100, wrapper ~10), one deliverable (working local enforcement), brief ~1,500 tokens — within the 1,600 cap (the manual battery IS the acceptance criteria, required by D9=B: named commands + expected outputs).
**Why:** Spec decision 5b + D8=A: a versioned `commit-msg` hook (thin wrapper) calling one shared POSIX-sh checker enforces the format locally; the same checker runs in CI (T3). The hook is the per-commit layer; CI is the pushed-boundary backstop because hooks are bypassable and do not fire on cherry-pick/revert/rebase/am (research S3).
**Current state (verified):**
- No hooks exist: `.git/hooks/` contains only `*.sample`; `core.hooksPath` unset; no `.githooks/`; repo has 0 `*.sh` and 0 `build.rs` (research S3/S6).
- Hook interface (research S3, githooks(5) + empirical git 2.98.0): hook receives `$1` = path to the message file; non-zero exit aborts the commit; hook cwd = working-tree top level; **editor-path message files contain `#` comment lines that must be stripped before checking** (`-m`/`-F` files contain only the message); invoked by `git commit` (incl. `--amend`, `--fixup`, `--squash`), `git merge`, `git pull` (merge path), `rebase -i` reword; NOT invoked by cherry-pick, revert, plain rebase, `pull --rebase`, `am` under a custom hooksPath; bypassed by `-n`/`--no-verify`.
- `core.hooksPath` (git-config(1)): single directory replacing `$GIT_DIR/hooks`; relative path resolves against the working-tree top level; in linked worktrees it resolves against the worktree top level and **silently no-ops if `.githooks/` is not checked out there** (research S3).
- Convention to enforce (T1, final per gate): heading `<type>(<scope>): T<n>: <description>` or `<type>(<scope>): <description>` (T<n> optional/advisory per D5=B; when present it MUST use the `T<n>: ` element form per D3=C); types `build, ci, chore, docs, feat, fix, perf, refactor, revert, style, test` (D1); scopes optional from `proto, core, cli, tui, gui, plugin, docs, plan, state, agents` (D2); whole heading ≤ 72 characters; description lowercase first word, no trailing period (D4); body optional, must follow a blank line (D6); pass-through (D13): first line starting `Merge `, `fixup! `, `squash! `, or `Revert "` skips all checks; `revert:` type fully checked.
- Host constraints (research S3): global `merge.ff=false` makes `git merge --squash` fatal (the battery must not use `--squash` merges); git 2.98.0 refuses amending to an empty commit without `--allow-empty`.
**Already done / do not redo:** Nothing exists to reuse (research S3/S6). Do not duplicate checker logic in the hook file (D8-A: thin wrapper only). Do NOT create a test-script artifact (D9=B: manual battery only). Do not modify the convention text (T1 owns it) — if enforcement reveals an ambiguity, record it for the orchestrator, do not silently reinterpret.
**Files:**
- Create: `scripts/check-commit-msg.sh` — the checker: `check-commit-msg.sh <message-file>`; exit 0 = pass, exit 1 = format violation (one-line reason on stderr), exit 2 = usage error.
- Create: `.githooks/commit-msg` — wrapper: `#!/bin/sh` + `exec sh "$(git rev-parse --show-toplevel)/scripts/check-commit-msg.sh" "$1"` (git invokes hooks with cwd = top level; `rev-parse` keeps it robust for manual runs from a subdir).
- Modify: none. Read first: `AGENTS.md` `# Commit messages` section (T1), `02_decisions.md` (D1–D6, D8, D9, D13 answers).

**Interfaces:**
- Consumes: the convention rules as committed in T1's `# Commit messages` section; git's message-file contract (`$1` path, `#` comment lines).
- Produces: `scripts/check-commit-msg.sh <message-file>` (exit 0/1/2 + stderr reason) — consumed by `.githooks/commit-msg` (T2) and by `.github/workflows/commit-messages.yml` (T3); the installed `core.hooksPath=.githooks` repo config.

**Implementation brief:**
1. `scripts/check-commit-msg.sh` (POSIX sh, `#!/bin/sh`, no bashisms, coreutils/awk/sed only):
   - Usage guard: exactly one argument (message-file path); file must exist and be readable, else exit 2 with a usage error on stderr.
   - Read the message; strip lines beginning with `#` (git's default comment char) and trailing blank lines; strip `\r` (CRLF safety). The first remaining line is the heading; anything after it is the body region.
   - Empty result (no heading) → exit 1 ("no commit message heading").
   - Pass-through (D13), checked FIRST: heading starts with `Merge `, `fixup! `, `squash! `, or `Revert "` → exit 0 (skip all checks).
   - Heading regex (single alternation; D1/D2/D3/D5): `^(build|ci|chore|docs|feat|fix|perf|refactor|revert|style|test)(\((proto|core|cli|tui|gui|plugin|docs|plan|state|agents)\))?: (T[0-9]+[a-z]?: )?.+` — empty scope parens fail (the scope group requires non-empty content); no-space-after-colon (`feat(gui):T3: …`) fails; the optional task-id element is `T<digits><optional letter>:` followed by a space.
   - Task-id hybrid rejection (D3=C "unambiguous"): after splitting heading → description, the description must NOT start with `T` followed by a digit or a colon (`^T[0-9]` or `^T:`) — a task id is either the canonical `T<n>: ` element or absent entirely; `feat(gui): T3 add graph` (hybrid, no colon) and `feat(gui): T: add graph` (malformed) both exit 1 with "task id must use the `T<n>: ` form".
   - Length: heading ≤ 72 CHARACTERS (not bytes): measure with `wc -m` under a UTF-8 locale (`LC_ALL=C.UTF-8` or the host locale; document the choice in a comment; history subjects are overwhelmingly ASCII).
   - Style (D4): first character of the description (text after `: ` or after `T<n>: `) must not be A-Z; description must not end with `.`.
   - Body (D6): if a non-blank body region exists, the line immediately before the first body line must be blank (reject body glued to heading; 2+ blank lines are acceptable). Body content/wrap is advisory (no enforcement).
   - Failures exit 1 with a specific one-line stderr reason (e.g. "heading over 72 chars", "unknown type 'xyz'", "body not separated by a blank line", "task id must use the `T<n>: ` form").
2. `.githooks/commit-msg`: `#!/bin/sh` + `exec sh "$(git rev-parse --show-toplevel)/scripts/check-commit-msg.sh" "$1"`; `chmod +x` both files (git ignores non-executable hooks — research S3).
3. Install step (run as part of this task): `git config core.hooksPath .githooks` (repo-local); verify `git config --get core.hooksPath` → `.githooks`.
4. Commit the two files with a convention-following message (the hook is now active and checks it): e.g. `chore: T2: add commit-msg hook and checker`.

**Pinned decisions:** D5 (`T<n>` advisory — never required by the checker), D8 (shared sh checker + thin wrapper), D9 (no test artifact — manual battery below), D13 (pass-through list) — as answered; regex content pinned by D1–D4, D6 via the T1 convention text.
**Edge cases / failure modes:** `#` comment lines in editor-path messages must be stripped (else false rejects — research S3); CRLF line endings (strip `\r`); Unicode in headings (count characters via `wc -m`, not bytes); hook must never open an editor or hang (pure text processing); worktrees lacking `.githooks/` silently skip hooks (documented git behavior — CI backstop covers it); `--no-verify` bypasses locally (documented — CI is the universal layer); do not use `git merge --squash` in any verification (host `merge.ff=false` makes it fatal); the wrapper's `git rev-parse` fails outside a worktree — manual runs must be from inside the repo (the battery `cd`s to /tmp for checker cases but runs wrapper cases from the repo root).
**Tests / acceptance criteria (D9=B — reviewer-run manual battery; exact commands + expected exit codes):**
Setup from the repo root: `REPO=$(git rev-parse --show-toplevel); CHK="$REPO/scripts/check-commit-msg.sh"; mkdir -p /tmp/t2-cm && cd /tmp/t2-cm`
- Pass cases (each `sh "$CHK" <file>` must exit **0**):
  - `p01` `feat(gui): T3: add cashflow graph` (canonical task-id form)
  - `p02` `fix: T2: correct ledger total` (no scope)
  - `p03` `docs(plan): T1: document commit messages`
  - `p04` `chore(state): T12d: record reflection outcome` (subtask suffix + scope — corrected from `state: …` by amendment C1 in 04_impl.md: `state` is a D2 scope, not a D1 type)
  - `p05` `Merge branch 'gui_graphs': render analyze results (T1-T7; closes #18)` (pass-through)
  - `p06` `Revert "feat(gui): T1: add graph.rs"` (pass-through)
  - `p07` `fixup! feat(gui): T3: add cashflow graph` (pass-through)
  - `p08` `revert: feat(gui): T1: add graph.rs` (`revert:` type, fully checked, valid)
  - `p09` `feat(gui): add cashflow graph` (no `T<n>` — valid, D5=B advisory)
  - `p10` `feat(gui): T3: add graph` + blank line + `Did what and why.` (body after blank line)
  - `p11` `# Please enter the commit message` + `# (with comments)` + `feat(gui): T3: add graph` (comment-line stripping)
  - `p12` `feat(gui): T3: ` + 57 `a` characters (exactly 72 chars: `printf 'feat(gui): T3: %s\n' "$(printf 'a%.0s' $(seq 1 57))"`)
- Fail cases (each must exit **1** with a reason on stderr):
  - `f01` `Feat(gui): T3: add cashflow graph` (uppercase first word)
  - `f02` `feat(gui): T3: add cashflow graph.` (trailing period)
  - `f03` `feat(gui): T3: ` + 58 `a` characters (73 chars — `seq 1 58`)
  - `f04` `xyz(gui): T3: add cashflow graph` (unknown type)
  - `f05` `feat(unknown): T3: add cashflow graph` (unknown scope)
  - `f06` `feat(gui):T3: add cashflow graph` (no space after colon)
  - `f07` `feat(): T3: add cashflow graph` (empty scope parens)
  - `f08` `feat(gui): T: add graph` (malformed task id — no digits)
  - `f09` `feat(gui): T3 add graph` (task-id HYBRID — `T3` without the `: ` element; D3=C)
  - `f10` `feat(gui): T3: add graph` + `body glued to heading` (no blank line before body)
  - `f11` empty file (no heading)
- Usage cases (must exit **2**): `sh "$CHK"` (no argument); `sh "$CHK" /nonexistent/file`.
- Wrapper integration (from the repo root — the wrapper needs `git rev-parse`): `printf 'bad message\n' > /tmp/t2-cm/w1; sh .githooks/commit-msg /tmp/t2-cm/w1` → non-zero; `printf 'docs: T2: verify hook fires\n' > /tmp/t2-cm/w2; sh .githooks/commit-msg /tmp/t2-cm/w2` → 0.
- `git config --get core.hooksPath` → `.githooks`.
**Success check:** the reviewer runs the battery above end to end; every case matches its expected exit code (p01–p12 → 0, f01–f11 → 1, usage → 2), the wrapper integration check matches, and `core.hooksPath` is set.
**Review focus:** pass-through detection happens BEFORE all other checks (D13); comment-line stripping; character-vs-byte length measurement (`wc -m`); `T<n>` is never required (D5=B) but its shape is validated when present and hybrids are rejected (D3=C); the wrapper adds no logic of its own (D8-A single source of truth); no test artifact created (D9=B); no verification step creates commits on the user's branch.
**Out of scope:** CI workflow (T3); convention text changes (T1); any Rust code; modifying git's global config; enforcing body wrap or tense (advisory per D6-A/D4-A); creating a test-script file (D9=B).
**References:** research S3 (hook mechanics, empirical lab), S1 (history: `T12a-d` subtasks, merge/revert subjects), S6 (no existing scripts); spec decision 5b; gate answers D1–D6, D8, D9, D13 in `02_decisions.md`.