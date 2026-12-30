---
type: spec
title: GUI analyze-result graphs (issue #18)
status: frozen
---

Promoted-from: .agents/plans/2026-12-26_gui-results-graphs/00_spec.md (local scratch; frozen original)

# Spec

## Request (verbatim)

GitHub issue #18 — "Display results as graphs in GUI". Body verbatim:

> The GUI currently displays results as ASCII tables. That is fine for CLI and TUI but the GUI should utilize its capabilities, hence nice looking graphs, diagrams, whatever fits best, shall be displayed instead.

## Goal

The GUI should "utilize its capabilities" and display analyze results as nice-looking graphs **besides** the existing plain tables (additive, not a replacement), rendered with `egui_plot`, with the per-table graph types chosen by the user and proper money formatting on the axes.

## Desired behavior

- Graphs appear right beside the analyze tables; the tables themselves remain visible. Scope is the analyze-results surface only — the events log and the assign window are unchanged.
- Per-table graph behavior (each table has a default type and one toggle type; the toggle switches between the two):
  - **categories** ("income and expenses by category [year]"): default **line graph**, one line each for income, expense, net, category on x-axis. Toggle: **bar graph** (3 vertical bars per category). (User's verbatim "income expense and expense/net" is interpreted as the table's three money columns income/expense/net — confirmed by "3 vertical bars per category" in the toggle answer.)
  - **cashflow** ("cash flow [year]"): default **line graph**, one line each for income, expense, net, balance, month on x-axis. Toggle: **bar graph** (4 vertical bars per month).
  - **monthly-stats** ("monthly statistics [year]"): similar to cashflow — default **line graph**, one line per numeric column, month on x-axis, **dual y-axes**: `transactions` (count) on a secondary axis, income/expense/average expense (money) on the primary axis. Toggle: **bar graph** (same series, dual axes).
  - **biggest-spendings** ("biggest spendings [year]"): default **horizontal bars**, description on y-axis, amount on x-axis, date shown as text in the bar. Toggle: **vertical bars** (amount per description — the transposed variant).
  - **expense-count** (plugin, "expense count [year]"): default **line graph**, month on x-axis, count on y-axis. Toggle: **vertical bars**.
- One graph per table: when an analyze result carries multiple tables (possible — a same-named plugin table can be appended after a built-in one), every table gets its own graph beside it.
- Tables with no decided graph type (third-party plugin analyses, future analyses): **no graph for now** — plain rows only.
- Overflow values (cells carrying the text `"overflow"` instead of numbers in money columns) are **skipped** when plotting.
- Money values on axes/tooltips are formatted as **proper money** (e.g. €1.234,56), not raw minor units.
- Chart rendering uses the **egui_plot** crate.

## Acceptance direction

- User's words: "easiest would be screenshots for each variant. If that is not possible I'll do a manual test with your guidance how to test each."
- I.e.: a screenshot for each graph variant (5 tables × 2 toggle states = 10 variants); if automated screenshots are not feasible in this environment, a guided manual test plan the user executes, covering each variant.

## Non-goals

- CLI and TUI remain unchanged (issue: their table rendering "is fine"; user confirmed).
- No protocol/wire changes (the `analyze` `tables` payload already carries everything needed — typed columns, numeric minor units).
- No graph persistence or export.
- No graphs for unknown/third-party tables "for now".

## Constraints & tradeoff priorities

- Standing instruction: "if in doubt, ask" — later phases escalate decisions to the user rather than settling them silently.
- `doc/architecture/*.md` is the source of truth; changes require asking the user (AGENTS.md). Adding egui_plot and the graph behavior will likely require a GUI-section update in architecture.md — this must be put to the user, not invented.
- GUI must not depend on `core` (phase-6 decision D25/D4: edges only cli/proto/serde_json/egui/eframe). Adding egui_plot changes that edge list → doc change → user approval.
- Money is integer minor units, never rendered as a float (core/src/domain/result.rs:7-9,33-35; architecture.md:359); proper-money formatting must respect this.
- Model/view split: `gui/src/model.rs` is headless and window-free (test-pinned, gui/tests/model_headless.rs:8-13); `view.rs` is pure draw. Graph behavior must respect the split.
- Repo hygiene: `cargo fmt --all -- --check` clean; `cargo test --workspace` run serially only.

## Initial scan (facts that shaped the interview)

- [scout] GUI is egui/eframe 0.38; analyze tables are drawn as plain label rows (cells joined `" | "`) in `draw_tables`; module doc: "shown as PLAIN rows — the GUI re-renders nothing specially" — gui/src/view.rs:393-420, :5-6; eframe entry gui/src/main.rs:458-462
- [scout] Events log is exactly the shared `cli::render::render_event` output (analyze tables also appear there as markdown text); shared renderer convention D4 — gui/src/view.rs:4-5; cli/src/render.rs:58,167-213
- [scout] GUI captures the analyze `tables` payload verbatim as wire JSON incl. `column_types` in `UiModel.last_tables`; headless test pins the capture — gui/src/model.rs:339,448-455; gui/tests/model_headless.rs:490-513
- [scout] Wire table shape `{name, columns, column_types, rows}`; `column_types` ∈ {money,count,date,text}; money/count cells are JSON integers in minor units — doc/architecture/core-protocol.md:297-310; doc/architecture/plugin-protocol.md:179-183
- [scout] Built-in analyses: categories, cashflow, monthly-stats, biggest-spendings — core/src/protocol/analysis_work.rs:164-169; the only in-repo analysis plugin declares `expense-count` (month text, count) — plugins/analysis-rust/src/main.rs:79,141-180; pinned `list-analyses` result (4 builtin + 1 plugin) — core-protocol.md:325-327
- [scout] Table catalog (columns + example rows): categories category(Text)/income/expense/net(Money), e.g. ("finance",139000,-5499,133501), hierarchical `a:b` paths, no date column — core/src/technical/analyse_categories.rs:251-258, ~830-845; cashflow month(Text YYYY-MM asc)/income/expense/net/balance(Money, running total) — analyse_cashflow.rs:84-92, :770; monthly-stats month/transactions(Count)/income/expense/average expense(Money), e.g. ("2024-01",6,42000,-148282,-29656) — analyse_stats.rs:111-119, :867-874; biggest-spendings date(Date)/description(Text)/amount(Money negative), sorted |amount| DESC (NOT date order), top 10 — analyse_stats.rs:172-190; pinned example ["2024-01-24","MEGA MART 04",-123456] — core-protocol.md:308-310; expense-count month(Text)/count(Count), e.g. ["2024-01",2] — plugins/analysis-rust/src/main.rs:173-176; core/tests/plugin_contract.rs:1197-1203
- [scout] Month keys are `YYYY-MM` strings typed Text, never Date — analyse_cashflow.rs:17-19; plugins/analysis-rust/src/main.rs:66-71
- [scout] Overflow rows carry the text `"overflow"` instead of numbers in money columns (all three money analyses) — analyse_categories.rs:470-490; analyse_cashflow.rs:34-40; analyse_stats.rs:50-60
- [scout] An analyze result can carry multiple tables (same-named plugin tables appended after a built-in) — core/src/protocol/analysis_work.rs:774-789
- [scout] GUI analyze dropdown is data-driven from `list-analyses`; every built-in + plugin name is selectable — gui/src/view.rs:359-389; gui/src/model.rs:456-481; architecture.md:244
- [scout] No chart/plot/graph code or plotting crate exists anywhere in the repo; phase-6 plan explicitly chose plain rows — .agents/plans/2026-11-30_phase-6-user-interfaces/01_plan.md:297; grep of gui/tui/cli/proto/core sources and all Cargo.toml/Cargo.lock
- [scout] egui has no built-in chart widget; `egui_plot` 0.38.0 (version-matched companion crate, pure Rust, MIT OR Apache-2.0) exists on crates.io — https://github.com/emilk/egui_plot; https://crates.io/api/v1/crates/egui_plot/versions
- [scout] No in-repo blocker to adding a dependency: no deny.toml/cargo-deny, no workspace lints, no CI config, no license policy, no MSRV pin (host rustc 1.101.0); the "no new dependency" phrase in architecture.md:244 is scoped to the file browser only
- [scout] GUI deps today: cli, proto, serde_json, eframe 0.38.0, egui 0.38.0 — gui/Cargo.toml:13-18
- [scout] Money = i64 minor units, expenses negative; "rendered only by money::print, never as a float" — core/src/domain/result.rs:7-9,33-35; architecture.md:359
- [scout] Model/view split gate: model.rs must touch no window toolkit and no I/O — gui/tests/model_headless.rs:8-13; gui/src/lib.rs:2
- [scout] `cli::session::Client` is not Send; GUI uses a worker-thread pattern — AGENTS.md (issue #21); gui/src/main.rs:176-225
- [scout] Doc JSON examples are pinned by `<!-- test-example id=… -->` markers read by doc tests; any doc edit must keep them valid — core/tests/plugin_protocol_doc.rs:29-45; proto/src/codec.rs `doc_examples`
- UNVERIFIED: egui_plot 0.38.0 API surface (multi-series line/bar, horizontal bars, dual y-axes, text label inside a bar) — would be verified by egui_plot 0.38.0 source/docs in /plan research
- UNVERIFIED: egui_plot 0.38.0 MSRV (its 0.39.0 declares rust-version 1.95) — would be verified by its manifest/crates.io
- UNVERIFIED: feasibility of screenshot capture from the eframe/egui 0.38 app in this environment — would be verified by eframe docs/source (e.g. viewport screenshot command) or a capture spike in /plan
- UNVERIFIED: a proper-money formatter reachable from `gui` without a `core` dependency — would be verified by locating the money module's crate placement in /plan
- UNVERIFIED: third-party (non-in-repo) analysis plugins could produce other table shapes per protocol, but none ship in-repo — plugin-protocol.md:156-189; data-files.md:258-259
- UNVERIFIED: row counts for real user stores beyond the fixture/contract examples cited — would be evident from user testing

## Open assumptions (for targeted research in /plan)

- egui_plot 0.38.0 can render all decided variants: multi-series line, vertical bars, horizontal bars (biggest-spendings default), dual y-axes (monthly-stats), text label inside a bar (biggest-spendings date). If any is not supported natively, the affected behavior goes back to the user ("if in doubt, ask") rather than being silently re-designed. → RESOLVED (research S1/C + gate D1): all variants achievable with egui_plot 0.39.0 (src byte-identical to 0.38.0): multi-series line + legend native; grouped vertical bars via manual argument offsets (official-example workaround); horizontal bars native (`BarChart::horizontal()`); dual y-axes as display via `custom_y_axes` — shared transform → pre-scale + inverse formatters (D3=A); text-in-bar via `Text` items. No variant needed re-design.
- A proper-money formatter exists (or can be added) reachable from `gui` without adding a `core` dependency (edge rule above). → SUPERSEDED by gate D2=C: the formatter IS core's canonical `money::print`, reached via a NEW direct gui→core dependency (TUI precedent, tui/Cargo.toml:14-20; guardrail: no transport/daemon logic in gui); the "without a core dependency" premise is amended at the gate (see Gate amendments D2).
- Adding egui_plot + documenting the graph behavior requires an architecture.md GUI-section update; per AGENTS.md this must be put to the user (expected at the /plan decisions gate). → RESOLVED at the gate: user approved (D6=A); T4 applies the drafted wording.
- Screenshot-based acceptance is feasible in this environment; otherwise /plan must produce the guided manual-test steps the user offered as fallback. → RESOLVED at the gate: D5=A — the guided manual test is committed (T5 delivers `05_acceptance.md`, 10 variants, grim/PrintScreen capture); screenshot automation NOT committed (wgpu-render-on-this-host UNVERIFIED; `EFRAME_SCREENSHOT_TO` refuted on the wgpu build — 01_research.md E).
- Toggle state (which of the two graph types each table shows) is UI state that must live consistently with the model/view split (headless-testable model if it touches model state; view-only if purely visual) — placement to be settled in /plan. → RESOLVED in research: toggle state = plain `Vec<bool>` in `Inputs` (model.rs, substring-safe — the hygiene gate forbids "egui" there), session-only per the non-goals; the view mutates it (precedent `Inputs.analyze_name`) — 01_research.md F.
- biggest-spendings graph preserves the table's ordering (largest |amount| first), as the user's horizontal-bar description implies. → RESOLVED in research: yes — the graph follows the table's row order verbatim (deterministic tie-break chain; do NOT re-sort) — 01_research.md G.

## Clarifications

Round 1 (batched interview):
- Which results surfaces become graphs? -> "graphs should appear right besides the analyze tables, but not replace them."
- Graph choice & fallback -> "c, which types: what tables do exist? print an example for each. we need to decide for each separately."
- Dependency preference -> "use egui_plot"
- Money formatting -> "proper money"
- Acceptance direction -> "easiest would be screenshots for each variant. If that is not possible I'll do a manual test with your guidance how to test each."
- Non-goals (CLI/TUI unchanged, no protocol/wire changes, no graph persistence/export) -> "confirmed"
- Tradeoff priorities -> "if in doubt, ask"

Round 2 (per-table catalog decisions, after the scout printed the table catalog with examples):
- categories graph type -> "default: line graph, one line for each of income expense and expense/net, category on x-axis. toggle: bar graph (3 vertical bars per category)."
- cashflow graph type -> "default: line graph, one line for each of income, expense, net and balance, month on x-axis. toggle: bar graph (4 vertical bars per month)."
- monthly-stats graph type -> "similar to cashflow."
- biggest-spendings graph type -> "default: horizontal bars, description on y-axis, amount on x-axis, date as text in the bar. toggle: vertical bars."
- expense-count graph type -> "line graph, month as x-axis, count as y-axis. toggle: vertical bars."
- Toggle meaning -> "toggle different graph types (as described for each table above)."
- Unknown/third-party tables -> "No graph for now."
- Multiple tables per result -> "Yes, multiple graphs, one graph for every table."
- Overflow rows -> "yes, skip overflow values."

Round 3:
- monthly-stats mixed units (transactions=Count vs income/expense/average=Money on one axis)? -> "c" (= the offered option: dual y-axes, count on a secondary axis, money on the primary).

## Gate amendments (applied at freeze, 2026-12-26)

The provisional text above is the historical record; where an amendment below changes a rule or fact, the amendment governs. Full queue with options + answers: [02_decisions.md](./02_decisions.md); research: [01_research.md](./01_research.md).

- **D1 (spec-amendment, answered A):** egui_plot version — the initial scan's "egui_plot 0.38.0 (version-matched companion crate …)" is refuted: 0.38.0 requires egui ^0.37.0 and cannot compile against the repo's egui 0.38.0. The plan uses **egui_plot 0.39.0**, the egui-0.38-line companion (requires egui ^0.38.0 + emath ^0.38.0; src/ byte-identical to 0.38.0, so all researched API facts transfer 1:1). Affects: initial-scan line, open assumption 1, the edge-list constraint below, tasks T1–T4.
- **D2 (design + spec-amendment, answered C):** money formatter — the constraint "GUI must not depend on `core` (phase-6 decision D25/D4 …)" is **amended**: the GUI MAY depend directly on `core` for result VALUE types and the canonical money formatter (`core::domain::money::print`), under the TUI precedent's guardrail (commit 7126835; tui/Cargo.toml:14-20) of **no transport or daemon logic** in gui. Label corrected: the edge decision is phase-6 **D4** (agent-decided, recorded in .agents/plans/2026-11-30_phase-6-user-interfaces/01_plan.md:29,297,394 + 02_impl.md:149,151); "D25" (2026-12-15 plan) is "no prototype, no review barrier" — unrelated. The Desired-behavior example "€1.234,56" is corrected to the canonical formatter's actual output **"-1.234,56 €"** (trailing " €" on every axis tick — core/src/domain/money.rs:104,117; test-pinned money.rs:279-283). Affects: constraints (edge rule), Desired behavior (money bullet), tasks T1 (`core` dep + `money_text` delegation), T2, T3, T4.
- **D3 (spec-amendment, answered A):** monthly-stats dual y-axes — mechanism recorded: **one plot**, the transactions (Count) series pre-scaled into the money range, dual y-axes via `Plot::custom_y_axes` with an inverse-scale right-axis formatter (egui_plot shares ONE transform across y-axes — no independent scales; 01_research.md C.4). Affects: desired behavior (monthly-stats bullet), T1 (scale helpers + tests), T3.
- **D4 (spec-amendment, answered A):** placement — "right beside" = **side-by-side horizontal split per table** (table left, graph right; `ui.horizontal` per the assign_window precedent, gui/src/view.rs:262-355); the 860×640 window is user-resizable. Affects: desired behavior ("right beside"), T2, T3.
- **D5 (scope, answered A):** acceptance — committed path: **guided manual test**; T5 delivers `05_acceptance.md` (exact setup + 10-variant checklist with expected observables + grim/PrintScreen capture steps), executed by the user on their Hyprland session. Automated in-app screenshots NOT committed (would need a new `image` gui edge; wgpu-render-on-this-host UNVERIFIED; `EFRAME_SCREENSHOT_TO` refuted on the wgpu build). Affects: acceptance direction, T5, plan Prerequisites.
- **D6 (spec-amendment, answered A):** architecture.md GUI-section update **approved** (user, via gate): T4 adds a paragraph to "## GUI toolkit: egui" recording the egui_plot dependency, the graph behavior, and the D2=C money-formatter path. Affects: the architecture-update constraint item, T4.
- **D7 (checkpoint, answered A):** review barrier **R1** accepted — after T2 (cashflow graph end-to-end: layout, toggle, money axes, line + bar), before T3 builds the remaining four table specs on the same framework; T3 is provisional until R1. Affects: plan Timeline (R1 row), T3.

Still UNVERIFIED after the gate (carried): egui_plot 0.39.0 + egui 0.38.0 compile-coexistence (derived from manifests; verified by T1's first `cargo check`); third-party (non-in-repo) analysis-plugin table shapes (plugin-protocol.md:156-189 — shape-matching graphs simply yield "no graph"); real-store row counts / category cardinality (visual note for T5). The screenshot-automation feasibility facts (01_research.md E) remain recorded but are moot under D5=A.

## Handoff
Status: ready
Next: ./01_research.md
Open questions for planning:
- Verify egui_plot 0.38.0 capabilities for the decided variants (multi-series line/bar, horizontal bars, dual y-axes, text label inside a bar); escalate to the user if any is missing ("if in doubt, ask").
- Verify egui_plot 0.38.0 MSRV against the local toolchain (rustc 1.101.0).
- Locate/choose a proper-money formatter reachable from gui without a core dependency.
- Decide where toggle state lives (model vs view) within the model/view split.
- Confirm screenshot-acceptance feasibility; else write the guided manual-test steps (10 variants).
- Prepare the architecture.md GUI-section update (egui_plot dependency + graph behavior) for user approval per AGENTS.md.
