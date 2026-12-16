---
type: task
title: GUI missing categories file (GitHub issue #16)
---
# Task
GitHub issue #16 (https://github.com/ThomasFeher/phin/issues/16), opened 2026-12-06 by ThomasFeher, label `enhancement`, state OPEN, title: "GUI: missing categories file"

> After importing data, and running "analyze" with "categories" the following error message is printed. The problem might be the corner case when no categories do exist at all.
>
> ```
> log warning categories.csv could not be read: No such file or directory (os error 2)
> progress analyze 1/1
> analyze: name=categories
>
>   | category | income | expense | net |
>   |---|---|---|---|
> ```
>
> How do we handle that case? It should be possible to get suggestions for categories. We could also provide a set of initial categories.

## Goal / non-goals
- Goal: not stated by the user
- Non-goals: not stated by the user

## Handoff
Status: ready
Next: ./01_research.md
