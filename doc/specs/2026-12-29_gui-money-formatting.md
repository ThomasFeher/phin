---
type: spec
title: Human-readable money display (Euro/Cent form) across GUI, CLI, TUI
status: frozen
---

Promoted-from: .agents/plans/2026-12-29_gui-money-formatting/00_spec.md (local scratch; frozen original)

# Spec

## Request (verbatim)
The money values in the GUI are not displayed as Euro and Cent and a Euro sign as unit but as raw numbers in Cent, which is hard to read. The plots on the other side already print these values properly. So all money values shall be printed in a human readable form xxx,yy <Euro sign>.

## Goal
All money values are printed in a human readable form `xxx,yy` with a Euro sign as unit instead of raw integer-cent numbers — in the GUI (assign window, analyze tables), and per the interview also in the CLI (and the TUI if it has raw displays).

## Desired behavior
- Every money amount renders in the existing canonical numeric layout — `1.234,56 €`, `-1.234,56 €` (dot thousands grouping, comma decimal separator, 2-digit cents, leading minus for expenses) — reusing the existing canonical printer, not a new format (interview Q2).
- Scope: GUI assign window (entry-list labels, picked-entry detail pane), GUI analyze tables section, and the CLI assign list; TUI only if it has raw money displays (interview Q1: "fix CLI (and TUI if necessary) as well").
- Non-EUR rows: the record's currency code is printed in place of ` €` (e.g. `12,34 USD`), keeping the canonical numeric layout (interview Q3, answer "b").
- Assign window: the separate raw currency code is dropped from the entry-list label and the detail pane — the inline unit in the formatted amount replaces it (interview Q4: "drop it").
- Analyze tables: money cells are formatted with the same printer; the literal `"overflow"` marker cell passes through unchanged; the already-formatted events log stays as-is (interview Q5: "confirmed").

## Acceptance direction
- Both (interview Q6: "both"): headless GUI tests pinning the new formatted strings (extending `gui/tests/model_headless.rs` / `gui/tests/graph_headless.rs`), and manual inspection in the running GUI.

## Non-goals
- Changing the GUI events log — it already formats via the shared renderer and stays as-is (user confirmed, interview Q5).
- No other non-goal stated by the user.

## Constraints & tradeoff priorities
- Not stated by the user.
- Scan-derived hard constraints (facts, not user decisions): amounts must remain integer minor units on the wire/protocol and in data files, so this is a display-only change (`core/src/technical/analysis_host.rs:33-34`; `doc/architecture/plugin-protocol.md:56,177-181`; `doc/architecture/data-files.md:76`); `gui/src/model.rs` has a hygiene gate banning eframe/egui/std::fs/io/env/net/process/path, so money formatting stays view-side (`gui/tests/model_headless.rs:999-1030`); no i18n/locale/currency-selection mechanism exists anywhere in the workspace.

## Initial scan (facts that shaped the interview)
- [scout] Raw money today, GUI: assign-window entry-list label prints raw i64 amount + raw currency code (`gui/src/view.rs:315-325`); picked-entry detail pane prints `amount: {raw i64} {code}` (`gui/src/view.rs:341`); analyze "tables" section prints rows via type-blind `join_cells` where non-string cells go through `cell.to_string()` → raw integers (`gui/src/view.rs:449,453`, `view.rs:533-547`).
- [scout] The events log is NOT raw: it renders via `cli::render::render_event` (`gui/src/model.rs:376`) → `Cell::Money(amount) => money::print(*amount)` (`core/src/technical/render.rs:58-64`), test expects `-1.234,56 €` (`cli/src/render.rs:425-440`).
- [scout] Canonical printer already exists: `core::domain::money::print` (`core/src/domain/money.rs:104-117`) — sign, dot thousands grouping (`money.rs:216-235`), comma decimal, 2-digit cents, trailing ` €` (`money.rs:116`); layout A `"1.234,56 €"` (`money.rs:5-8`, tests `:279-283`); print∘parse identity (`money.rs:103`, round-trip test `:268-275`).
- [scout] GUI plots already delegate to it: `gui::graph::money_text` (`gui/src/graph.rs:319-321`, "the module's only `core` reach … (D2=C — the TUI precedent)", `gui/src/graph.rs:11-13`); plot call sites `gui/src/graph.rs:399-404,494,498-503,540,646,794,912-919`; GUI test pins delegation (`gui/tests/graph_headless.rs:299-303`).
- [scout] Precedents using the canonical printer: TUI (`tui/src/app.rs:537,552`); CLI assign table cells (`cli/src/assign.rs:395-401`). Raw CLI money remains in the assign list (`cli/src/assign.rs:121-130`).
- [scout] Domain: `Transaction { amount: i64, currency: String, … }` — amount is "count of minor units (cents) … never a float", >0 income / <0 expense (`core/src/domain/transaction.rs:37-57`); currency is an ISO-4217 code carried per record (`transaction.rs:54-57`); wire cells `Cell::Money(i64)` / `Kind::Money` (`core/src/domain/result.rs:7,32-35,74-77`); GUI `UnclassifiedRow { amount: i64, currency: String, … }` (`gui/src/model.rs:89-101`).
- [scout] Pinned wire shape: `list-unclassified` columns `id,date,amount,currency,description,counterparty`, `column_types` `text,date,money,text,text,text` (`doc/architecture/core-protocol.md:347-366`, built at `core/src/protocol/analysis_work.rs:1112-1130`); data-file amount is integer minor units (`core/src/technical/store_transactions.rs:241-242`); content-hash ids computed from stored amount digits (`core/src/technical/id.rs:76-98`).
- [scout] Overflow: money folds exceeding i64 emit per-cell `"overflow"` (`gui/src/graph.rs:38-41`, `core/src/protocol/analysis_work.rs:72-75`).
- [scout] No i18n/locale mechanism exists (grep across core/gui/cli/tui/proto/plugins: no hits); `money::print` hardcodes ` €` and German separators (`core/src/domain/money.rs:116`); `money::parse` accepts only `€`/`EUR` markers (`money.rs:120-128`).
- [scout] The helper exists and is used elsewhere — the assign window and analyze-table rows simply don't call it; unwired reuse, not a blocker.
- [scout] Same analyze data appears twice in the GUI: events log (formatted) and tables section (raw) — existing convention "money formatted exactly once by `money::print`" (`cli/src/render.rs:36-38`).
- UNVERIFIED: the claim "a foreign [currency] code is rejected by the importer" (`core/src/domain/transaction.rs:54-57`) — the scan found no such check; importers accept ANY 3-upper-case code (`plugins/importer-rust/src/main.rs:265-268`, `plugins/importer-python/importer.py:82-85,237-240`) and GUI tests carry USD rows (`gui/tests/model_headless.rs:804,823`). Would be verified by importer README/tests for an EUR-only rule.
## Open assumptions (for targeted research in /plan) — ALL RESOLVED at the gate (2026-12-30)
- TUI "if necessary": RESOLVED — research S1: the TUI has NO raw money display (both sites use `money::print`, `tui/src/app.rs:537,552`); the condition is unmet, but gate D4=A applies Q3(b)+Q4 to the TUI anyway (see Gate amendments).
- Round-trip identity: RESOLVED — gate D2=A + research S8 (executed against the real module): the currency-aware output is display-only; `parse`/`strip_currency` unchanged; `parse` accepts marker-less layout A (`parse("-1.234,56")==Ok(-123456)`, pinned `core/src/domain/money.rs:236-240`), so the importer round-trip survives value-only `print` with no parser change.
- Mechanism for currency-aware printing: RESOLVED — gate D1: a `Money { amount: i64, currency: String }` domain type in `core::domain::money`; `print` becomes value-only; `print_with_currency` renders value + unit; `Transaction` holds `Money` (D8 folded the migration in). GUI/CLI/TUI obtain the record's currency from the wire rows (`UnclassifiedRow`/`PromptEntry`); the GUI wrapper gains a currency-aware variant (`gui/src/graph.rs`, D2=C).
- Analyze tables column_types: RESOLVED — research S4/S7: `column_types` is always on the wire (`core/src/technical/analysis_host.rs:278`); `view.rs` is OUTSIDE the model.rs hygiene gate and may read it directly; the pure formatting helper lives in `graph.rs` (D2=C) so it is headlessly testable. Analyze money cells print the default ` €` — the wire carries no per-row currency.
- Non-EUR rows reaching the store/GUI: RESOLVED — research S5: the "importer rejects foreign codes" claim is REFUTED; no code rejects non-EUR codes; USD reaches the store/GUI (test-proven `gui/tests/model_headless.rs:804,823`); only built-in parsers hardcode EUR as a source constant. Q3(b) is reachable and implemented.
- Exact CLI surface: RESOLVED — research S2: the CLI assign list was ALREADY formatted at HEAD (03d8495; the "raw" premise was inaccurate); the remaining gap is currency-awareness (D3=A fixes it); the one raw surface found is the non-analyze `tables` JSON pass-through (`cli/src/render.rs:176-186,256-264`) — gate D5=A leaves it as-is (logs keep raw values).

## Gate amendments
- D1 (design): the canonical-printer reuse is amended — a `Money { amount: i64, currency: String }` domain type is introduced in `core::domain::money`; `print` becomes VALUE-ONLY (`-1.234,56`); the new `print_with_currency` renders value + unit (`1.234,56 €` for EUR/empty, `12,34 USD` otherwise). The canonical layout A numeric form is unchanged; the unit becomes explicit.
- D2 (design): the round-trip question is resolved — currency-aware output is display-only; `parse`/`strip_currency` unchanged; value-only `print` output remains parseable (marker-less layout A, executed-verified `core/src/domain/money.rs:236-240`), so the importer round-trip is unaffected.
- D3 (scope): the CLI item's premise is corrected — the CLI assign list was already formatted at HEAD; the item becomes "currency-aware unit in the CLI assign list + the separate currency-code token dropped" (Q3(b)+Q4 parity).
- D4 (scope): the TUI conditional is resolved — no raw TUI display exists (research S1); the gate nonetheless applies Q3(b)+Q4 to the TUI assign list/detail (currency-aware unit, separate code dropped).
- D5 (scope): the non-analyze `tables` JSON pass-through (CLI `list-unclassified` output + GUI events log for non-analyze results) STAYS AS-IS — logs keep raw values for debuggability (user principle); the pinned test `cli/src/render.rs:524-557` guards it.
- D6 (scope): the spec's UNVERIFIED "importer rejects foreign currency codes" is REFUTED (research S5) — no code rejects non-EUR codes; the false doc comment at `core/src/domain/transaction.rs:54-57` is corrected during implementation.
- D7 (checkpoint): no checkpoints — fully unattended implementation; manual GUI inspection happens at acceptance (after the plan).
- D8 (scope): the `Transaction`→`Money` domain migration is FOLDED INTO THIS PLAN — scope now includes the core domain/type migration; wire protocol, data files, and content-hash ids are unchanged (ids byte-identical).

## Clarifications
- Scope: GUI only? The CLI assign list has the same raw-amount pattern — fix it in this task too, or leave it? -> "yes, fix CLI (and TUI if necessary) as well"
- Format confirmation: exact rendering = the existing canonical layout — `1.234,56 €`, minus sign for expenses, i.e. reuse `money::print`/`money_text` verbatim (not a new format)? -> "yes, use existing canonical layout"
- Non-EUR rows: the canonical printer always prints ` €` regardless of the per-record currency code. For a row with `currency=USD`: (a) always print ` €`, (b) print the record's currency code instead (`12,34 USD`), or (c) something else? -> "b"
- Currency code in the assign window: keep the raw code column, drop it (redundant with ` €`), or keep it only for non-EUR? -> "drop it"
- Analyze tables: money cells formatted with the same printer (`"overflow"` passes through unchanged), events log stays as-is? -> "confirmed"
- Acceptance direction: headless GUI tests pinning formatted strings, manual inspection, or both? -> "both"

## Handoff
Status: ready
Next: ./01_research.md
Open questions for planning: currency-aware output mechanism and round-trip/parse implications; TUI raw-display audit; column_types plumbing for the analyze tables under the model.rs hygiene gate; full CLI raw-money surface; EUR-only-enforcement verification (UNVERIFIED scan item).
