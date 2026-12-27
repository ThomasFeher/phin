---
type: plan-overview
title: GUI analyze-result graphs (issue #18)
---
Spec: [00_spec.md](./00_spec.md)
Research: [01_research.md](./01_research.md) · Decisions: [02_decisions.md](./02_decisions.md)
# Plan
Date: 2026-12-26
Goal: Render analyze results as egui_plot graphs beside the existing tables in the GUI, per-table graph types as decided, proper money on axes/tooltips, overflow values skipped.
Plan format: detailed-v4
Plan status: ready

## At a glance

**User-facing changes**
- In the GUI's analyze surface, every table from the five known analyses (categories, cashflow, monthly-stats, biggest-spendings, expense-count) additionally shows a graph right beside the table; the plain table rows stay visible (additive). Entry point: run `phin-gui`, pick an analysis in the analyze drop-down, press "analyze".
- Each graph has two display modes switched by a per-graph toggle button: categories/cashflow/monthly-stats/expense-count switch line graph ↔ bar graph; biggest-spendings switches horizontal bars ↔ vertical bars. Biggest-spendings also shows each transaction's date as text inside the bar (both modes — C5); monthly-stats shows a second (right-hand) y-axis for the transaction count next to the money axis.
- Money on graph axes and hover tooltips is formatted as proper money (e.g. `-1.234,56 €`) instead of raw minor units; overflow cells ("overflow") are skipped when plotting.
- Tables from unknown/third-party analyses keep plain rows only (no graph), unchanged.

**Architectural changes**
- New GUI dependency: `egui_plot` 0.39.0 (D1 — the egui-0.38-line companion; the spec's 0.38.0 is refuted by research: it requires egui ^0.37.0). Transitive deps ahash/nohash-hasher/emath/egui are already in Cargo.lock. Not a breaking change; no protocol/wire change; no schema/data-format migration.
- New GUI dependency: `core` (path dep, D2=C) — the GUI formats graph money via the canonical `core::domain::money::print` directly, following the TUI precedent (commit 7126835; tui/Cargo.toml:14-20): VALUE types + money printer only, **no transport or daemon logic** in gui. This supersedes the phase-6 D4 GUI-clause for this purpose (spec gate amendment D2); cli's public surface is unchanged. gui's edge list becomes cli/proto/core/serde_json/egui/eframe + egui_plot.
- New view-side module `gui/src/graph.rs`: wire-JSON table → graph-spec matching (by column-shape signature), series extraction (overflow skip, money i64 → f64), grouped-bar offset + dual-axis scale helpers, egui_plot rendering. All egui_plot code stays out of `gui/src/model.rs` (the headless hygiene gate forbids the substring "egui" there — "egui_plot" contains it).
- Toggle state: `graph_toggles: Vec<bool>` in `Inputs` (the mutable UI half in model.rs, plain data — session-only, per the no-persistence non-goal); the view mutates it on toggle click (precedent: `Inputs.analyze_name`).
- `doc/architecture/architecture.md` GUI-section update recording the egui_plot dependency + graph behavior + the money-formatter path (D6 approved; precedent commit e7cbeae).

**Estimated size**
- ~790-1180 production LOC (medium confidence — the egui_plot workarounds for grouped bars, dual axes, and text-in-bar add some code), ~9 files (incl. generated Cargo.lock), 5 tasks; per-row detail in the Timeline.

**User interactions**
- R1 (review barrier) after T2 (D7 accepted): user inspects the first rendered graph (cashflow, both modes, layout, money axes) before the remaining four tables are built on the same framework.
- T5 is the final acceptance (D5=A): user executes the guided 10-variant checklist in `05_acceptance.md` on their Hyprland session (~15-30 min, screenshots via grim/PrintScreen).
- Longest unattended stretch: T1+T2 (~450-650 LOC) between plan start and R1; then T3+T4 (~340-530 LOC) until the T5 acceptance.

**Risks / UNVERIFIED**
- egui_plot 0.39.0 + egui 0.38.0 compile-coexistence is derived from manifests, not yet compiled — verified by T1's first `cargo check` step.
- Grouped bars (manual argument offsets), dual y-axes (shared transform → pre-scaling + inverse formatters per D3=A), and text-in-bar (`Text` items / `element_formatter`) are egui_plot workarounds — proven by official egui_plot examples (custom_axes, stacked_bar, lines), not yet in-repo; R1/T5 are where visual problems surface.
- Category cardinality in real stores is UNVERIFIED — a categories table with many rows may crowd the graph's x-axis (visual note for T5, no code mitigation planned).
- The gui→core edge (D2=C) rests on the TUI precedent + its recorded guardrail (no transport/daemon logic); a fresh reviewer should confirm gui's core usage stays confined to value types + `money::print` (T1/T2/T3 review focus). The trailing " €" on every axis tick is the canonical formatter's accepted output (money.rs:117, test-pinned).

**Prerequisites**
- Any visual check (R1, T5) needs a data-dir with imported transactions — none exists on this machine yet; import the testdata fixtures (transactions.csv, categories.csv) via the phin CLI first (exact command pinned during T5; the daemon auto-spawns via the `state/core.lock` rule, cli/src/session.rs:3-9).

## Context (applies to every task)
- Goal / success shape: the GUI analyze surface shows, beside each of the five known analyses' tables, an egui_plot graph with the user-decided default mode and one toggle mode; tables stay visible; money on axes/tooltips is proper money; overflow cells are skipped; unknown tables stay plain rows; acceptance covers all 10 variants (5 tables × 2 modes).
- Non-goals: CLI and TUI unchanged; no protocol/wire changes (the analyze `tables` payload already carries everything); no graph persistence or export; no graphs for unknown/third-party tables; fixing the GUI's existing raw-minor-unit displays (view.rs:290,309, join_cells) is out of scope — graphs only.
- Architecture / conventions: model/view split — `gui/src/model.rs` is headless (no window toolkit, no I/O; hygiene gate greps its source for the substrings "eframe","egui","std::fs","std::io","std::env","std::net","std::process","std::path" — gui/tests/model_headless.rs:1000-1029; "egui_plot" contains "egui", so all plotting code lives view-side), `gui/src/view.rs` is pure draw (no per-frame state transitions; it assigns `Inputs` flags), `gui/src/main.rs` is the toolkit entry owning the ONE `cli::session::Client` (worker-thread pattern, main.rs:176-227; issue #21). Money is i64 minor units, never float (architecture.md:359-361; core/src/domain/result.rs:7-9,33-35); canonical formatter `money::print(i64) -> String` renders `-123456` → `"-1.234,56 €"` (core/src/domain/money.rs:104,117, test-pinned :279-283) — reached per D2=C via a direct gui→core dependency (VALUE types + money printer only; no transport/daemon logic — TUI precedent, tui/Cargo.toml:14-20).
- Wire table shape (what the graphs consume): `UiModel.last_tables: Option<serde_json::Value>` (gui/src/model.rs:339, set verbatim at :448-455, test-pinned at gui/tests/model_headless.rs:490-517) is the analyze result's `tables` array; each table is `{name, columns, column_types, rows}` with `column_types` ∈ {money,count,date,text} and money/count cells as JSON integers in minor units (doc/architecture/core-protocol.md:297-310). The GUI never sees the Rust `Table` type (that has `Kind`, not `column_types` — core/src/domain/result.rs:32-45,106-116).
- Exact table catalogs (name-suffixed table names; graphs match by column SHAPE, not name): categories `[category,income,expense,net]`/`[text,money,money,money]`; cashflow `[month,income,expense,net,balance]`/`[text,money,money,money,money]`; monthly-stats `[month,transactions,income,expense,"average expense (truncated)"]`/`[text,count,money,money,money]`; biggest-spendings `[date,description,amount]`/`[date,text,money]` (rows sorted largest |amount| first, deterministic tie-break chain, top 10); expense-count `[month,count]`/`[text,count]` (plugin table name uses a SPACE: "expense count 2024"). Overflow marker: text `"overflow"` in money cells only — count cells never carry it; biggest-spendings has no overflow. Full citations: 01_research.md section G.
- Build / test / lint commands: `cargo build`; `cargo test --workspace` — run SERIAL only, never two cargo-test invocations at once (AGENTS.md:13); `cargo fmt --all -- --check` must be clean (AGENTS.md:11). Run the GUI: `target/debug/phin-gui` (viewport 860×640, gui/src/main.rs:453); analyze requires the daemon + a data-dir with imported transactions.
- Environment facts: host rustc/cargo 1.101.0; NO rust-toolchain file in the repo (amended during T1: the earlier "repo rust-toolchain pins 1.95.0" note was refuted — `ls rust-toolchain*` + `rustc --version` verified 2026-12-26; host 1.101.0 ≥ egui_plot MSRV 1.95); egui/eframe 0.38.0 pinned (gui/Cargo.toml, Cargo.lock); egui_plot 0.39.0 MSRV 1.95, license MIT OR Apache-2.0, deps egui/emath/ahash/nohash-hasher (01_research.md B); egui_plot entered Cargo.lock in T1 (first build downloads it); the machine has an active Hyprland session + grim + Xvfb/llvmpipe (01_research.md E).
- Global decisions (answered at the gate, binding all tasks): D1 — egui_plot 0.39.0; D2=C — gui→core direct dependency, money via `core::domain::money::print` (guardrail: no transport/daemon logic in gui); D3=A — monthly-stats dual axes = one plot, pre-scaled count + inverse formatters; D4=A — side-by-side placement; D5=A — guided manual acceptance; D6=A — architecture.md GUI-section update approved; D7=A — R1 review barrier after T2. Settled by cited facts, not queued: toggle state in `Inputs` as plain `Vec<bool>` (session-only); grouped bars via manual argument offsets; biggest-spendings graph follows table row order; per-cell overflow skip (money cells only); graph matching by column-shape signature (01_research.md Handoff).
- Definitions: a **task** is one deliverable with one success-check gate and one fresh-reviewer gate; a **brief** is the overview's global context plus one task file — everything the implementer receives; a **budget** is a set of split/merge signals, not a quota. **Wire JSON** = the `serde_json::Value` captured in `UiModel.last_tables`. **GraphSpec** = the per-table graph configuration produced by `graph::graph_spec_for`.
## Timeline
| id | kind | title | depends on | files | success check / user test | size | notes |
|----|------|-------|------------|-------|---------------------------|------|-------|
| T1 | task | [T1 - egui_plot dependency + graph foundation](./03_plan_T1_egui_plot_dependency_and_graph_foundation.md) | - | gui/Cargo.toml, Cargo.lock (generated), gui/src/lib.rs, gui/src/graph.rs, gui/tests/graph_headless.rs | `cargo test --workspace` (serial) green incl. new graph tests; `cargo fmt --all -- --check` clean | 5 files / ~250-350 LOC / brief ~1300 tok | - |
| T2 | task | [T2 - cashflow graph end-to-end + placement + toggle UI](./03_plan_T2_cashflow_graph_end_to_end.md) | T1 | gui/src/model.rs, gui/src/graph.rs, gui/src/view.rs | `cargo test --workspace` + `cargo build` green; fmt clean (visual confirmation is R1's user test) | 3 files / ~200-300 LOC / brief ~1200 tok | - |
| R1 | review | User review barrier — cashflow graph: layout, toggle, money axes, line + bar appearance | T2 | - | user test: run phin-gui against a data-dir with imported transactions; select cashflow; verify default line (4 series + legend, month x-axis, money y-axis), toggle to bar (4 grouped bars/month), placement per D4 | - | D7; makes T3 provisional |
| T3 | task | [T3 - remaining four table variants](./03_plan_T3_remaining_table_variants.md) | R1 | gui/src/graph.rs (+ gui/src/view.rs only if dispatch needs a hook) | `cargo test --workspace` + `cargo build` green; fmt clean | 2-3 files / ~300-450 LOC / brief ~1500 tok | Provisional until: R1 |
| T4 | task | [T4 - architecture.md + model.rs doc updates](./03_plan_T4_docs.md) | T3 | doc/architecture/architecture.md, gui/src/model.rs | `cargo fmt --all -- --check` + `cargo test --workspace` (serial) green; doc locations updated (grep checks in brief) | 2 files / ~40-80 LOC / brief ~700 tok | - |
| T5 | task | [T5 - acceptance: 10 graph variants](./03_plan_T5_acceptance.md) | T4 | 05_acceptance.md | user signs off all 10 checklist entries | 1 file / ~0 LOC / brief ~700 tok | - |
| T6 | task | [T6 - acceptance fixes: bar/legend order, vertical date text, reset-view button, fresh view on analysis switch](./03_plan_T6_acceptance_fixes.md) | T5 (changes verdict) | gui/src/graph.rs, gui/src/view.rs, 05_acceptance.md | `cargo test --workspace` (serial) + `cargo build` green; `cargo fmt --all -- --check` clean; 05_acceptance.md updated to match the new behavior | 3 files / ~150-250 LOC / brief ~1200 tok | Triggered by the T5 changes verdict (C5); T5 is re-presented after T6 |
| T7 | task | [T7 - biggest-spendings categorical-axis labels: all 10 visible (horizontal), truncated (vertical)](./03_plan_T7_biggest_spendings_axis_labels.md) | T6 (post-completion defect in T3's graph) | gui/src/graph.rs, gui/tests/graph_headless.rs, 05_acceptance.md (if affected) | `cargo test --workspace` (serial) + `cargo build` green; `cargo fmt --all -- --check` clean; both variants show all 10 category labels (horizontal full, vertical truncated) | 2-3 files / ~80-150 LOC / brief ~1300 tok | Triggered by the post-acceptance axis-label defect report (C6); user chose fix option (b) |

## Findings log (planning)
Full scout reports: [01_research.md](./01_research.md). Planning-relevant subset:
- [scout S1,S2] egui_plot 0.38.0 requires egui ^0.37.0 (incompatible with the repo's egui 0.38.0); egui_plot 0.39.0 requires egui ^0.38.0 and its src/ is byte-identical to 0.38.0 — https://crates.io/api/v1/crates/egui_plot/versions , release notes, scout diff -rq (01_research.md A)
- [scout S1] egui_plot API: multi-series lines + legend native; grouped bars need manual argument offsets; horizontal bars native (`BarChart::horizontal()`); dual y-axes display via `custom_y_axes` but ALL axes share one transform (no independent scales); text-in-bar via `Text` items or hover `element_formatter`; bars ignore the global `label_formatter` — 01_research.md C
- [scout S2] egui_plot 0.39.0: MSRV 1.95, edition 2024, MIT OR Apache-2.0, deps egui/emath/ahash 0.8.12/nohash-hasher 0.2.0 (no heavy deps); host rustc 1.101.0, repo toolchain 1.95.0 — 01_research.md B
- [scout S3] `money::print(i64) -> String` lives in core (core/src/domain/money.rs:104,117 → "-1.234,56 €", trailing " €"); no money-only crate; cli does not re-export core; gui has no core edge — 01_research.md D
- [scout S3] The GUI already prints raw minor units today (view.rs:290,309; join_cells view.rs:431-445) — pre-existing, out of scope for this plan — 01_research.md D
- [scout S4] egui 0.38 `Context::request_screenshot` is official and handled by eframe 0.38's wgpu integration; `ColorImage` has no save() (PNG needs `image`); `EFRAME_SCREENSHOT_TO` panics on the wgpu build — 01_research.md E
- [scout S4] Host: active Hyprland session + grim + Xvfb/llvmpipe; no software Vulkan ICD; no data-dir exists — testdata fixtures must be imported before any analyze/visual check — 01_research.md E
- [scout S5] `draw_tables` renders one vertical column (view.rs:393-422); only side-by-side precedent is assign_window's `ui.horizontal` (view.rs:262-355); `draw` takes `&UiModel` (immutable) + `&mut Inputs` — clickable state must live in `Inputs` — 01_research.md F
- [scout S5] Hygiene gate forbids the substrings "eframe","egui","std::fs",… anywhere in model.rs source (model_headless.rs:1015-1024) — "egui_plot" contains "egui" → all plotting code is view-side — 01_research.md F
- [scout S6] Exact catalogs incl. the column name "average expense (truncated)"; overflow marker is money-only (count cells never carry it; biggest-spendings has none); biggest-spendings sort = |amount| DESC with deterministic tie-break chain, top 10; two multi-table assembly paths — 01_research.md G
- [scout S7] architecture.md has NO GUI dependency-edge statement (the gui edge list lives in phase-6 plan records, decision D4); "no new dependency" at :244 is scoped to the import-row browser; architecture.md is not doc-test-pinned; precedent commit e7cbeae (GUI feature + doc paragraph) — 01_research.md H
- [scout S7] The spec's "D25/D4" label conflates decisions: D25 (2026-12-15 plan) = "no prototype, no review barrier"; the edge decision is D4 — 01_research.md H
- [scout S8–S11] The phase-6 "GUI must not depend on core" clause is an agent-decided plan-record only (01_plan.md:297,394 — no separate rationale; not in architecture.md/AGENTS.md/any Cargo.toml/any test); tui's direct core edge (commit 7126835) records VALUE types + the money printer as an acceptable edge reason with the guardrail "NO transport or daemon logic" (tui/Cargo.toml:14-20); no cycle (core deps = proto + externals) — the verified basis for D2=C — 01_research.md I

## Decision log (final)
Finalized at the gate from [02_decisions.md](./02_decisions.md) (resolved 2026-12-26).
| # | decision | rationale | decider (agent\|user) | status (JUSTIFIED \| NEEDS_USER resolved) |
|---|----------|-----------|------------------------|-------------------------------------------|
| D1 | egui_plot 0.39.0 (not the spec's 0.38.0) | 0.38.0 refuted (requires egui ^0.37.0, incompatible with the pinned egui 0.38.0); 0.39.0 is the egui-0.38-line companion, src byte-identical — all API facts transfer 1:1 | user (via D1) | NEEDS_USER resolved |
| D2 | gui→core direct dependency; graph money via `core::domain::money::print` | TUI precedent (commit 7126835; tui/Cargo.toml:14-20): VALUE types + money printer with "NO transport or daemon logic" guardrail; the phase-6 GUI clause is an agent-decided plan-record with no separate rationale; no test pins gui deps; no cycle; canonical formatter, no cli surface change, no duplicated logic | user (via D2, after counter-question — verified by scouts S8–S11) | NEEDS_USER resolved |
| D3 | monthly-stats dual axes: one plot, pre-scaled count + dual formatters | egui_plot y-axes share one transform (no independent scales); pre-scale + inverse formatter delivers the exact decided UX; unit-testable | user (via D3) | NEEDS_USER resolved |
| D4 | side-by-side placement (table left, graph right) | faithful to "right beside"; assign_window precedent; the 860px width risk is visible immediately at R1/T5 | user (via D4) | NEEDS_USER resolved |
| D5 | guided manual acceptance (05_acceptance.md, 10 variants) | the user's offered fallback; zero dep/edge risk; automation carries a new `image` edge + UNVERIFIED wgpu render on this host | user (via D5) | NEEDS_USER resolved |
| D6 | architecture.md GUI-section update approved | AGENTS.md requires user approval; precedent e7cbeae (GUI feature + doc paragraph) | user (via D6) | NEEDS_USER resolved |
| D7 | R1 review barrier after T2 accepted | first instance of the render pattern reviewed before T3 replicates it on four more tables | user (via D7) | NEEDS_USER resolved |

## Coverage check
| requirement / user goal | task(s) | how verified |
|-------------------------|---------|--------------|
| Graphs beside the analyze tables, additive; tables stay visible (spec desired behavior) | T2, T3 | R1 user test; T5 checklist items 1-10 |
| Per-table graph types + one toggle each (5 tables × 2 modes, user round-2 decisions) | T1 (matching/extraction), T2 (cashflow), T3 (other four) | T1 unit tests (shape matching, series); T5 checklist items 1-10 |
| Chart rendering uses egui_plot (user decision; version per D1) | T1 (dependency), T2/T3 (rendering) | `cargo check`/`cargo build` (D1 compile proof); T5 visual |
| Proper money on axes/tooltips (user decision; i64 minor units, never float) | T1 (`money_text` → `core::domain::money::print`, D2=C), T2/T3 (axis + hover wiring) | T1 delegation-identity + golden tests; T5 checklist money-format expectations |
| Overflow values skipped when plotting | T1 (per-cell extraction → `None`) | T1 unit test (c); T5 cross-cutting check |
| One graph per table, incl. multiple/same-named tables | T1 (per-table spec), T2 (positional plot ids) | T2 id design; T5 (contract fixture: plugin table appended) |
| No graph for unknown/third-party tables | T1 (`graph_spec_for` → `None`) | T1 unit test (b) |
| Toggle state consistent with the model/view split | T2 (`Inputs.graph_toggles`, view mutates; model.rs substring-safe) | hygiene gate test (model_headless.rs:1000-1029); T5 toggle exercise |
| monthly-stats dual y-axes (count secondary, money primary) | T3 (D3 mechanism) | T3 unit tests (a),(b); T5 checklist items 5-6 |
| biggest-spendings: horizontal bars, description y-axis, date text in bar, table row order preserved | T3 | T3 unit test (c); T5 checklist item 7 |
| expense-count: line + vertical bars, count y-axis | T3 | T3 unit test (d); T5 checklist items 9-10 |
| CLI/TUI unchanged; no protocol/wire changes; no persistence/export | all tasks (Out of scope sections) | fresh-reviewer gate per task |
| architecture.md GUI-section update with user approval (AGENTS.md) | T4 (D6) | gate approval; T4 grep checks |
| Acceptance: guided manual test, 10 variants (D5=A, the user's acceptance direction) | T5 | user sign-off of the 10 checklist entries |
| Checkpoint risks: framework/taste risk of the first render pattern | R1 (after T2) | R1 user test; makes T3 provisional (D7) |
| Checkpoint risk NOT covered by R1: dual-axis + horizontal-bar/date-text variants land in T3, after R1 | T3 → T5 | T5 checklist items 5-8 are the first user contact with those variants (R1 covers cashflow only) |

## Handoff
Status: ready
Next: ./04_impl.md
