---
type: plan-task
title: Acceptance — verify all 10 graph variants (guided manual checklist, D5=A)
id: T5
---
Plan: [03_plan.md](./03_plan.md)
# T5 - Acceptance — 10 graph variants

**Depends on:** T4
**Provisional until:** -
**Size:** 1 file (the checklist), ~0 production LOC (D5=A — guided manual test, decided). Brief within budget.
**Why:** The user's acceptance direction (00_spec.md): "easiest would be screenshots for each variant. If that is not possible I'll do a manual test with your guidance how to test each." 5 tables × 2 toggle states = 10 variants must be verified; this task delivers exactly that verification artifact.
**Current state (verified):**
- Host (01_research.md E): active Hyprland session (loginctl session 2, Type=wayland, Active=yes), DISPLAY=:1; grim + slurp installed; Xvfb/xvfb-run installed with llvmpipe verified; NVIDIA GPU with direct rendering; NO software Vulkan ICD. egui 0.38 `Context::request_screenshot(impl FnOnce(Arc<ColorImage>)+Send+'static)` is official and handled by eframe 0.38's wgpu integration (egui-0.38.0/src/context.rs:4593-4600; eframe-0.38.0/src/native/wgpu_integration.rs:838-854,1326-1341); `ColorImage` has no save() — PNG needs the `image` crate (new gui edge); `EFRAME_SCREENSHOT_TO` PANICS on the current wgpu build (wgpu_integration.rs:141-145) — refuted route. UNVERIFIED: wgpu actually rendering on this NVIDIA/Wayland stack; grim window-capture on Hyprland.
- Data prerequisites (01_research.md E): analyze tables need the phin-core daemon (auto-spawned via the `state/core.lock` rule — cli/src/session.rs:3-9,117) AND a data-dir with imported transactions; NONE exists yet — testdata/ holds fixtures only (transactions.csv, categories.csv — testdata/README.md); data-dir layout uses `rules/`/`state/` subdirs (core/src/technical/view.rs:200, classifier_cache.rs:440). GUI startup flags incl. data-dir handling: gui/src/main.rs:409-462 (viewport 860×640 at :453); `session::Client::open` discovery rule cli/src/session.rs:3-9.
- Feature behavior to verify (T1-T4): per-table graphs beside plain tables; toggles: categories/cashflow/monthly-stats/expense-count line↔bar, biggest-spendings horizontal↔vertical; money via the D2 formatter ("-1.234,56 €" style); monthly-stats dual axes (transactions count right, money left — D3 mechanism); biggest-spendings date text inside bars (default mode) and row order = largest |amount| first; overflow cells skipped; unknown tables plain rows only.
- Analysis names in the drop-down (data-driven from `list-analyses` — core-protocol.md:321-327): built-ins `categories`, `cashflow`, `monthly-stats`, `biggest-spendings` + plugin `expense-count`; table names carry year suffixes ("cash flow 2024", "expense count 2024" — space).
**Already done / do not redo:** the feature (T1-T3); docs (T4); host tooling facts above (measured by scouts — do not re-measure).
**Files:**
- Create: `.agents/plans/2026-12-26_gui-results-graphs/05_acceptance.md` (the checklist)
- Read first: `gui/src/main.rs:409-462`, `cli/src/session.rs:1-20`, `testdata/README.md`, `gui/Cargo.toml`
**Interfaces:**
- Consumes: the running feature; testdata fixtures.
- Produces: `05_acceptance.md` (setup + 10-variant checklist + sign-off table).
**Implementation brief:**
1. Establish the exact data-setup commands (deterministic facts to pin while writing): the CLI import verb + flags for importing `testdata/transactions.csv` and `testdata/categories.csv` into a scratch data-dir (read `cli/src/main.rs` usage / `phin --help` output; record the exact commands); the GUI launch command + data-dir flag (gui/src/main.rs:409-462 startup flags).
2. Write `05_acceptance.md` with: (a) PREREQUISITES — build (`cargo build`), create scratch data-dir, run the pinned import commands, note the daemon auto-spawns; (b) LAUNCH — exact `target/debug/phin-gui` invocation; (c) the 10 VARIANT CHECKS, each with: drop-down name to analyze, expected table name, expected graph (mode, series/legend names, x labels, y-axis type + money format), toggle click, second expected graph, and the exact screenshot capture command (grim for the window — `grim` on the Hyprland session — or PrintScreen fallback — saving to the plan dir); variant list: 1 categories line, 2 categories bar, 3 cashflow line, 4 cashflow bar, 5 monthly-stats line (dual axes: money left + count right per D3), 6 monthly-stats bar, 7 biggest-spendings horizontal (date text inside bars; descriptions ordered largest-first), 8 biggest-spendings vertical, 9 expense-count line (count y-axis, integer labels), 10 expense-count bar; (d) CROSS-CUTTING checks — tables still visible beside every graph; overflow rows (if the fixture produces any) show gaps/missing bars, never 0; an unknown-shape table (none in-repo — skip with note) stays plain; (e) SIGN-OFF table — variant → ok/deviation columns.
3. Hand the checklist to the user (it lives in the plan dir); the user executes it on their session.

**Pinned decisions:** D5=A — guided manual test (decided); D1/D2/D3 — feature facts the checklist/expectations assert.
**Edge cases / failure modes:** daemon not running → auto-spawn via state/core.lock (cli/src/session.rs:3-9) — no manual daemon start needed; empty/missing data-dir → analyze answers an error event, no tables — the checklist must warn to import fixtures first; grim fails on Hyprland (UNVERIFIED) → PrintScreen fallback; fixture may produce no overflow rows → cross-cutting overflow check is conditional ("if visible"); same-named plugin table (contract fixture) → both tables show graphs (positional ids).
**Tests / acceptance criteria:** the user executes `05_acceptance.md`; all 10 variant entries signed off "ok" (deviations logged → fix loop, then re-check).
**Success check:** all 10 checklist entries signed off by the user.
**Review focus:** checklist observables match the IMPLEMENTED behavior exactly (column names incl. "average expense (truncated)", money format, dual-axis placement, row ordering, date text); setup commands are exact (no guesswork left for the user); deviations are logged, not silently fixed.
**Out of scope:** fixing deviations found during acceptance (that is a new fix task/loop logged in 04_impl.md); protocol changes; CLI/TUI; graph persistence/export.
**References:** 01_research.md sections E, G; gui/src/main.rs:409-462; cli/src/session.rs:1-20; testdata/README.md; doc/architecture/core-protocol.md:321-327.