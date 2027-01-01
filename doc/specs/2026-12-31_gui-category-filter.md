---
type: spec
title: GUI: fuzzy filter in the assign categories window
status: frozen
---

Promoted-from: .agents/plans/2026-12-31_gui-category-filter/00_spec.md (local scratch; frozen original; durable copy omits the Request (verbatim) section)

# Spec

## Goal
The assign categories window gains a fuzzy-filter text field so the user can quickly find certain entries among many unassigned ones — the issue's wording: "There should be a text field where fzf-style fuzzy-filtering can be performed."

## Desired behavior
- A text field in the "assign categories" window that fuzzy-filters the unclassified-entries list as the user types; matching is fzf-style via the `nucleo` crate (Clarifications #1 -> "a").
- The filter matches all fields of an entry: description, date, amount, counterparty (Clarifications #2 -> "all fields").
- Query syntax is the fzf extended syntax that nucleo implements: `!` negation (a negated substring match — research S4 corrected the earlier "inverse-exact" scan note), `'` exact/literal (substring), `^`/`$` anchors, whitespace-separated AND; OR (`|`) is not supported and stays out of scope (Clarifications #1 -> scan facts S6).
- When the filter hides the currently picked entry, the pick is kept: the detail pane still shows it, it is just absent from the filtered list (Clarifications #5 -> "a").
- The filter text is cleared when the window is reopened and when ESC is pressed (gate D2); it persists across list refreshes while the window stays open (confirmed at gate D2 — every assignment refreshes the list, so a filter cleared on refresh would be useless).
- The filter field receives keyboard focus when the window opens (gate D3 -> "a"), so the user can start typing immediately.
- When the filter matches nothing but unclassified entries exist, the entries pane shows `no matches for "<query>"` (gate D4), distinct from "nothing unclassified" when the store is empty.
- The filtered list keeps the daemon's order (date, then id); filtering only removes non-matching rows and does not re-sort by match score (gate D8 -> "a").
- Filtering is client-side over the unclassified list the GUI already received; no daemon or protocol changes (Clarifications #4 -> "yes").
- The change is confined to the GUI (Clarifications #3 -> "GUI only for now").

## Acceptance direction
- Headless model tests covering the filter logic (Clarifications #7 -> "headless model test for filter logic").
- Manual GUI check (Clarifications #7 -> "manual GUI check").

## Non-goals
- TUI and CLI assign flows — explicitly out of scope "for now" (Clarifications #3 -> "GUI only for now").
- Daemon-side filtering, protocol changes, pagination — filtering is client-side (Clarifications #4 -> "yes"; the protocol has no filter command — doc/architecture/core-protocol.md:110-124).

## Constraints & tradeoff priorities
- Matcher choice: `nucleo` (user decision, Clarifications #1 -> "a"): pure Rust, MPL-2.0, 3 direct deps, "uses the exact same scoring system as fzf"; no OR support is acceptable.
- Rejected during the interview — do not revisit without a new user decision:
  - fzf binary via subprocess: end user must install fzf; wrapper crates stale (2024) (S5).
  - `skim` library: full fzf syntax incl. OR, but 22 non-optional deps (ratatui, tokio, crossterm, ...) and forces mimalloc as the global allocator (S6).
  - Simple substring matching: the user chose true fuzzy instead (Clarifications #1 -> "a").
- Client-side filtering only: `list-unclassified` answers every unclassified transaction in one result, no pagination or frame-size cap (doc/architecture/core-protocol.md:360).
- Repo conventions that shape any implementation (scan facts): strict model/view split with a headless `UiModel` (gui/src/model.rs:1-30); hygiene gate forbids `eframe`/`egui`/`std::fs`/`std::io`/`std::env`/`std::net`/`std::process`/`std::path` tokens in gui/src/model.rs (gui/tests/model_headless.rs:1066-1092); headless model tests are the test convention; egui 0.38 layout quirks pinned in AGENTS.md ("GUI layout"); `cargo fmt --all -- --check` clean; `cargo test --workspace` serially; semantic line breaks; commit heading `<type>(<scope>): T<n>: <desc>` <=72 chars (scope `gui` valid).
- `doc/architecture/architecture.md` changes require asking the user (AGENTS.md:4-5). Resolved at gate D5 -> "a": this task updates architecture.md to record the `nucleo` dependency and the client-side filter as GUI UI-state (following the `egui_plot` precedent, architecture.md:493-494); see task T3.

## Initial scan (facts that shaped the interview)
- [scout S1] The assign categories window is fully implemented — this task adds filtering, it does not build the window: `assign_window` — gui/src/view.rs:255-352; `AssignState { open, entries, categories, picked }` — gui/src/model.rs:122-135; opened via the "assign categories" button — gui/src/view.rs:83-85.
- [scout S1] The entries list renders each row as a clickable button labeled `truncated description | date | amount+currency | counterparty` — gui/src/view.rs:286-296; a click sets `inputs.assign_pick = Some(index)` — gui/src/view.rs:294-296.
- [scout S2] "Entry" = unclassified transaction: `UnclassifiedRow { id, date, amount: i64, currency, description, counterparty }` — gui/src/model.rs:82-95; "unassigned" = `Classification::Unknown` ("No override and no rule matched") — core/src/domain/classify.rs:51-53.
- [scout S2] The assign action is the `set-category` command; after assigning, the window refreshes the list (`SetCategory` + `ListUnclassified`) — gui/src/model.rs:686-697.
- [scout S2/S4] The daemon's `list-unclassified` answers every unclassified transaction in one result, no pagination or frame-size cap — doc/architecture/core-protocol.md:360; rows sorted by date then id — core/src/protocol/analysis_work.rs:1027-1032.
- [scout S3/S4] No filter/search/fuzzy code exists anywhere in the workspace (gui/tui/cli/core greps: zero hits); no fuzzy crate declared — gui/Cargo.toml (eframe 0.38.0, egui 0.38.0, egui_plot 0.39.0), Cargo.lock (grep `nucleo|fuzzy|skim|fzf`: zero hits).
- [scout S3] One text field already exists in the window (new-category name) — gui/src/view.rs:330-333; persistent text fields live in `Inputs` (precedent `assign_new_name` — gui/src/model.rs:595); the `verb_field` helper is the canonical single-field pattern — gui/src/view.rs:124-130.
- [scout S3/S4] `picked: Option<usize>` indexes the FULL `entries` vec and is re-anchored by id on refresh — gui/src/model.rs:131, 513-531; the view uses positional `enumerate()` indices — gui/src/view.rs:295 — a filtered view changes the row-to-index mapping.
- [scout S3] Headless model tests are the test convention; the assign-window suite is gui/tests/model_headless.rs:713-1064 with fixture helper `unclassified_result` (:721); hygiene gate — gui/tests/model_headless.rs:1066-1092.
- [scout S3] egui 0.38.0 has no fuzzy/search/filter widget — local registry source grep: zero hits (~/.cargo/registry/src/index.crates.io-*/egui-0.38.0/src).
- [scout S4] The frozen spec doc/specs/2026-12-31_gui-log-navigation.md lists issue #35 as out of scope for THAT task — deferred, not rejected (:26); its scout notes record facts about this window (:43-47).
- [scout S4] No blocker makes the request as worded impossible; the protocol offers no server-side filtering, so filtering can only be client-side (S4 blocker flags).
- [scout S5] fzf is written in Go with no Rust binding; subprocess invocation requires the end user to have fzf installed — https://api.github.com/repos/junegunn/fzf/languages; https://github.com/danielronalds/fzf-wrapped (README runtime-requirement note).
- [scout S5/S6] `nucleo` 0.5.0: MPL-2.0, 3 direct deps (nucleo-matcher, parking_lot, rayon), used by Helix (helix Cargo.toml:42), "uses the exact same scoring system as fzf" (nucleo README.md:8); parses `!`/`'`/`^`/`$`/whitespace-AND via `Pattern::parse`, no OR — nucleo-matcher/src/pattern.rs:240-292; negation forces exact+inverse (pattern.rs:283-285, :48-53); `Config::DEFAULT`: ignore_case true, Smart case matching.
- [scout S6] `skim` 6.0.1: MIT, published 2026-12-30, 22 non-optional deps, forces mimalloc as the global allocator (skim lib.rs:26-27); full fzf syntax incl. OR — engine/factory.rs:109-117, 160-239; library-exposed via `skim::prelude` engine factories.
- [scout S5] `strsim` 0.11.1 in Cargo.lock:5192 is a transitive TUI-side dep via ratatui (not a candle artifact, not a gui dep) — Cargo.lock, S5 dependency-chain parse.
- UNVERIFIED: egui 0.38 `TextEdit` keyboard/focus behavior (e.g. whether the filter field can auto-focus on window open; the GUI has no custom focus handling today) — would be verified by inspecting the egui 0.38 registry source in /plan.
- UNVERIFIED: whether this task requires editing doc/architecture/architecture.md — would be verified by reading architecture.md's GUI sections in /plan (changes require asking the user, AGENTS.md:4-5).

## Open assumptions (resolved at the gate / by research)
- The filter logic must be headless-testable in `gui/src/model.rs` — RESOLVED: confirmed by research (S1/S3); the filter text follows the `Inputs` string convention (precedent `assign_new_name`); the model exposes the matching full-vec indices (gate D6).
- Pick-flow remapping (`assign_pick`/`picked` carry positional indices into the FULL `entries` vec) — RESOLVED by gate D6: the model exposes the matching entry indices (a `Vec<usize>` into the full `entries`); the view renders those rows and maps clicks back to full-vec indices; `picked`/re-anchoring is untouched.
- "All fields" matching mechanism (concatenation vs nucleo multi-column) — RESOLVED by gate D1: a single concatenated haystack (full untruncated fields) scored with one `Pattern::score`; nucleo's `MultiPattern` was rejected (its `score` is AND-across-columns — the wrong semantics).
- Filter-text persistence across list refreshes — RESOLVED by gate D2: confirmed the filter persists across refreshes; cleared on reopen and on ESC.

## Clarifications
- Q: fzf-style semantics + dependency cost (true fuzzy vs substring; new dependency acceptable?) -> "could we also incorporate fzf as a library?" — then: "Do a comparison of Nucleo and Skim. Do they have "!" to negate and "'" for literal search?" — final choice: "#1: a" (nucleo).
- Q: which fields should the filter match against? -> "all fields"
- Q: GUI only (TUI/CLI out of scope)? -> "GUI only for now"
- Q: client-side filtering with no daemon/protocol changes acceptable? -> "yes"
- Q: what happens to the picked entry when the filter hides it? -> "a" (keep the pick — detail pane still shows it, it is just absent from the filtered list)
- Q: filter-text lifecycle on window close/reopen? -> "clear on reopen"
- Q: acceptance direction? -> "headless model test for filter logic and manual GUI check"

## Gate amendments
Applied at freeze (Part B), per the resolved queue in [02_decisions.md](./02_decisions.md):
- D1 (design): the "all fields" matching mechanism is a single concatenated haystack scored with one `Pattern::score` (nucleo `MultiPattern` rejected — AND-across-columns). Resolves the "all fields" open assumption.
- D2 (spec-amendment): the filter lifecycle is confirmed — persists across list refreshes; cleared on reopen AND on ESC (the ESC reset is a user addition at the gate).
- D3 (preference): the filter field auto-focuses when the window opens.
- D4 (preference): the no-match state shows `no matches for "<query>"` (distinct from "nothing unclassified").
- D5 (scope): this task updates `doc/architecture/architecture.md` to record the `nucleo` dependency + the client-side filter as GUI UI-state (task T3).
- D6 (design): the model exposes the matching full-vec entry indices; the view maps clicks back through them (resolves the pick-flow remapping open assumption).
- D7 (checkpoint): no prototype/review barrier — fully unattended; the manual GUI check remains T2's acceptance.
- D8 (preference): the filtered list keeps the daemon order (date, then id); no re-sort by score.
- Research corrections (not D-driven): the earlier scan note "`!` negation forces exact+inverse" is corrected — bare `!foo` is a negated SUBSTRING (nucleo-matcher pattern.rs:287-289); smart-case is a `CaseMatching` arg to `Pattern::parse`, not a `Config` field; `verb_field` (view.rs:125-130) has zero call sites (dead code) — the in-use text-field pattern is the new-category field + `Inputs.assign_new_name`.

## Handoff
Status: ready
Next: ./01_research.md
Open questions for planning: empty-filter-state wording (what the entries pane shows when the filter matches nothing, distinct from "nothing unclassified" — gui/src/view.rs:271-274); whether the filter field should receive keyboard focus on window open (egui 0.38 focus behavior UNVERIFIED); whether architecture.md needs an update (if so, ask the user per AGENTS.md:4-5); confirm the inferred filter-persistence-across-refresh reading at the plan gate.
