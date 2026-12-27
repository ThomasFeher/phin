---
type: decisions-gate
title: GUI analyze-result graphs (issue #18) — decisions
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

Research settled these WITHOUT a queue entry (cited facts, recorded in
01_research.md Handoff): toggle state lives in the model as plain data (model/view
split + the model.rs hygiene gate forbid any `"egui"` substring in model.rs,
including `"egui_plot"`; precedent: `Inputs.analyze_name`; session-only per the
no-persistence non-goal); grouped bars via manual argument offsets (the only
faithful path to the decided "3/4 vertical bars per category"); the
biggest-spendings graph follows the table's row order (deterministic tie-break
chain); per-cell overflow skip applies to money cells only (count cells never
carry the marker); graph-type matching by wire column-shape signature
(implements "unknown tables → no graph" without coupling to year-suffixed table
names).

## Queue

### D1 - egui_plot version: 0.39.0, not the spec's 0.38.0 [kind: spec-amendment]
Question: The spec names egui_plot 0.38.0 as the "version-matched companion crate", but research refutes that: egui_plot 0.38.0 requires egui ^0.37.0 and cannot compile against the repo's egui 0.38.0. Which plotting-crate version should the plan use?
Context: 01_research.md sections A/B — egui_plot 0.38.0 deps `egui ^0.37.0` (crates.io API; release notes "Update egui to 0.37 #270"); egui_plot 0.39.0 deps `egui ^0.38.0` + `emath ^0.38.0`, released 2026-12-01 (same day as egui 0.38.0), src/ byte-identical to 0.38.0 (scout diff -rq). Cargo caret excludes 0.38 from ^0.37 → two egui versions + type mismatch → compile failure (derived; direct compile check is the first step of T1). The user's interview answer was "use egui_plot" (crate choice, not version). MSRV 1.95 (both versions) is fine vs host rustc 1.101.0 / repo toolchain 1.95.0.
Options:
- A: Use egui_plot **0.39.0** — the egui-0.38-line companion; only version that compiles with the repo's egui 0.38.0; all researched API facts transfer 1:1 (byte-identical src). Spec amended at freeze (scan + open-assumptions lines naming 0.38.0).
- B: Use egui_plot 0.38.0 and downgrade egui/eframe to 0.37 — contradicts gui/Cargo.toml + Cargo.lock pins (0.38.0), loses egui 0.38 fixes, widens the blast radius beyond this feature.
- C: Drop egui_plot — contradicts the user's explicit "use egui_plot" decision.
Recommendation: A — 0.39.0 is the only option consistent with both the user's crate choice and the repo's pinned egui 0.38.0.
Affects: 00_spec.md (initial scan line "egui_plot 0.38.0 (version-matched companion crate…)", open assumption "egui_plot 0.38.0 can render…", constraint "Adding egui_plot changes that edge list"); tasks T1, T2, T3, T4 (dependency + docs).
Status: answered
Answer: A
Rationale:

### D2 - Proper-money formatter for graph axes/tooltips [kind: design]
Question: Graph axes/tooltips must show proper money (user decision). `money::print` lives in `core`, which gui must not depend on (phase-6 D4 edge record; spec constraint), and cli does not re-export it. How does gui get the formatter?
Context: 01_research.md section D — `pub fn print(amount: i64) -> String` at core/src/domain/money.rs:104 renders `-123456` → `"-1.234,56 €"` (German grouping, **trailing " €"** — money.rs:117); no other pub item, no suffix-free/axis variant. gui deps: cli/proto/serde_json/eframe/egui only (gui/Cargo.toml); cli→core exists but cli/src has no `pub use` of core. cli::render::tables_of is pub but returns `core::domain::result::Table` (naming it from gui still needs a core edge). cli/src/render.rs:36-37: "money is formatted exactly once by core::domain::money::print and never re-read from text". Note: the GUI today prints raw minor units (view.rs:290,309; join_cells) — fixing that is OUT of scope (tables stay as-is per spec); graphs would be the GUI's first money-formatted rendering. money::print's output carries " €" on every axis tick — verbose but canonical; a custom answer may instead require suffix-free axis labels (would need new formatting code either way).
Options:
- A: **cli re-export** — add a thin public re-export (e.g. `pub use core::domain::money::print;` or `pub mod money { pub use … }`) in cli; gui formats via cli. Single canonical formatter (honors "formatted exactly once by money::print"); gui's edge list unchanged (cli is already an edge); precedent: cli::render already exposes core-derived items (tables_of). Cost: extends cli's public surface (cli is a UI black box per architecture.md:242-244).
- B: **gui-local formatter** — a small gui module (~30-40 LOC) mirroring money::print's i64-minor-units → "1.234,56 €" logic. No cli surface change, no edge change. Cost: duplicated formatting logic with divergence risk; tension with result.rs's "rendered only by money::print" rule (a second renderer inside the GUI); free to choose axis-label style (e.g. suffix-free).
- C: **gui→core direct dependency** — violates the phase-6 D4 edge record and the spec's own constraint; listed only for completeness, NOT recommended.
Recommendation: A — keeps one canonical money implementation and respects the pinned gui edge list; the cli-surface cost is small and precedented. (If you prefer zero cli surface change and accept a local mirror, pick B.)
Affects: 00_spec.md constraints note (formatter reachability); tasks T1 (formatter wiring), T2, T3 (axes/tooltips); D1-independent.
Status: answered
Answer: C
Rationale: gui→core direct dependency — `core = { path = "../core" }` in gui/Cargo.toml; `money_text` delegates directly to `core::domain::money::print`. Follows the TUI precedent (commit 7126835; tui/Cargo.toml:14-20): VALUE types + canonical money printer only, guardrail "no transport or daemon logic" in gui. Supersedes the phase-6 D4 GUI clause for this purpose (recorded in the spec gate amendment D2). (User answered "C" at the gate, 2026-12-26, after the counter-question quoted in the validation note below — facts verified by scouts S8–S11, 01_research.md section I.)

**Validation note (Part B, 2026-12-26):** The entry was OPEN at validation — the Answer field held a counter-question, not a decision (fail-closed). Scouts S8–S11 (wid 01MAT35NKT3RA3HP44AW0D0SFB; facts in 01_research.md section I) verified the premise behind the question:
- The cited lines are imports (`use core::domain::money;` — tui/src/app.rs:67, cli/src/assign.rs:41); real call sites: tui/src/app.rs:537,552 and cli/src/assign.rs:400.
- tui has a direct, deliberate `core` dependency (tui/Cargo.toml:21, commit 7126835 / T10); the manifest records the money printer as an acceptable edge reason with the guardrail "core is still used with NO transport or daemon logic" (tui/Cargo.toml:14-20).
- The phase-6 "GUI must not depend on core directly" clause (01_plan.md:297, "D4 surface"; 02_impl.md:149,151) was decided by the AGENT during phase-6 planning, has NO separate recorded rationale, and is recorded NOWHERE else — not in architecture.md, AGENTS.md, any Cargo.toml, or any test (no test pins gui's dependency set — S9).
- No cycle: core depends only on proto + externals; core is already in gui's transitive closure via cli (S9).

**Answer to the question: the GUI CAN do the same.** Option C (gui→core direct) is no longer "listed only for completeness": it amends the spec constraint (00_spec.md:49) at freeze and supersedes the phase-6 GUI clause, following the TUI precedent (value types + canonical money printer; no transport/daemon logic in gui). **Revised recommendation: C** — add `core = { path = "../core" }` to gui/Cargo.toml; `money_text` delegates directly to `core::domain::money::print` (canonical formatter, no cli public-surface change, no duplicated logic). A (cli re-export) would have preserved the phase-6 edge list literally. C and A both inherit money::print's canonical output incl. the trailing " €" on every axis tick (money.rs:117, test-pinned money.rs:279-283); a suffix-free axis variant would need new formatting code either way and was not offered. B (local mirror) stayed not recommended (duplicates the canonical formatter). **RESOLVED: the user answered "C" at the gate (2026-12-26) — see the Answer field above.**

### D3 - monthly-stats dual y-axes: pre-scale on one plot vs two plots [kind: design]
Question: The user decided monthly-stats gets "dual y-axes: transactions (count) on a secondary axis, income/expense/average (money) on the primary". egui_plot supports multiple y-axes for DISPLAY (`Plot::custom_y_axes`) but all axes share one transform — there are no independent scales. The spec's open assumption routes non-native behavior back to the user. Which mechanism?
Context: 01_research.md section C.4 — `custom_y_axes` (plot.rs:805-813) + official custom_axes example (left %-formatter / right absolute); shared transform at plot.rs:1300-1303, single compute_bounds at plot.rs:1677 → the second axis relabels the SAME numeric range. Count values (~0-10) vs money minor units (~10^4-10^6) cannot share a range meaningfully without scaling. Pre-scaling option: plot count × factor into the money range; left axis formatter renders money (via D2's formatter), right axis formatter inverts the factor and renders raw counts.
Options:
- A: **One plot, pre-scaled count series + dual formatters** — exact decided UX (money primary axis, count secondary axis on the same chart); cost: scaling-factor logic + an exact inverse formatter (integer-safe); risk: formatter/scale mismatch would mislabel — pinned by a unit test in T1/T3.
- B: **Two stacked plots sharing the x range** (money plot above, count plot below) — no scaling trickery, honest axes; deviates from "dual y-axes on one chart" (reads as two charts).
- C: **One axis, raw values** — the count line flatlines at ~0 against money values; violates the decided UX; not recommended.
Recommendation: A — delivers exactly what the user described; the scaling+inverse-formatter pattern is small and unit-testable. B is a clean fallback if you dislike scale trickery.
Affects: 00_spec.md desired behavior (monthly-stats bullet — amend to record the mechanism); task T3 (monthly-stats variant); T1 (scale helper + test).
Status: answered
Answer: A
Rationale:

### D4 - Graph placement: side-by-side vs below each table [kind: design]
Question: The user said graphs "should appear right beside the analyze tables, but not replace them". The current view is a single vertical column (no side-by-side precedent except the assign window). Which layout?
Context: 01_research.md section F — draw_tables renders label rows in one vertical flow (view.rs:393-422), no ScrollArea/Grid/columns in view.rs; only horizontal-split precedent: assign_window's `ui.horizontal` with two `ui.vertical` columns (view.rs:262-355). Window is 860×640 (main.rs:453), user-resizable. Wide tables (categories paths, biggest-spendings descriptions) + a graph beside them would compete for width.
Options:
- A: **Side-by-side per table** (`ui.horizontal`: table left, graph right) — most faithful to "right beside"; matches the assign-window precedent; risk: 860px window squeezes wide tables and graphs (user can resize the window).
- B: **Graph below each table** (vertical stack: table rows, then its graph) — comfortable full width for both; still adjacent and additive, but "beside" reads more like "below".
Recommendation: A — faithful to the user's words; the width risk is visible immediately at the R1/T5 acceptance and cheap to switch to B if disliked.
Affects: 00_spec.md desired behavior ("right beside" — record the chosen layout); tasks T2, T3 (layout).
Status: answered
Answer: A
Rationale:

### D5 - Acceptance: guided manual test vs automated screenshots [kind: scope]
Question: The user's acceptance direction: "easiest would be screenshots for each variant. If that is not possible I'll do a manual test with your guidance how to test each." Which acceptance path does the plan commit to?
Context: 01_research.md section E — (a) in-app capture: egui 0.38 `Context::request_screenshot` is official and handled by eframe 0.38's wgpu integration, but PNG writing needs the `image` crate (a NEW gui dep edge → extra doc approval) and whether wgpu renders on this NVIDIA/Wayland stack is UNVERIFIED; (b) `EFRAME_SCREENSHOT_TO` is REFUTED on the current wgpu build (panics — wgpu_integration.rs:141-145); (c) Xvfb route unproven (no software Vulkan ICD); (d) the machine HAS an active Hyprland session + grim + Xvfb/llvmpipe, so a manual test on the user's session is executable; (e) ANY visual check first needs a data-dir with imported transactions (none exists; testdata fixtures must be imported; daemon auto-spawns).
Options:
- A: **Guided manual test** (the user's offered fallback) — T5 delivers `05_acceptance.md`: exact setup (data-dir + fixture import), per-variant steps (5 analyses × 2 toggle states = 10 variants) with exact expected observables (series count, axis labels, money formatting, overflow skipping, ordering), and screenshot capture via grim/PrintScreen. Zero new deps/code; guaranteed to work on this machine; costs the user ~15-30 min.
- B: **Automated in-app screenshots** — add a screenshot trigger + `image` dep (new gui edge, extra doc approval) + scratch data-dir setup; PNGs land in the plan dir. More code and a new dep; wgpu-render-on-this-host UNVERIFIED (a spike may be needed); the EFRAME_SCREENSHOT_TO shortcut is refuted.
- C: **B with A as fallback** — attempt automation, fall back to the manual checklist if the spike fails; most work, most robust.
Recommendation: A — it is the user's own fallback, carries zero dep/edge risk, and the user is present for acceptance anyway; B can be added later as a tooling improvement if wanted.
Affects: 00_spec.md acceptance direction (record the chosen path); task T5 (its whole shape); Prerequisites block in 03_plan.md.
Status: answered
Answer: A
Rationale:

### D6 - architecture.md GUI-section update (user approval per AGENTS.md) [kind: spec-amendment]
Question: AGENTS.md requires asking the user before changing doc/architecture/architecture.md. Adding egui_plot + graph behavior is an architecture-relevant GUI change. Approve updating the GUI section to record it?
Context: 01_research.md section H — architecture.md:416-420 ("## GUI toolkit: egui") names only egui; :242-244 GUI paragraph ("no new dependency" is scoped to the import-row browser); architecture.md has NO dependency-edge statement (the gui edge list lives in phase-6 plan records, D4) and NO analyze-tables rendering statement (those live in gui code docs: view.rs:5-6, model.rs:16-18). Precedent: commit e7cbeae landed a GUI feature WITH an architecture.md paragraph. architecture.md is not doc-test-pinned. The spec's own constraint section anticipates this update ("will likely require a GUI-section update … must be put to the user").
Options:
- A: **Approve** — T4 adds a GUI-section paragraph recording: analyze results are rendered as egui_plot graphs beside the tables (version per D1); per-table graph types are UI state held by the model; money on axes/tooltips uses the canonical formatter (path per D2); unknown tables stay plain rows. Exact wording drafted in T4's brief for your review at the gate.
- B: **Defer** — ship graphs without the doc update; violates AGENTS.md "keep up to date at all time"; NOT recommended.
- C: **You supply the wording** — T4 applies your text verbatim.
Recommendation: A — follows the e7cbeae precedent and AGENTS.md; the drafted wording is small and reviewable.
Affects: 00_spec.md constraints (architecture-update item resolved); task T4; gate amendments (also corrects the spec's "D25/D4" label conflation — the edge decision is D4, recorded in phase-6 plan docs, not architecture.md).
Status: answered
Answer: A
Rationale:

### D7 - Checkpoint: review barrier after the first table's graph (R1) [kind: checkpoint]
Question: Should the plan include a mid-plan user review barrier after the first table's graph renders end-to-end (cashflow: line default + bar toggle, layout per D4, money formatting per D2), before the remaining four tables are built on the same framework?
Context: Checkpoint assessment — "the first implementation of a pattern should be reviewed before repeating that pattern" applies: T2 establishes the render framework (layout, toggle, money axes, line+bar); T3 then builds four more table specs on it (including the two riskiest variants: monthly-stats dual axes per D3, biggest-spendings horizontal bars + date text). A prototype (P1) was considered and is NOT proposed: the risky egui_plot mechanisms are proven by official examples (custom_axes, stacked_bar, lines — 01_research.md C), and R1 + the T5 acceptance cover the residual risk; R1 keeps the schedule task-only.
What the user would test: run phin-gui against a data-dir with imported transactions; select cashflow; verify the default line graph (4 series income/expense/net/balance + legend, month x-axis, money-formatted y-axis), toggle to the bar graph (4 grouped bars per month), check placement per D4 and overflow handling if visible; ~10-15 min.
Cost: one ~10-15 min user pause between T2 and T3.
Makes provisional: T3 (its layout/series/money choices can still be re-cut with your feedback).
Options:
- A: **Accept R1** (review row after T2 in the Timeline; T3 marked "Provisional until: R1").
- B: **No checkpoints** — fully unattended T1..T5; first user contact is the T5 acceptance; risk: a taste/layout miss in T2 gets replicated across T3 before you see it.
Recommendation: A — cheap, early, and exactly the "review the first instance of a pattern" case; if you prefer fewer pauses, pick B.
Affects: 03_plan.md Timeline (R1 row; T3 provisional mark); task T3.
Status: answered
Answer: A
Rationale:
