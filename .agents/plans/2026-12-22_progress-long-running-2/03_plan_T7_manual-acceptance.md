---
type: plan-task
title: "Manual product acceptance: cold run in CLI/TUI/GUI"
id: T7
---
Plan: [03_plan.md](./03_plan.md)
# T7 - Manual product acceptance: cold run in CLI/TUI/GUI

**Depends on:** T1, T2, T3, T4, T5, T6
**Provisional until:** -
**Size:** 0 production LOC; manual run + evidence log (Phase 2 records results in `04_impl.md`).
**Why:** Spec acceptance is explicitly manual ("a product-style run of `analyze` on a realistic corpus shows continuous visible activity in CLI, TUI and GUI") — the issue-#16 product test.

**Current state (verified):**
- Realistic store: `/mnt/ssd/tom/src/phin_test/2025` — 12 real GLS PDFs, `transactions.csv` exactly 1068 lines, `phin.toml` with `core.idle_timeout = 7200`; WARM model cache `models/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2/` (config.json 645 B, tokenizer.json 9,081,518 B, model.safetensors 470,641,600 B ≈480 MB); WARM embedding sidecar `state/classifier-cache.csv` (4.77 MB, 1009 embeddings); STALE `state/core.lock` (Dec 22, no process) must be deleted before use.
- Pitfall: an UNREBUILT `target/debug/phin-core` answers without the `store` key → interfaces refuse "reports no store identity" — ALWAYS `cargo build --workspace` first.
- Verb: `./target/debug/phin-cli --data-dir=<store> analyze categories`; TUI `./target/debug/phin-tui --data-dir=<store>`; GUI `./target/debug/phin-gui --data-dir=<store>`.
- Timings: 32 min was PRE-#20; post-#20 encode of 1068 ≈ several minutes (UNVERIFIED extrapolation — this task measures it); download ~480 MB over network.

**Already done / do not redo:** #20 speed work; caches in the ORIGINAL store are expensive — never delete there (D11-A, answered: copy first).

**Files:**
- Create: none in-repo; scratch copy of the store (e.g. `/tmp/phin-21-accept/store-copy`).
- Evidence: Phase 2 logs timings + observations in `04_impl.md` (not this planner).

**Implementation brief (gate-finalized per D11-A):**
1. `cargo build --workspace` (never trust existing bins).
2. `cp -a /mnt/ssd/tom/src/phin_test/2025 <copy>`; in the COPY: `rm state/core.lock state/classifier-cache.csv models/sentence-transformers -r` (full cold: byte-progress download + full encode). Record `df` space (≥1 GB).
3. CLI cold run: `./target/debug/phin-cli --data-dir=<copy> analyze categories` — OBSERVE: per-file download byte progress lines streaming live (percent advancing during the 480 MB fetch), tree-node encode progress lines, scoring progress lines 1..1068-ish live, table lines, result; NOTHING may stall silently >10 s; record wall times per stage.
4. Re-run warm in the copy (sidecar now warm): expect scoring progress lines still stream fast (cache hits).
5. TUI: `phin-tui --data-dir=<copy2?>` (reset sidecar in second copy or reuse warm) — `analyze`: window redraws live, `working…` status visible, progress entries appear before result.
6. GUI: `phin-gui --data-dir=...` — status line shows `working: analyze…` then progress lines updating live; window responsive (drag/resize works) during command.
7. Also exercise `report markdown` and `list-unclassified` once (second/third scoring paths per D8-A); observe tree-node encode progress lines only once per session (OnceLock — second classifier verb shows scoring only).
8. Record timings, event counts (`phin-cli ... analyze 2>/dev/null | grep -c '^progress '`), and any stall gaps in the evidence log.

**Pinned decisions:** D11-A (answered: store copy, original untouched), D14-A (answered: throttle observable — download progress line count small, ~100/file not ~60k), D8-A (answered: report/list also live), D10-B (answered: tree-node encode phase visible on first classifier use of a session).

**Edge cases / failure modes:**
- content-length absent (proxy/gzip): byte counters absent — acceptance records the milestone-lines fallback (per spec open assumption) as PASS-with-note, and the plan notes the downgrade.
- Network failure mid-download: existing repair path redownloads; record.
- Idle-window interplay: with T3, streaming keeps session; if the daemon still idles out mid-stream, that is a FAIL of T3's goal — capture exact timings.
- 480 MB copy + warm caches: disk-space check before run.

**Tests / acceptance criteria (the product gate):**
- Every stage of the cold run shows continuous visible activity in CLI (live progress lines: download bytes, tree encode, scoring, tables), TUI (live redraw + working state), GUI (status line live + responsive window).
- No joined single warn line for download milestones after the command (only genuine problems keep it).
- Session never dies mid-command (idle window ≥ streaming span or untimed read holds).
- Wall-time evidence recorded replaces the 32-min figure.

**Success check:** human verdict on the three observations + evidence log complete (Phase 2 marks T7 complete).

**Review focus:** fidelity of the observation (real store copy, real cold caches), timings recorded honestly, fallback notes if content-length absent.

**Out of scope:** speed improvements (#20 closed), plugin vocabulary, any flags.

**References:** 01_research.md §Reproduction; plan `.agents/plans/2026-12-15_gui-missing-categories/03_impl.md:53,94-96` (store facts, pitfall).
