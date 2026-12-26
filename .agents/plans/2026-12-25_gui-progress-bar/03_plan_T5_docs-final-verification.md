---
type: plan-task
title: Architecture doc update + final serial verification
id: T5
---
Plan: [03_plan.md](./03_plan.md)
# T5 - Architecture doc update + final serial verification

**Depends on:** T4
**Provisional until:** B1
**Size:** 1 file, ~10-30 LOC of doc text, ~650-token brief — deliberately small; the deliverable is the verified whole-plan state.
**Why:** Architecture docs are source of truth and must stay current (AGENTS.md:3-7); prior GUI features updated `architecture.md` in one sentence. This task lands that sentence (now covering GUI, TUI, and CLI per D1=C) and proves the whole plan green under the repo's exact gates.
**Current state (verified):**
- `doc/architecture/architecture.md:254` already states the UI renders core `progress` events; egui decision `:416-420`, no-financial-logic `:242-244` — none of these need changing, only the progress-rendering sentence gains the bar facts.
- `doc/architecture/core-protocol.md:240-268` (progress/terminal contract) needs NO change under D5-A (wire unchanged). Do not touch it, `plugin-protocol.md`, or `data-files.md`.
- Gates: `cargo fmt --all -- --check` clean before commit (AGENTS.md:11); `cargo test --workspace` SERIAL, never two invocations at once (AGENTS.md:13, plugin-contract races on shared fixtures).
**Already done / do not redo:** per-task fmt/test gates in T1-T4 (this task is the whole-workspace confirmation, not a re-run of their internals); manual GUI observations from T2/B1 and CLI PTY observations from T4 (cite, don't redo).
**Files:**
- Modify: `doc/architecture/architecture.md` (the UI/progress paragraph around `:254` only)
- Read first: `doc/architecture/architecture.md:240-260`, `AGENTS.md:3-17`
**Interfaces:**
- Consumes: final shipped behavior from T1-T4 exactly as implemented (including the D8=B indicatif dependency in cli).
- Produces: one updated doc passage of 1-3 sentences, e.g.: "The GUI renders each `progress` event's latest-phase fraction as a bar below the status line (`done/total` of the most recent frame, percentage + fraction + context label, MiB for `unit:\"bytes\"`); while busy with no fraction yet the bar shows an animated `working…`; it clears on the command terminal. Progress events are not written to the GUI event log (the live status line still carries them). The TUI Prompt screen shows the same fraction as a gauge row (its Assign screen appends the fraction as text) and likewise trims progress lines from its live log. The CLI draws the same fraction as a bar on stderr only when stdout and stderr are both terminals (`TERM` usable), trimming stdout progress lines in that case only; piped CLI output keeps its text progress lines byte-for-byte." Keep to 1-3 sentences (trim wording to fit), match surrounding doc tone, add no new section.
**Implementation brief:**
1. Edit only the `:254` paragraph per Interfaces wording, naming exactly the surfaces shipped (GUI, TUI Prompt/Assign text, CLI both-TTY stderr bar). If any surface was descoped by a logged amendment during implementation, the sentence must match reality — no surface claimed that wasn't built. Do not touch core-protocol.md/plugin-protocol.md/data-files.md (D5-A).
2. Run `cargo fmt --all -- --check` (fix via `cargo fmt --all` in a SEPARATE commit from task changes per AGENTS.md:12 — if fmt changes anything, that commit is reformatting-only and noted in `04_impl.md`).
3. Run `cargo test --workspace` once, serially, to completion. Record the summary line (tests passed/failed counts) in `04_impl.md`.
4. Cross-check the final diff file list against the Timeline files column (gui model/view/tests, cli render.rs + Cargo.toml/Cargo.lock/main.rs, tui app/tests, architecture.md) — any extra file touched (e.g. a main.rs literal fix, indicatif transitive crates beyond the expected four) must be explained in `04_impl.md`; unexplained scope creep fails this task.
**Pinned decisions:** D1=C (all three surfaces named), D2-A + D7-A (trim clauses per surface), D5-A (protocol docs untouched), D8=B (CLI indicatif, both-TTY). Provisional until B1.
**Edge cases / failure modes:** workspace test flake from parallel invocation (never run two; if a plugin_contract failure appears, re-run serially once before concluding); fmt-only churn leaking into feature commits (separate commit rule); doc sentence claiming the CLI bar unconditionally (must carry the both-TTY/piped-unchanged qualifier).
**Tests / acceptance criteria:** `cargo fmt --all -- --check` exit 0; `cargo test --workspace` exit 0 serial run.
**Success check:** `cargo fmt --all -- --check` && `cargo test --workspace` (serially, both exit 0)
**Review focus:** doc sentence matches shipped behavior per D1/D2/D7/D8 exactly; protocol docs untouched; diff file list reconciles with the Timeline (incl. Cargo.lock indicatif subtree accounted for).
**Out of scope:** any code change (defects found here go back to their owning task as logged amendments, not fixed sideways in T5); README/changelog edits (none exist for this feature).
**References:** `doc/architecture/architecture.md:242-254,416-420`; `AGENTS.md:3-17`; 04_impl.md manual-run records from T2/T4.
