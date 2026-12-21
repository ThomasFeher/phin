---
type: plan-overview
title: Fix issue #16 — always-present categories, local decision model, assignment UX, real TUI
---
Task: [00_task.md](./00_task.md)
Research: [01_research.md](./01_research.md)
Date: 2026-12-15
Goal: Resolve issue #16 (missing categories.csv, category suggestions) by seeding categories, adding a local CPU decision model for classification, and building assignment UX in GUI/CLI/TUI — replacing the TUI REPL with a real TUI.
Plan format: detailed-v2

## At a glance

**User-facing changes**
- A brand-new data directory now gets a starter `categories.csv` written automatically (income, housing, food, transport, utilities, health, insurance, gifts with common children). The issue #16 warning `categories.csv could not be read: No such file or directory` disappears for fresh stores — `analyze categories` works out of the box.
- NEW optional feature: set `classifier.model = "sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2"` in `phin.toml` (the pre-configured default config names this model). The model weights are downloaded automatically once (hash-verified, ~470 MB, into the data dir `models/`). Transactions not matched by any rule are matched to the closest existing category (score ≥ `classifier.threshold`, default 0.4). If the config contains no model, there is no ML classification — exactly today's rules/overrides behavior.
- New CLI verbs: `list-categories`, `list-unclassified [year]`, `add-category <name> [parent]`, `assign-categories` (interactive prompt: shows each unclassified entry with a numbered category list; pick a number, or `n <name>` to invent a new category, or `s` to skip).
- GUI: new `assign categories` button opens a window listing unclassified entries; clicking one opens a popup showing the entry, existing categories as a clickable list, and a text field for a new category.
- `phin-tui` becomes a real terminal UI (ratatui, two panes: output log + command line) instead of the line-based REPL, with a dedicated category-assignment screen.

**Architectural changes**
- New dependencies (first additions beyond the current set): `candle-core`/`candle-nlp`/`tokenizers` in `core` (pure-Rust ML inference), `ureq` in `core` (first outbound network in the workspace; TLS via its default crypto), `ratatui` + `crossterm` in `tui`.
- Wire protocol (append-only rows, positions 10-12 after `list-analyses`): `list-categories`, `list-unclassified`, `add-category`. No new events, no protocol version bump (unknown commands stay forward-compatible).
- Data files: `categories.csv` loses its "rewritten by hand only" status — the core now seeds it when absent and appends via `add-category`; it stays hand-editable. New `models/` directory in the data dir (weights cache, machine state like `state/`). New config keys `classifier.model`, `classifier.threshold` (`phin.toml` only — env vars remain forbidden).
- Classification precedence becomes: user override > rules > **decision model** (≥ threshold) > unknown. The model result is derived on every read and never stored — R003 ("classification is derived, never stored") survives with the model as a fourth input.
- Architecture doc "Local only" rule is refined, not dropped: all computation and all user data stay on the machine; the single exception is the one-time download of hash-pinned model weights from a built-in registry.

**Estimated size**
- ~2,600-3,900 production LOC (medium confidence — ML/TUI crates are evolving APIs; sizes cross-checked per task in the index), ~25-30 files, 10 tasks.

**User interactions**
- None — fully unattended. The user explicitly chose to test the finished product (decision D25): no prototype, no review barrier. Longest unattended stretch: T1..T10 (~2,600-3,900 LOC, entire plan).

**Risks / UNVERIFIED**
- `candle`'s support for the XLM-RoBERTa/MiniLM architecture and the exact current crate versions are UNVERIFIED. Verification: `cargo add` the current `candle-core`/`candle-nlp` in T5 and load the pinned model in an `#[ignore]` test; if candle cannot run it, fall back to `tract-onnx` (decision D26 names the fallback).
- Model file sha256 digests: UNVERIFIED until fetched once at implementation time — the built-in registry written in T4 is the authoritative pin; values must be fetched by downloading from the Hugging Face `resolve/main` URLs, never guessed.
- CPU latency of the multilingual model UNVERIFIED (expect ~0.1-0.5 s per embedded transaction; only rule-unmatched rows are embedded). An opt-in ignored test in T5 measures it; the user's product test exercises it.
- Target of the real-TUI ticket assumed to be the `phin-tui` crate (reading of "which should be the CLI already"); if the user meant the `phin` CLI binary, only T9/T10's crate location changes.

**Prerequisites**
- Implementation machine needs network access to `crates.io` and `huggingface.co` (one-time model download for the ignored model test); ~1 GB free disk (model ~470 MB + build dir).

## Context (applies to every task)
- Goal / success shape: issue #16 closed — a fresh store has categories pre-seeded, unclassified transactions can be auto-classified by a locally-run, configurable, auto-downloaded decision model, and every surface (GUI, CLI, real TUI) can list unclassified entries, pick an existing category, or invent a new one.
- Non-goals: cloud LLM/agent integration (dropped, D21); daemon-side inference of *stored* categories (model output is never written to overrides/rules); plugin protocol changes (plugin-protocol.md untouched); GUI table editing; making `categories.csv` append-only.
- Architecture / conventions (source of truth: `doc/architecture/`):
  - Wire: commands are table-as-data, rows may only be APPENDED (`proto/src/commands.rs:173-181`, `:236-238`); doc parity test `proto/src/commands.rs:740` reads the "All known commands" table of `core-protocol.md:147-161`; `PROTOCOL_VERSION=1` (`proto/src/commands.rs:86`); `Command` enum `proto/src/command.rs:58-87`, variant↔row mapping BY POSITION `:158-240`.
  - Work chain: `RefineWork → AnnotationWork → AnalysisWork → ImportWork` (`core/src/main.rs:357-364` daemon, `:463-466` pipe); `AnalysisWork::do_command` `core/src/protocol/analysis_work.rs:233-249`; `RefineWork::do_command` `core/src/protocol/refine_work.rs:161-166`.
  - Config: `phin.toml` in the data dir is the ONLY config source (`doc/architecture/data-files.md:176-178`); nested key pattern `transport_cfg.rs:568-650`, typed getters `text_of:458-479`/`int_of:483-508`, `ConfigIssue` enum `transport_cfg.rs:274-347`, refuse/warn-to-stderr-and-continue `core/src/main.rs:200-233,311`.
  - Store writers: `fs_atomic::write_atomic`/`write_atomic_bytes` (`core/src/technical/fs_atomic.rs:174/:214`) — temp+rename, `.bak` only when previous bytes non-empty, dirs auto-created; NO "write if absent" helper — convention: read text → mutate in memory → `write_atomic` whole file (`refine_work.rs:53-57`).
  - Categories codecs, all currently test-only: `store_sidefiles.rs` `Category:466`, `read_categories:488`, `write_categories:528`, `append_category:542` (skips exact-duplicate row). `domain/category.rs`: `from_csv:169`, `roots:218`, `children:224`, `validate:241`, `is_valid:271`; `Tree` has no CSV renderer.
  - Classification: `view::read_view:152` (view.rs) merges transactions/annotations/overrides/rules; `domain/classify.rs:87` — last matching override wins, then last rule, else `Unknown`; `Classification { Category(String), Unknown } :67-73`; `view::Entry { transaction, category } :53-57`.
  - Analyze: `analyse_by_name:358` → `run_analyze:399`; warnings as `log` WARN `:427-433`; `tables` payload via `analysis_host::json_of_table:256` (keys `name/columns/column_types/rows`).
  - CLI verbs: `cli/src/args.rs:156-214` (7 verbs; `set-category` reason pinned to `"user"` `:69`); usage test pins the verb list in `cli/tests` (`t1_usage_text_names_every_verb_and_flag` at `:1207-1217` of the cli args test area).
  - TUI: NO TTY framework today — `tui/src/model.rs:58-136` (`CommandRunner` seam, `SessionModel::handle_line`), `tui/src/main.rs:120-145` stdin line loop + println; scripted tests `tui/tests/tui_lifecycle.rs` exercise `SessionModel` — keep that API alive.
  - GUI: `gui/src/model.rs` must stay toolkit/IO-free (gate test `gui/tests/model_headless.rs:412`); only popup mechanism is `egui::Window` (`gui/src/view.rs:146-221` browse popup pattern); `selectable_value` combo pattern `view.rs:241-247`; events rendered via `cli::render::render_event` (`gui/src/model.rs:150`).
  - Constraints refined by T1 (architecture.md): Local-only `architecture.md:36`, `:59`, `:285`; classification purity `:243`, `:321-323`; append-only + atomic rules `data-files.md:46-59`; categories.csv "directly editable (rewritten by hand…)" `data-files.md:53`.
- Build / test / lint commands: `cargo test --workspace` (the gate, README.md:30,37); `cargo fmt --all -- --check` must be clean (AGENTS.md:11); separate fmt commit. No justfile/CI.
- Environment facts: edition 2024 throughout; no HTTP/ML crates in Cargo.lock today (verified grep); only outbound I/O today: pdftotext/pandoc child processes, plugin children, loopback TCP.
- Global decisions (bind all tasks): D15 (seeded categories always present), D16 (local CPU decision model, multilingual default), D17 (no model in config ⇒ ML off), D18 (threshold default 0.4, configurable), D19/D20 (none ⇒ prompt existing/new; GUI popup + CLI + TUI), D21 (no LLM/agent), D22 (doc amendments approved), D23/D26 (candle pinned, tract fallback documented), D29 (sha-pinned model registry, download at core start, failure ⇒ warn + rules-only), D30 (precedence override > rules > model ≥ threshold > unknown; model never stored).
- Definitions: task/brief/budget per plan skill; "decision model" = sentence-embedding encoder scoring each transaction description against category names; "none" = no match ≥ threshold ⇒ remain `unknown` ⇒ prompt flow.

## Task index
| id | title | depends on | files | success check | size |
|----|-------|------------|-------|---------------|------|
| T1 | [Docs: decision model + local-only amendment](./02_T1_docs-classification-model.md) | - | doc/architecture/architecture.md, doc/architecture/data-files.md | `cargo test --workspace` green; no protocol-table edits | ~120 doc lines / 2 files |
| T2 | [Seed categories.csv when absent](./02_T2_seed-categories-csv.md) | T1 | core (analyse_categories, main), core tests | new test `seeds_categories_csv_when_absent`; full suite green incl. end_to_end | ~120 + tests / 3 files |
| T3 | [Config keys classifier.model/threshold](./02_T3_config-classifier-keys.md) | T1 | core/src/technical/transport_cfg.rs, core/src/main.rs, data-files.md, cli/tui parity test | unit tests for 2 keys + refusal text; suite green | ~220 + tests / 2-3 files |
| T4 | [Model registry, download, cache in models/](./02_T4_model-download-cache.md) | T3 | core (model_registry.rs, model_store.rs, main startup), Cargo.toml, data-files.md | unit tests (sha mismatch, resume, atomic); `#[ignore]` real-download test passes manually | ~350 + tests / 4-5 files |
| T5 | [Embedding classifier + view layer](./02_T5_embedding-classifier.md) | T2, T4 | core (category_classifier.rs, sentence_encoder, view.rs, analysis_work.rs), Cargo.toml | pure scoring unit tests; `#[ignore]` model test; suite green | ~450 + tests / 5 files |
| T6 | [list-categories / list-unclassified / add-category commands](./02_T6_category-commands-protocol.md) | T1, T5 | proto (command.rs, commands.rs), core (refine_work, analysis_work), cli/src/args.rs, core-protocol.md, cli tests | proto doc-parity test green; new lifecycle test `category_commands_lifecycle.rs`; usage test updated | ~400 + tests / 7 files |
| T7 | [GUI assignment popup + assign-categories window](./02_T7_gui-assign-popup.md) | T6 | gui/src/model.rs, gui/src/view.rs, gui/tests | model-headless gate green; new headless tests for popup flow | ~350 + tests / 3 files |
| T8 | [CLI assign-categories interactive prompt](./02_T8_cli-assign-prompt.md) | T6 | cli/src (assign.rs, main.rs), cli/tests | scripted-stdin lifecycle test; suite green | ~300 + tests / 3 files |
| T9 | [Real ratatui TUI shell replacing REPL](./02_T9_real-tui-shell.md) | T6 | tui/Cargo.toml, tui/src (main.rs, app.rs), tui/tests | existing scripted `tui_lifecycle` tests green unchanged; TestBackend render tests | ~600 + tests / 4-5 files |
| T10 | [TUI category-assignment screen](./02_T10_tui-category-screen.md) | T6, T9 | tui/src (assign screen), tui/tests | screen state-transition tests; suite green | ~350 + tests / 3 files |
| T11 | [Lazy model download at first classifier use](./02_T11_lazy-model-download.md) | T4, T5 | core/src (main.rs startup hook, analysis_work.rs, model_store pub), doc/architecture 2 files | no-network-at-start test; first-use fetch via injected fake; warn-once+rules-only | ~100-150 + tests / 5 files |
| T12 | [Handshake store identity](./02_T12_handshake-store-identity.md) | T11 (transport area settles after; file overlap: none) | proto/src/handshake.rs, core transport, doc/architecture/core-protocol.md | handshake unit tests; cross-store hijack lifecycle test (stale lock + foreign daemon → typed refusal, no spawn) | ~150-200 + tests / 4 files |
| T13 | [Seed default phin.toml](./02_T13_seed-default-phin-toml.md) | T3, T4 (default id + keys exist) | cli/src/session.rs, cli tests, doc/architecture 2 files | seed-once/no-overwrite/parse-defaults tests; core untouched | ~80-120 + tests / 4 files |
| T14 | [GLS importer](./02_T14_gls-importer.md) | T13 (seeded config makes classification visible after import works) | core/src/technical/parse_bank_gls.rs, importer_host.rs, testdata/generate.py, doc 1-2 files | parser unit + marker tests; lifecycle import of synthetic gls.pdf; year-roll pins | ~400-600 + tests / 4 files |
| T15 | [Transport whole-line UTF-8 decoding](./02_T15_transport-line-decoding.md) | T14 (surfaced by it) | core/src/technical/transport.rs | multibyte unit test; real-socket umlaut regression | ~40-80 + tests / 1-2 files |
| T16 | [GLS spaced-text + import signal](./02_T16_gls-spaced-text-import-signal.md) | T14, T15 | parse_bank_gls normalization, importer_host warn-on-unsupported, fixtures | spaced-variant fixture test; marker exclusion under normalization; unsupported-file warning pin | ~150-250 + tests / 4-5 files |

## Findings log (planning)
- [scout S1/S2] categories.csv is never written by production code; codecs `read_categories:488`/`write_categories:528`/`append_category:542` have no production callers; `Tree` has no CSV renderer — core/src/technical/store_sidefiles.rs, core/src/domain/category.rs:169-277.
- [scout S1] missing-file warning path pinned by tests: `analyse_categories.rs:88-93` complaint, `:972-978`; empty-tree collapse to `unknown` row `:222-230`.
- [scout S4] NO LLM/AI anywhere in docs/code/deps today (exhaustive grep); only outbound I/O: pdftotext, pandoc, plugin children, loopback TCP — Cargo.lock has zero HTTP/TLS/ML crates (452-4701-line greps empty).
- [scout S4] architecture.md:36/59/285 local-only rules; :243/:321-323 classification purity; :253-267 R004 sequence.
- [scout S5] config surface: `basic-toml 0.1.10` (core/Cargo.toml:17), keys `core.*`/`plugins`/`analysis_plugins` only, unknown keys silently ignored (`transport_cfg.rs:399,570,740,811`); env-var config forbidden data-files.md:176-178; nested-key pattern :568-650; `ConfigIssue` :274-347; stderr-continue core/src/main.rs:200,311.
- [scout S5/S6] proto commands append-only commands.rs:173-181/:236-238; doc-parity test :740; `Event` enum not data-driven proto/src/event.rs:85-107; error codes core-protocol.md:307-326.
- [scout S6] no store-init concept, no sentinel, no versioned marker; files created lazily via `fs_atomic::ensure_directory:63`; `write_atomic:174`/`write_atomic_bytes:214`, `.bak` only on non-empty previous, no write-if-absent helper.
- [scout S6] `view::Entry` fields + `Transaction` fields (id;date;amount;currency;description;counterparty;source — no account) view.rs:54-56, domain/transaction.rs:42-65; `read_view:152` merge order; `learn::propose_rule:224` used at refine_work.rs:316-331.
- [scout S6] gates: `cargo test --workspace` README.md:30,37; `cargo fmt --all -- --check` AGENTS.md:11; `tests/tests/end_to_end.rs` step (e) :1173 / (g) :1432-1445 is THE analyze E2E test; `gui/tests/model_headless.rs:412` eframe-free gate.
- [scout TUI] tui crate = plain stdin REPL, no crossterm/ratatui anywhere; `SessionModel::handle_line model.rs:77`, send `:104-106`, main loop main.rs:120-145; scripted tests tui/tests/tui_lifecycle.rs (:203,:243,:273,:296,:319,:357,:406,:425,:817); `list-analyses` is not a CLI verb; cli has zero stdin-reading code (`std::io::IsTerminal` not used anywhere).
- [scout S2] data-files.md inventory + append-only/atomic text :46-59 quoted verbatim in T1/T2 briefs; report/ pattern :160-167 is the model for regenerated machine data.

## Decision log (planning)
| # | decision | rationale | decider | status |
|---|----------|-----------|---------|--------|
| D15 | categories.csv always exists — seeded starter set when absent | issue #16: "provide a set of initial categories" + user proposal | user | NEEDS_USER resolved |
| D16 | Local CPU decision model (sentence embeddings), multilingual default `paraphrase-multilingual-MiniLM-L12-v2`, German+English | user answers 3,1 (LLM dropped) | user | NEEDS_USER resolved |
| D17 | `classifier.model` absent in config ⇒ ML layer off; rules/overrides keep working | user answer 6 + confirmed | user | NEEDS_USER resolved |
| D18 | Similarity threshold default 0.4, configurable `classifier.threshold` | user answer 4 | user | NEEDS_USER resolved |
| D19 | "none" ⇒ prompt user: pick existing category or invent new | user answer 5 | user | NEEDS_USER resolved |
| D20 | Prompt surfaces: GUI popup (clickable existing list + new name), CLI equivalent prompt, TUI same | user answer 5 | user | NEEDS_USER resolved |
| D21 | LLM/cloud/agent direction dropped; local decision model only | user answer 1 | user | NEEDS_USER resolved |
| D22 | Architecture-doc amendments approved (local-only refined, classification layer, data-files contract change) | user answer 7; AGENTS.md requires doc updates | user | NEEDS_USER resolved |
| D23 | Model runtime = `candle` (+ `tokenizers`), pure Rust; `tract-onnx` documented as fallback if candle cannot run the architecture | genuine fork but D25 forbids a prototype to settle it; candle = safetensors + HF tokenizer.json native, no ONNX graph surgery, no C deps; fallback keeps the plan valid | agent | JUSTIFIED |
| D24 | Model ids map to a built-in registry with pinned sha256 digests; unknown id ⇒ warn + classifier off; download at core start (stderr progress like config warnings), failure ⇒ warn + rules-only for the session | hash-pinning (sha2 crate already present) prevents silent supply-chain drift; startup download matches "downloaded automatically in case it is not already there"; no blocking of per-command reads | agent | JUSTIFIED |
| D25 | NO checkpoints: user tests the finished product; no prototype, no review barrier | user explicit answer "No, I'll test the finished product" | user | NEEDS_USER resolved |
| D26 | See D23 — candle pinned without spike; T5 carries an `#[ignore]` model test as the verification hook | forced by D25 (no pre-implementation spike allowed) | agent | JUSTIFIED |
| D27 | Real-TUI ticket becomes tasks T9 (shell) + T10 (category screen) in this plan; `SessionModel`/`CommandRunner` API stays so scripted tests survive | user asked for the ticket; splitting shell from screens satisfies the budget rule | user | NEEDS_USER resolved |
| D28 | Seeding writes ONLY when categories.csv is absent; present-but-empty file is respected (no overwrite) | preserves user intent; avoids `.bak` noise and clobbering an emptied tree | agent | JUSTIFIED |
| D29 | See D24 (registry/sha/startup) | — | agent | JUSTIFIED |
| D30 | Precedence: override > rules > model(score ≥ threshold) > unknown; model result never stored; `view::Entry` gains a `source` marker | keeps R003 and R004 intact; prompt flow reads `unknown` entries; model never teaches rules (learning stays correction-driven) | agent | JUSTIFIED |
| D31 | Seed list content: the 8-root starter set listed in T2 (user pre-approved "your proposed list") | generic banking/finance set; still hand-editable | user | NEEDS_USER resolved |
| D32 | New commands appended as rows 10-12 with `tables` payloads (not custom payload keys) so every renderer gets output for free | list-analyses is the template; `json_of_table:256` is the existing serializer | agent | JUSTIFIED |
| D33 | GUI popup = `egui::Window` pattern (browse_popup precedent view.rs:146-221); no new egui widget crate | only in-repo popup mechanism; keeps model/view split gate | agent | JUSTIFIED |
| D34 | Skill harvesting: NO skill task — the repo already documents its own conventions in doc/architecture (source of truth); a skill would duplicate them | decision; no repeatable out-of-repo procedure emerged that isn't already in docs | agent | JUSTIFIED |

## Coverage check
| requirement / user goal | task(s) | how verified |
|-------------------------|---------|--------------|
| Issue #16: missing categories.csv warning on analyze | T2 | `seeds_categories_csv_when_absent` test; analyze E2E unchanged |
| "Should be possible to get suggestions for categories" (assignment) | T5 (auto-classify), T6-T10 (prompt flow) | scoring tests + lifecycle + GUI/TUI/CLI tests |
| "Provide a set of initial categories" | T2 (seed list D31) | seed test asserts exact starter rows |
| Configurable LLM/decision model + auto-download | T3, T4 | config unit tests; sha-mismatch test; ignored real-download test |
| "none" ⇒ user prompted existing/new category | T6 (commands), T7 (GUI), T8 (CLI), T10 (TUI) | per-surface tests named in the briefs |
| Architecture docs reflect the classification model | T1 | doc content review in task; `cargo test --workspace` |
| Ticket: real TUI instead of REPL | T9, T10 | tui_lifecycle scripted tests + TestBackend tests |
| User tests the finished product (no checkpoints) | D25 | final product: `phin-gui`/`phin`/`phin-tui` with classifier configured |

## Handoff
Status: ready
Next: ./03_impl.md
