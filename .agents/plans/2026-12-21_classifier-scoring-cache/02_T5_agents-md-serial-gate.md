---
type: plan-task
title: AGENTS.md gains the serial-gate rule for cargo test
id: T5
---
Plan: [02_plan.md](./02_plan.md)
# T5 - AGENTS.md gains the serial-gate rule for cargo test

**Depends on:** -
**Provisional until:** -
**Size:** 1 file, ~3 lines — a user-accepted persistence follow-up task (decision I3), not part of issue #20's code.
**Why:** persistence reflection at the all-DONE report found one strong-evidence candidate: parallel `cargo test --workspace` invocations race on shared daemon/scratch fixtures and produced a false `plugin_contract` failure (T1 review), and the serial rule had to be repeated in every later brief (T2-T4). The user accepted persisting it to `AGENTS.md`.

**Current state (verified):**
- `AGENTS.md` (repo root) has "Important files" and "Formatting" sections; the Formatting section states `cargo fmt --all -- --check` must be clean and keeps reformatting separate. It says nothing about test concurrency.
- Evidence: T1 reviewer diagnosed a false `plugin_contract` failure as contention from its own two concurrent `cargo test` runs (plan 03_impl.md findings log); the serial-gate warning was then pinned in the T2/T3/T4 briefs and held green across four full-workspace runs.

**Already done / do not redo:** nothing else — do not touch any other project instruction, README, or doc.

**Files:**
- Modify: `AGENTS.md` — append ONE bullet to the `# Formatting` section (it is the build/test-commands section of this file):

  > Run `cargo test --workspace` **serially** — never two cargo-test invocations at once: daemon lifecycle and plugin-contract tests race on shared daemon/scratch fixtures (observed false `plugin_contract` failures).

  (User-accepted wording from the reflection; keep this voice, adjust only markdown shape to match the file's bullet style.)

**Implementation brief:**
1. Read `AGENTS.md`. Add exactly the bullet above as a new bullet in the `# Formatting` section, after the existing two bullets. No other edits.
2. Gate: `cargo fmt --all -- --check` clean (no Rust touched), `cargo test --workspace` green (doc-only change must not break anything). Run the gate serially — this task's own rule.

**Pinned decisions:** I2/I3 (user accepted this persistence candidate at the reflection).
**Edge cases / failure modes:** none beyond wording — text-only change.
**Tests / acceptance criteria:** the bullet exists verbatim-in-voice in `AGENTS.md` (grep acceptance); workspace gate green.
**Success check:** `cargo test --workspace` green + `cargo fmt --all -- --check` clean.
**Review focus:** nothing added or changed outside the one bullet; wording faithful to the accepted text.
**Out of scope:** any other AGENTS.md/README/skill edits; any code changes.
**References:** plan `03_impl.md` findings log (serial-gate evidence); AGENTS.md Formatting section.
