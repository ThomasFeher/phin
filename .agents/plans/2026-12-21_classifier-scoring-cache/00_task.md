---
type: task
title: Classifier scoring cache + batched encoding (issue #20)
---
# Task
Gitlab issue #20

Resolves to GitHub issue #20 (the scout found no GitLab mirror; the user's "Gitlab" is assumed to mean GitHub — see 01_research.md, S1).

Issue: https://github.com/ThomasFeher/phin/issues/20
Title: `Classifier scoring cache + batched encoding (first analyze pass took 32 min over 1068 real transactions)`
State: open. Labels: `enhancement`. Comments: none.

Body (verbatim):

```
Performance follow-up from the issue-#16 product test (plan 2026-12-15_gui-missing-categories).

On a real 1,068-transaction GLS store, the first classifier-using
`analyze categories` took **32 minutes wall** (~1.7 s/text, MiniLM-L12-v2
via candle, ~4.4 cores) — and EVERY later analyze repeats the full pass:
scoring is per session, nothing is cached, encoding is one text at a time.

Ideas (decide in a plan):
- persist sentence embeddings / classification results keyed by
  transaction id + (model id, threshold, category tree) — invalidate on
  any of those changes;
- batch encoding (candle batches) instead of one-text-at-a-time;
- note: rule/override hits already bypass the model, so assignment via
  `assign-categories` shrinks the model workload naturally.

Also worth noting: the default daemon idle timeout (900 s) is shorter
than a first pass on slow hardware — the interface read timeout is the
idle timeout, so long commands need `core.idle_timeout` raised per store
(worked around in the test store).
```

## Goal / non-goals
- Goal: not stated by the user
- Non-goals: not stated by the user

## Handoff
Status: ready
Next: ./01_research.md
