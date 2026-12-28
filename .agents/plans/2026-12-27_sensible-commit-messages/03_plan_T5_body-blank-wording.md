---
type: plan-task
title: Align body blank-line wording with the checker
id: T5
---
Plan: [03_plan.md](./03_plan.md)
# T5 - Align body blank-line wording with the checker

**Depends on:** T2 (the checker whose behavior the wording must describe)
**Provisional until:** - (no open decisions; D6-A resolved at the gate)
**Size:** 1 file modified, ~1 doc LOC (one bullet), one deliverable (the corrected wording), brief < 1,200 tokens — within budget.
**Why:** Post-completion persistence reflection (amendment C2, user-accepted): the `AGENTS.md` `# Commit messages` Body bullet says the body is separated "by exactly one blank line (machine-checked)", but the shipped checker enforces only separation — a glued body is rejected, 2+ blank lines pass (T2 battery: f10 → 1, x06 → 0; reviewer-approved). The T2 brief ("2+ blank lines are acceptable") and D6-A ("blank line is the enforceable part") both allow 2+; only the AGENTS.md wording overstates the machine check. The wording is aligned with the implementation (tightening the checker instead would contradict D6-A and the T2 brief).
**Current state (verified):**
- `AGENTS.md` Body bullet (line 20, committed `81fec8f`): `* Body: optional. When present, it is separated from the heading by exactly one blank line (machine-checked) and describes what was done and why — not test or reviewer evidence (that evidence is dropped). Wrap body lines at ~72 characters (advisory).`
- Checker behavior (committed `f0c5c59`, `scripts/check-commit-msg.sh`): body glued to heading → exit 1 ("body not separated by a blank line", battery f10); body after 2 blank lines → exit 0 (T2 extra case x06). No other place in `AGENTS.md` says "exactly one".
**Already done / do not redo:** Do not change the checker/hook/CI (the behavior is already correct and battery-verified). Do not touch any other AGENTS.md bullet or file. Do not edit historical `.agents/plans/` artifacts.
**Files:**
- Modify: `AGENTS.md` — the Body bullet in `# Commit messages` (one line).
- Read first: `AGENTS.md` `# Commit messages` (full section), `scripts/check-commit-msg.sh` (body rule).

**Implementation brief:**
1. In `AGENTS.md`, replace the phrase `separated from the heading by exactly one blank line (machine-checked)` with `separated from the heading by a blank line (machine-checked: a body glued to the heading is rejected; extra blank lines are tolerated)`. Keep the rest of the bullet byte-identical (same one-line bullet format; the em-dash clause and the wrap advisory unchanged).
2. Verify with the assertions below; run the two checker behavior cases (glued → 1, two-blank → 0) against the committed checker from the repo root so the wording and the code are proven to agree.

**Pinned decisions:** D6-A (body optional; blank-line separation machine-checked; 2+ blank lines acceptable per the T2 brief) — the wording must match this.
**Edge cases / failure modes:** the bullet is a single long line in the file — keep it one line (do not reflow surrounding bullets); do not alter the em-dash "—" characters elsewhere in the section; the grep assertion for the new wording must match the exact phrasing written.
**Tests / acceptance criteria:**
- `grep -c 'exactly one blank line' AGENTS.md` → 0 (old wording gone).
- `grep -q 'a body glued to the heading is rejected; extra blank lines are tolerated' AGENTS.md` → exit 0.
- From the repo root: `printf 'feat(gui): T3: add graph\nbody glued\n' > /tmp/t5a; sh scripts/check-commit-msg.sh /tmp/t5a` → exit 1.
- From the repo root: `printf 'feat(gui): T3: add graph\n\n\nbody after two blanks\n' > /tmp/t5b; sh scripts/check-commit-msg.sh /tmp/t5b` → exit 0.
- `git diff --stat` → exactly `AGENTS.md` (one line changed); the diff touches only the Body bullet's line.
**Success check:** the assertions above all pass; the orchestrator commits with a convention-following message (e.g. `docs: T5: align body blank-line wording with checker`, 52 chars).
**Review focus:** the new wording exactly matches the checker's implemented behavior; no other changes; the bullet's other content (what/why body, evidence dropped, 72-wrap advisory) byte-identical; the section remains internally consistent.
**Out of scope:** checker/hook/CI changes; any other AGENTS.md edit; plan-doc edits (orchestrator-owned); Rust code.
**References:** amendment C2 in `04_impl.md`; T2 brief (Body rule "2+ blank lines are acceptable", battery f10/x06); D6-A in `02_decisions.md`; research S5 (Pope: blank line critical).