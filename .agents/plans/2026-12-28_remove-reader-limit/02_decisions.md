---
type: decisions-gate
title: Remove the transport reader limit (issue #27) — decisions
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

## Queue

### D1 - One-byte-at-a-time reads: keep or widen? [kind: design]
Question: After the two cap tests are deleted (spec Q2), the module doc's stated
rationale for ONE BYTE AT A TIME reads loses its test clause. Should the fix keep
the one-byte reads (only the doc sentence is rewritten), or widen the per-read
buffer as part of this change?
Context: Research S4 — the T15 rationale (transport.rs:161-164) has two clauses:
(i) "the two pinned PENDING_MAX_BYTES tests measure the limit byte-exactly" —
dies with the deleted tests; (ii) "the read-deadline semantics of decision 39 are
the same for the accumulation as for the single read it replaces" — does not cite
the tests. The issue asks ONLY for cap removal and says "no new protocol machinery
is wanted". Widening touches the accepted decision-39 deadline semantics and the
T15 deviation record (.agents/plans/2026-12-15_gui-missing-categories/03_impl.md:54);
one-byte reads and the cap both originate in 6d16e8f. A wider buffer would also
shrink the O(n²) terminator-scan cost by the buffer factor (see D3).
Options:
- A: Keep one-byte reads; rewrite only the doc sentence (drop the dead test clause,
  keep the decision-39 rationale) — minimal diff, no behaviour change beyond the
  cap removal.
- B: Widen both readers' per-read buffer (read_text :489-490, read_answer_line
  :1641-1642) from 1 byte to 8_192, keep deadline semantics, rewrite the sentence
  — faster reads and ~8192× fewer terminator scans, but changes an accepted design
  decision inside a bug fix and goes beyond what the issue asks.
Recommendation: A — the issue asks for cap removal only; widening is a performance
change with no requested benefit that reopens an accepted design decision; the doc
rewrite is required either way.
Affects: T1 (module-doc sentence (b); variant B also changes read code); spec open
assumption "whether the one-byte-at-a-time read design must stay".
Status: answered
Answer: A
Rationale:

### D2 - No checkpoints proposed: ratify? [kind: checkpoint]
Question: The plan is a single mechanical task, fully specified by the issue and
settled by research. Proceed with NO checkpoints (no prototype, no review barrier),
or do you want a pause point during implementation?
Context: No ambiguous UX to prototype; no unproven integration; the fix IS the
user-facing milestone and its acceptance is the issue repro + the GUI observable
(run by you after implementation). The per-task fresh-reviewer gate already covers
code review. None of the prototype/review-barrier criteria are met.
Options:
- A: No checkpoints — ratify the JUSTIFIED rationale; implementation is fully
  unattended; you verify acceptance (repro + GUI) after the plan completes.
- B: Add a review barrier R1 after T1 (execution pauses after T1's internal review,
  before commit) so you test the repro/GUI before the commit lands — one extra
  pause; the standard reviewer gate already reviews the diff.
- C: Propose a prototype — not supportable: the mechanism is known, the issue is
  decided, and every fact is verified at HEAD 7841552; there is nothing to prove.
Recommendation: A — single mechanical task with a crisp success check; a pause
point would add ceremony without information.
Affects: Timeline; T1.
Status: answered
Answer: A
Rationale:

### D3 - O(n²) terminator scan: accept or optimize? [kind: scope]
Question: Removing the cap removes the "bounded by 65_536" premise of the terminator
scan (transport.rs:552 scans the whole pending buffer after EVERY 1-byte read →
O(n²) total for an n-byte frame). Accept the unbounded quadratic scan, or optimize
it inside this task?
Context: Research S4 — the T15 reviewer recorded the O(n²) as an accepted Info note
explicitly "bounded by 65_536" (.agents/plans/2026-12-15_gui-missing-categories/03_impl.md:55),
so the old acceptance does not automatically carry over. Practical frame sizes:
the issue's 400-row repro = 93,827 bytes ≈ 4.4×10⁹ scanned bytes (a DEBUG-build
repro may take tens of seconds; release ≈ 1 s); a ~1000-transaction store ≈ 230 KiB
≈ 2.6×10¹⁰. The buffer only grows to legitimate frame sizes (loopback-only,
handshake-gated transport; a misbehaving local process can already reach the data
directory directly). D1-B would also cut this cost by the buffer factor.
Options:
- A: Accept; note the consequence in the module doc (the old "bounded by 65_536"
  note disappears with the cap). Minimal diff; the repro may be slow in debug
  builds but must still exit 0.
- B: Optimize the scan inside T1 (e.g. track a scan offset so each byte is scanned
  once — a `\n` delimiter cannot span reads — making it O(n) total) plus one named
  test. Larger diff in a bug fix, touching read_text internals; a performance
  change the issue did not ask for.
Recommendation: A — minimal fix; the issue says "no new protocol machinery is
wanted" and the quadratic cost only bites stores far beyond the issue's scale; if
you want the speed, B is a clean follow-up task.
Affects: T1 (edge cases / module-doc wording; under B an extra step + test); the
T1 success check's runtime (repro).
Status: answered
Answer: A, but note down to create a follow-up task to improve performance later
Rationale:
### D4 - T1 exceeds the brief-length budget and cannot be split: ratify? [kind: scope]
Question: The single task's brief runs ~3,500 tokens (above the 1,600-token split
signal). Ratify keeping it as ONE task, or direct a different cut?
Context: The length is the enumerated removal set — 20+ discrete sites in
transport.rs (constant, two checks, dead machinery, two tests, four helpers, six
doc spots) that the no-placeholders rule requires to be named individually, plus
the drafted core-protocol.md replacement wording (the spec delegated wording to
the plan). Splitting is blocked: one deliverable, one success check (fmt + tests +
repro), one reviewer gate; ground rule 6 (doc/implementation/plan.md:30-33) binds
the interface-doc rewrite to the task that changes protocol behaviour; and a
code/doc or region split would put two tasks in the same file (transport.rs),
serialising them for no review benefit.
Options:
- A: Keep T1 as one task — the oversized brief is the cost of a fully-enumerated,
  placeholder-free decision record for a 20-site removal.
- B: Split the core-protocol.md rewrite into a second task — lands the behaviour
  change before the interface doc is updated, against ground rule 6, and adds a
  second reviewer gate for a five-line paragraph.
- C: Split transport.rs work by region (code vs tests vs docs) — two tasks editing
  the same file serialise on the writer lock and share one success check anyway.
Recommendation: A — the split signals all point the other way; the brief's length
is enumeration, not ambiguity.
Affects: plan shape only (Timeline/task count); no spec requirement.
Status: answered
Answer: A
Rationale:

## Validation (Part B)

- Validated fail-closed at resume: all four entries carry a non-empty `Answer` and `Status: answered`. No entry is deferred, ambiguous, or contradictory.
- D3 is a valid CUSTOM answer: "A" (accept the quadratic scan for now) plus an encoded scope consequence — note down a follow-up task to improve performance later. Encoding: the follow-up is RECORDED now (decision log, 03_plan.md "Follow-ups", T1 brief out-of-scope, T1 commit body) and is to be created LATER as its own task/plan — it does NOT join this plan's Timeline (consistent with D4=A, one task). If the user meant "T2 in this plan now", that reading would contradict D4=A; the recorded reading is the faithful one.
- D1=A and D3=A are consistent (keep one-byte reads; accept the scan they imply). D2=A and D4=A ratify the plan shape (no checkpoints; one task).
- No answer introduced a new fact gap or a new material decision: no scouts dispatched, no new D entries. Queue fully resolved.

Status: resolved
