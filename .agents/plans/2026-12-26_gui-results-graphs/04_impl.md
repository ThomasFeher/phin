---
type: plan-implementation-state
title: GUI analyze-result graphs (issue #18) — implementation state
---
# Implementation state
Plan: ./03_plan.md (overview; task briefs are 03_plan_T<n>_<slug>.md; optional prototype briefs are 03_plan_P<n>_<slug>.md)
Plan format: detailed-v4
VCS: git | branch: gui_graphs | base: f2fbc830c8b427d3e86440b949cc72dde3768ab5 | plan commit: this commit

## Item state
| id | status (TODO | DOING | REVIEW | USER_REVIEW | DONE | BLOCKED(user-decision)) | cycles | commit | dsa (optional) |
|----|-------------------------------|--------|--------------|----------------|
| T1 | DONE | 1 | this commit | dev:01MAT57RJZD4QWW2QP8K0MXD0A/dev-t1; rev:01MAT68P46CFDKE9K1G9GMYB6Y/rev-t1 |
| T2 | DONE | 1 | this commit | dev:01MAT6NV1PASYPFY81Q29DK74V/dev-t2; rev:01MAT7RTFF8ZG9BQM334X4P7KD/rev-t2 |
| T3 | TODO | 0 | | |
| T4 | TODO | 0 | | |
| T5 | TODO | 0 | | |

## Findings log (implementation)
- [developer] egui_plot 0.39.0 compiles alongside egui 0.38.0 — `cargo check -p gui` exit 0; Cargo.lock now carries egui_plot 0.39.0 (D1 premise directly verified) — developer handoff 01MAT57RJZD4QWW2QP8K0MXD0A/dev-t1
- [developer] `cargo check` emits one "unused dependency `egui_plot`" warning in T1 — expected; T2 is the first consumer (rendering) — developer handoff note (1)
- [developer] zero-factor interpretation: `scale_count`/`unscale_count` are identity when `factor == 0.0` (brief: "counts plot unscaled"; a raw `v / 0.0` would yield inf/NaN in the axis formatter) — developer handoff note (2); round-trip test (factor 100_000.0) passes regardless
- [developer] "rows with wrong cell count → skip" implemented as whole-row skip (feeds neither x_labels nor any series; 1:1 alignment kept) — developer handoff note (3)
- [orchestator-verified] no rust-toolchain file in repo; host rustc 1.101.0 (≥ MSRV 1.95) — `ls rust-toolchain*` fails + `rustc --version`; refutes the plan Context's "pins 1.95.0" → amendment C1
- [reviewer T1 c1] APPROVE, cycle 1: five catalogs verified field-by-field against contract-pinned emitters; overflow skip per-cell money-only; no egui import in graph.rs; core usage confined to `money::print`; interfaces exact; no regressions/scope creep. Success check re-run: `cargo test --workspace` serial exit 0 (graph_headless 9/9, model_headless 20/20), `cargo fmt --all -- --check` clean, `cargo check -p gui` pass (1 expected unused-dep warning until T2). Nits (no fix required): unused `egui_plot` warning until T2; zero-factor identity interpretation (only self-consistent reading, doc-commented + tested)
- [reviewer T1 c1] reminders for T2/T3: `None` = no point/no bar (never 0); `axes[0]` is primary; monthly-stats `axes == [Money, Count]` with count series pre-scaled via `scale_count`; biggest-spendings `x_labels` already follow the table's sorted row order
- [developer T2] egui_plot 0.39.0 has no `default_height`; used `Plot::height(f32)` (plot.rs:262) — orchestrator verified (grep 0 hits in crate src; `pub fn height` at plot.rs:262) → amendment C2
- [developer T2] /tmp/egp/egui_plot-0.39.0/ extraction has no examples/ dir — orchestrator verified (`ls`: benches/Cargo.*/README/src only) → amendment C2 (T2 + T3 "Read first")
- [developer T2] core-protocol.md:308-310 is the biggest-spendings example (`test-example id=core-event-result-analyze`); the doc has no cashflow wire example — orchestrator verified (read) → amendment C2; T2 guard test uses the existing cashflow fixture in the same documented shape
- [developer T2] `Bar::new` default `bar_width` 0.5 would overlap at cashflow's 0.22 spacing — computed width applied via `BarChart::width()` (cashflow: 0.2; bar span ±0.43 < slot ±0.5)
- [developer T2] unspecified-gap choices (flagged, within brief intent): x-axis formatter fallback = empty string for fractional/out-of-range grid marks; unknown tables get no toggle button (plain rows only — a toggle without a graph would be a dead control); line mode skips series with zero plottable points
- [reviewer T2 c1] APPROVE: brief conformance verified against egui_plot 0.39.0 source (positional ids; bar geometry width 0.2/gap 0.02, offsets ±0.33/±0.11, spans ±0.43 < ±0.5, BarChart::width() overrides Bar::new default 0.5; None omitted both modes; money via money_text on y-axis + line label_formatter + bar element_formatter; toggle mutates Inputs only inside clicked(); module docs truthful; hygiene gate passes). Success check re-run: cargo test --workspace serial exit 0 (graph_headless 10/10, model_headless 20/20), cargo build green no warnings, fmt clean. Nit (carried to R1 visual): layout uses the assign_window-precedent bare ui.vertical pair — table column takes content width, plot the remainder (min 64px × 220px); a very wide table row could squeeze the plot. Toggle-button convention (button offers the mode the click switches TO) is the brief's explicit step-4 wording; R1 should confirm it reads naturally.
- [orchestrator-verified] R1 test path pinned: seed a data-dir with the store-format fixtures (`mkdir -p <dir> && cp testdata/transactions.csv testdata/categories.csv <dir>/`) — store accepts as-is, phin.toml auto-written on first daemon start; `target/debug/phin-cli --data-dir=<dir> analyze cashflow` -> exit 0, 4 month rows 2024-01..2024-04 with proper money; daemon auto-spawns (idle-timeout 900s) and `shutdown` exits cleanly; FIRST analyze downloads the classifier model once (~8 MiB) and the daemon stays CPU-busy while working — a client that dies mid-run (e.g. SIGPIPE) leaves a busy daemon that refuses new handshakes for a while (observed 2026-12-26; kill the daemon or wait, then retry — second clean run completed fast). Scratch dir /tmp/phin-r1-check left seeded for the user.
- [user R1] verdict on T2 cashflow graph: **approved** — no changes requested; T3's checkpoint-provisionality ("Provisional until: R1", D7) is RESOLVED: the render pattern (framework, layout, toggle, money axes, line+bar) is user-validated; T3 proceeds as written, no re-cut.
- [orchestrator-verified] T3 test-path facts carried from R1 verification: monthly-stats/biggest-spendings/expense-count/categories all render from the same seeded data-dir (/tmp/phin-r1-check, 21 distinct transactions, 2024-01..2024-04); T5 acceptance will pin the exact fixture-import commands on this same path.

## Decision log (implementation)
| # | decision | rationale | decider (agent\|user) | status (JUSTIFIED \| NEEDS_USER resolved) |
|---|----------|-----------|------------------------|-------------------------------------------|
(none yet)

## Plan amendments
### C1 - T1 (context fact corrected): 03_plan.md Context "Environment facts" line
- What changed: replaced "repo rust-toolchain pins 1.95.0" with "NO rust-toolchain file in the repo" + evidence note; also updated the stale "egui_plot is not in Cargo.lock yet" to "entered Cargo.lock in T1".
- Reason: developer handoff note (4) reported the contradiction; orchestrator verified directly (`ls rust-toolchain*` → no such file; `rustc --version` → 1.101.0). Harmless to the outcome (host ≥ MSRV; egui_plot 0.39.0 compiled fine) but the Context binds all later tasks, so it is corrected at source.
- Source: developer handoff 01MAT57RJZD4QWW2QP8K0MXD0A/dev-t1 note (4); orchestrator `ls`/`rustc --version` 2026-12-26.
- Decider: agent (factual correction, evidence-verified; no scope change, no user decision needed).
### C2 - T2 (brief facts corrected): T2 task file API/doc citations + T3 "Read first" examples note
- What changed: (1) T2 brief step 2 `.default_height(220.0)` → `.height(220.0)` with the real API cited (plot.rs:262); (2) T2 "Current state" + "Read first" and T3 "Read first" now note the /tmp/egp/egui_plot-0.39.0/ extraction has NO examples/ dir (upstream examples cited as evidence are not available locally); (3) T2 guard-test criterion no longer cites core-protocol.md:308-310 as a cashflow example — it is the biggest-spendings example; the guard test uses the existing cashflow fixture in the same documented `{name, columns, column_types, rows}` shape. T3's core-protocol.md:308-310 reference (References line) is CORRECT for biggest-spendings and was left untouched.
- Reason: T2 developer handoff reported three contradictions; orchestrator verified all three directly (grep `default_height` → 0 hits + `pub fn height` plot.rs:262; `ls /tmp/egp/egui_plot-0.39.0/` → no examples; core-protocol.md:308-310 read → biggest-spendings `test-example id=core-event-result-analyze`). The implementation already embodied the corrections (developer reported, did not silently adapt); briefs amended at source for the record and for T3's dispatch.
- Source: developer handoff 01MAT6NV1PASYPFY81Q29DK74V/dev-t2 Notes; orchestrator verification 2026-12-26.
- Decider: agent (factual corrections, evidence-verified; no scope change, no user decision needed).

## User review log (implementation)
<!-- append-only. The newest `pending` entry is the review packet shown on resume. -->
### T2 - approved
- Change: gui/src/model.rs, gui/src/graph.rs, gui/src/view.rs, gui/tests/graph_headless.rs (T2 implementation, uncommitted by design — the R1 barrier gates the commit; plan-dir changes C2 + this ledger ride along in the post-approval commit)
- Run:
  1. Data-dir (already seeded at `/tmp/phin-r1-check` — reusable; recreate with `mkdir -p /tmp/phin-r1 && cp testdata/transactions.csv testdata/categories.csv /tmp/phin-r1/`)
  2. `target/debug/phin-gui --data-dir=/tmp/phin-r1-check` (viewport 860×640; daemon auto-spawns; FIRST analyze downloads the classifier model once, ~8 MiB, and may take a few seconds — progress lines stream to stdout)
  3. In the GUI: pick the cashflow analysis in the analyze drop-down, press "analyze".
  Headless cross-check (orchestrator already ran, exit 0): `target/debug/phin-cli --data-dir=/tmp/phin-r1-check analyze cashflow` -> 4 month rows 2024-01..2024-04 (income/expense/net/balance).
- Expect (R1 row + brief):
  - Cashflow table stays visible as plain rows; the graph renders BESIDE it (D4=A side-by-side; table column takes content width, plot the remainder — reviewer nit: check the 860px width does not feel cramped; very wide rows could squeeze the plot).
  - Default mode: LINE graph — 4 series (income, expense, net, balance) + legend (top-right, keyed by series name); x-axis = month labels (2024-01..); y-axis = proper money (`-1.234,56 €` form via core `money::print`); hover a point -> "<series>: <money>".
  - Toggle button shows the mode the click switches TO ("bar graph" while in line mode); one click flips the mode: BAR graph — 4 grouped vertical bars per month (grouped via offsets, no overlap), hover a bar -> money text; toggle back returns to line.
  - Overflow cells (if any month overflows) appear as line gaps / missing bars, never as 0.
  - Known intermediate state (NOT a bug, T3 not yet run): the other four known analyses (categories, monthly-stats, biggest-spendings, expense-count) match a graph spec but `draw_graph` no-ops for them until T3 — they may show a toggle button with no graph in either mode; unknown/third-party tables show plain rows only, no graph, no toggle.
- Provisional after this: T3 (explicitly provisional until R1 — D7), T4, T5 (downstream)
- Verdict: approved