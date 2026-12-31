# Important files

* `doc/architecture/architecture.md`: architecture documentation
    * adhere to that at all time
    * if changes are necessary ask the user
    * keep up to date at all time
* `doc/architecture/core-protocol.md`, `doc/architecture/plugin-protocol.md`, `doc/architecture/data-files.md`: interface documentation (part of the architecture, source of truth for the protocols and the data files)
* Frozen workflow specs live in `doc/specs/`.

# Formatting

* All Rust in this workspace is formatted with `rustfmt` (default settings, edition 2024).
  Run `cargo fmt --all` before committing; `cargo fmt --all -- --check` must be clean.
* Keep reformatting in its own commit, separate from task changes.
* Run `cargo test --workspace` **serially** — never two cargo-test invocations at once: daemon lifecycle and plugin-contract tests race on shared daemon/scratch fixtures (observed false `plugin_contract` failures).
* Prose follows Semantic Line Breaks (https://github.com/sembr/specification): one sentence per line in Markdown documents and code comments.
  Write each sentence on its own line and do not hard-wrap mid-sentence; long lines are fine.
  This covers prose only — code, tables, fenced and indented code blocks, and the frozen `doc/specs/` are exempt.

# Commit messages

* Heading format: `<type>(<scope>): T<n>: <description>` — the scope is optional; when absent, omit the parens entirely (never write `feat():`).
  The task id `T<n>` is `T` + digits + an optional letter (e.g. `T3`, `T12d`) — the per-plan task id from the active `.agents/plans/<dir>/03_plan*.md` task file.
  The whole heading — type, scope, `T<n>`, and description together — must be ≤ 72 characters.
* `T<n>` applicability: commits that implement a task of an active plan (plan-task commits) carry `T<n>`.
  This is advisory — convention + human review; the machine cannot tell plan-task commits from ad-hoc ones, so the presence of `T<n>` is NOT machine-enforced.
  Non-plan commits (merges, reverts, reformatting, chores, ledger commits) need no `T<n>`.
* Types (fixed list; anything else is rejected): `build, ci, chore, docs, feat, fix, perf, refactor, revert, style, test`.
* Scopes (optional; validated when present): `proto, core, cli, tui, gui, plugin, docs, plan, state, agents` — both plugin crates use `plugin`; omit the scope for cross-cutting or non-code commits.
* Description style: lowercase first word, imperative mood, no trailing period.
  Tense is advisory — only the lowercase first word and the no-trailing-period rule are machine-checked.
* Body: optional.
  When present, it is separated from the heading by a blank line (machine-checked: a body glued to the heading is rejected; extra blank lines are tolerated) and describes what was done and why — not test or reviewer evidence (that evidence is dropped).
  Wrap body lines at ~72 characters (advisory).
* Mechanically generated messages: a message whose first line starts with `Merge `, `fixup! `, `squash! `, or `Revert "` passes the checker untouched (git's default merge/fixup/revert messages).
  Commits using the `revert:` type are checked like any other.
* Enforcement: local enforcement via the versioned `commit-msg` hook in `.githooks/`, installed once per clone with `git config core.hooksPath .githooks`; CI backstop via `.github/workflows/commit-messages.yml` (checks the tip commit of pushes and PR head tips, and PR titles on pull_request events — pushes/PRs/workflow_dispatch).
  The hook does not fire on cherry-pick/revert/rebase/`am` paths and is bypassable with `--no-verify`, so CI is the universal layer.
* Pull requests: the PR title must itself satisfy the heading rules.
  This repo merges via merge commits only (squash/rebase disabled), and its merge settings (`merge_commit_title=PR_TITLE`, `merge_commit_message=PR_BODY`) build the merge commit's message from the PR title and body; GitHub appends ` (#<PR>)` to the title, which counts toward the 72-char limit.
  A free-form PR title therefore fails the CI tip check on main after the merge — the `commit-messages` workflow checks PR titles on `pull_request` events, so a violation fails before the merge instead.
* Example — good: `feat(gui): T3: add cashflow graph`.
  Counter-example: the old 392-char `aee97dd` style (`gui: … (T7, issue #18; cargo test … reviewer APPROVE)`) — evidence belongs in the body or nowhere.

# Concurrency

* `cli::session::Client` is not `Send` (its `transport::Connection` holds an `Rc` clock).
  Any thread that uses a client must create/own it on itself and communicate via channels — see the tui/gui worker pattern (issue #21).

# GUI layout (egui)

* An `egui::Window` renders at its content's min size (`Area::end` → `content_ui.min_size()`), so `default_size` does NOT make it open tall — floor the content height with `ui.set_min_height` instead.
* `Ui::horizontal` allocates its child band only `spacing().interact_size.y` (20 px in egui 0.38) tall, so a `ScrollArea` inside (auto_shrink default) collapses to its ~64 px floor no matter how tall the window is.
  Use `ui.horizontal_top` for two-column layouts (full available height), and cap the wide column with `ui.set_max_width` so the narrow column isn't starved.
* Verified against egui 0.38; re-check the egui registry source after an egui upgrade.

# Plan documents

* Commit `.agents/plans/` plan documents with the implementation.
