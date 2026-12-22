---
type: plan-overview
title: Classifier scoring cache + batched encoding (issue #20)
---
Task: [00_task.md](./00_task.md)
Research: [01_research.md](./01_research.md)
# Plan
Date: 2026-12-21
Goal: make classifier-using analyses fast on repeat runs: batched candle encoding plus a persisted, regenerable sentence-embedding cache in `state/`, and an idle-window fix so long commands survive the default 900 s timeout.
Plan format: detailed-v2

## At a glance

**User-facing changes**
- First classifier-using `analyze`/`list-unclassified`/`report` on a store encodes every unknown transaction once; every later command re-uses the cached embeddings and runs at rules-only speed (the 32-minute first pass becomes a one-time cost per store/model).
- Entry points unchanged: `analyze categories`, `analyze biggest-spendings`, `list-unclassified`, `report` over the daemon — same tables, same thresholds, same precedence.
- Changing `classifier.threshold` or editing `categories.csv` no longer re-encodes anything — scores are recomputed instantly from cached embeddings.
- A new machine-state file appears in the store: `state/classifier-cache.csv` (plain text, regenerable, safe to delete; deleting it just costs one re-encode).
- A long-running command (e.g. a 30-minute first analyze) no longer kills its own connection: the idle window pauses while a command runs and restarts when the command completes — the per-store `core.idle_timeout = 7200` workaround is no longer needed.

**Architectural changes**
- `core/src/technical/sentence_encoder.rs`: new `encode_batch` (padded candle batch, manual truncation/padding identical to the single-text path); candle stays the only candle call site.
- `core/src/technical/category_classifier.rs`: `EncoderLike::encode_batch` + `CategoryScorer::score_batch` + `CategoryScorer::persist_cache` gained as defaulted, object-safe methods; `Classifier` gains an in-memory embedding cache.
- New module `core/src/technical/classifier_cache.rs` (sidecar parse/render/identity).
- `core/src/technical/view.rs`: `read_view_with` scores in a two-phase (collect, batch-score, apply) pass; table output unchanged.
- `core/src/protocol/analysis_work.rs`: wraps the scorer slot, calls `persist_cache` after classifier-using commands.
- Data format: new `state/classifier-cache.csv` (CSV codec, `# identity:` comment); the doctrine in `architecture.md:335-339` is reworded (classification stays never-stored-as-fact; the embedding cache is regenerable machine state like `models/`). User approved this amendment (decision 2).
- Protocol: `core-protocol.md` idle-window semantics change (running commands are not idle time; window restarts at command completion) — client (`transport.rs` `StreamText`) and daemon clock both follow. No dependency changes.

**Estimated size**
- ~700-1,100 production LOC (~±30%, medium confidence; exact per-task sizes in the Task index), 6 source files + 3 docs + 2 test files (one new module), 4 tasks.

**User interactions**
- None - fully unattended (user declined all proposed checkpoints, decision 12).
- Longest unattended stretch: T1..T4 (all of it, ~700-1,100 LOC, before issue #20 can be closed).

## Context (applies to every task)
- Goal / success shape: issue #20 closed in substance — first-pass encoding happens once per (store, model); later passes take seconds not 32 minutes; encoding runs in batches not one-text-at-a-time; a long command survives the default idle timeout. `cargo test --workspace` stays green throughout.
- Non-goals: no GPU; no new model or model-registry change; no cache of final categories (decision 1 = variant A); no rule/override changes (rule/override hits already bypass the model — `view.rs:196-201`, unchanged); no SQLite/parquet; no XDG cache location.
- Architecture / conventions (research + scout findings, all verified):
  - Scoring loop: `view::read_view_with` @ `core/src/technical/view.rs:178-221` — per-row `classify` then only still-`Unknown` rows reach `scorer.score` (text = `format!("{} {}", description, counterparty).trim()`, gate `score >= threshold` @ :208-210); rows strictly in `transactions.csv` order.
  - Scorer/encoder seams: `CategoryScorer` @ `category_classifier.rs:47-52` and `EncoderLike` @ :59-63 — both object-safe; the only implementors are `Classifier` (:65, :126), `StubEncoder` (:409, `#[cfg(test)]`), `StubScorer` (`view.rs:762`, `#[cfg(test)]`). Nothing in cli/tui/gui/plugins implements them.
  - Candle facts: `candle-core/transformers/nn 0.11.1`, `tokenizers 1.0.0` (`core/Cargo.toml:19-22`); `Device::Cpu` only (`sentence_encoder.rs:99`); `MAX_TOKENS = 128` (`:38`); single-text path truncates manually post-encode (`:152-155`); no threading knobs anywhere in the repo.
  - Model identity: `DEFAULT_MODEL_ID` + three sha256 pins @ `model_registry.rs:19,58-78`; the test-store files hash-verified MATCH (scout S8); cache dir `models/<id>` @ `model_store.rs:92`.
  - Atomic writes: `fs_atomic::write_atomic` is the single owner of atomicity (temp `<path>.phiptmp` + rename + `.bak`); plain-text CSV codec @ `core/src/technical/csv.rs`; cache files are machine state (precedent: `state/markers.csv` — "a corrupt marker file is treated as empty").
  - Doctrines to amend (user approved): `architecture.md:335-339` ("never stored"), `:343`, `:224`, store layout `:311`; `data-files.md` `state/` table @ :167-172.
  - Idle timeout: daemon shared window + client read deadline = remainder (`transport.rs:393-416, 491, 1305-1323, 1980-1993`; `cli/src/session.rs:157-167`); protocol text `core-protocol.md:16, 27-32`; constants `HANDSHAKE_TIMEOUT_SECONDS=5` @ `transport.rs:1570`, `DEFAULT_SPAWN_WAIT_SECONDS=5` @ :823; default idle 900 @ `transport.rs:234`.
  - Test conventions: per-module `test-scratch-<module>/p<pid>` scratch dirs; no candle in unit tests (stub seams); real-model runs are `#[ignore]` (`measures_multilingual_model_on_fixture_text` @ `category_classifier.rs:627-695`); daemon lifecycle tests in `core/tests/transport_lifecycle.rs` (e.g. :473, :1265 idle-timeout tests).
- Build / test / lint commands: `cargo build --workspace`, `cargo test --workspace` (the gate, README.md:37), `cargo test --workspace -- --ignored` (real model), `cargo fmt --all -- --check` must be clean (reformat in its own commit, AGENTS.md). No CI, no clippy gate (scout S8).
- Environment facts: model cache warm at `/home/tom/phin-teststore/models/...` (470 MB safetensors, hashes verified); host 12 threads / 46 GiB RAM; git worktree clean, branch `main`.
- Global decisions: 1 (embeddings-cache variant A), 2 (doctrine amendment approved), 3 (cache in `state/classifier-cache.csv`), 4 (model-identity stamp invalidation), 8 (idle fix incl. busy-pause), 15 (text key = first 20 hex of sha256 of the trimmed scoring text), 16 (batch embeddings may differ from single ones at ulp level; ignored cosine test pins equivalence).
- Definitions: scoring text = the trimmed `"description counterparty"` string built at `view.rs:203`; cache identity = sha256 hex prefix 20 of `model_id + ";" + the three registry file digests`; "in-flight command" = a command the daemon has received and not yet answered with a terminal event.

## Task index
| id | title | depends on | files | success check | size |
|----|-------|------------|-------|---------------|------|
| T1 | [T1 - Batched sentence encoding in the encoder](./02_T1_batched-encoding.md) | - | `core/src/technical/sentence_encoder.rs`, `core/src/technical/category_classifier.rs` | `cargo test --workspace` green; new `encode_batch` unit tests pass; ignored equivalence test cosine ≥ 0.9999 | 2 files / ~150-250 LOC |
| T2 | [T2 - Batched scoring through the view](./02_T2_batched-scoring.md) | T1 | `core/src/technical/category_classifier.rs`, `core/src/technical/view.rs` | `cargo test --workspace` green; `StubEncoder` asked-count test pins one batch call per 64 texts; existing view precedence/threshold tests pass unchanged | 2 files / ~150-250 LOC |
| T3 | [T3 - Persisted embedding cache sidecar](./02_T3_embedding-cache.md) | T2 | new `core/src/technical/classifier_cache.rs`, `core/src/technical/category_classifier.rs`, `core/src/protocol/analysis_work.rs`, `doc/architecture/data-files.md`, `doc/architecture/architecture.md` | `cargo test --workspace` green; second `Classifier::load` on the same dir performs ZERO `StubEncoder` calls; docs updated | 5 files / ~300-450 LOC |
| T4 | [T4 - Idle window survives a running command](./02_T4_idle-window.md) | - | `core/src/technical/transport.rs`, `doc/architecture/core-protocol.md`, `core/tests/transport_lifecycle.rs`, plus the analysis-plugin test fixture | `cargo test --workspace` green; new daemon test: `core.idle_timeout = 2` + 5 s sleeping analysis plugin ⇒ result delivered, daemon exits ~2 s after completion | 3 files + fixture / ~100-200 LOC + tests |
| T5 | [T5 - AGENTS.md gains the serial-gate rule for cargo test](./02_T5_agents-md-serial-gate.md) | - (post-run persistence follow-up, user-accepted at the I2/I3 reflection) | `AGENTS.md` | `cargo test --workspace` green; the accepted serial-gate bullet present in AGENTS.md Formatting section | 1 file / ~3 lines |

## Findings log (planning)
- [scout S1] issue #20 is GitHub-only; perf figures 32 min / ~1.7 s/text / 1,068 tx from `.agents/plans/2026-12-15_gui-missing-categories/03_impl.md:94`.
- [scout S2] no score cache exists anywhere; classifier loaded once per process via `OnceLock` (`analysis_work.rs:245,314-423`); tree re-embedded per process, never invalidated (`category_classifier.rs:104-127`).
- [scout S3] tokenizers 1.0.0 batch encode (`Inputs::Batch`, `wait()`, rayon); candle `BertModel::forward` native batch dim, rank-2 mask OK; no batch API in repo.
- [scout S4] `fs_atomic` single-owner atomicity; `state/markers.csv` corrupt-is-empty precedent; no tree hash exists anywhere.
- [scout S5] config registry (`classifier.model/threshold`, default 0.4 `(0,1]`); idle default 900 @ `transport.rs:234`; no CI/clippy gate.
- [scout S6] doctrine quotes: `architecture.md:335-339,343,224,255,311,36`; `data-files.md:167-172,174-178,180-187,189-196`; client read timeout = idle remainder, `last_command` refreshed only on command read (`transport.rs:393-416,491`); progress/log events exist but do not re-arm the client deadline; old plan decision "no analysis cache other than report/" at `2026-11-27_phase-5/01_plan.md:1612`.
- [scout S7] `read_view_with` loop verbatim (`view.rs:178-221`); all trait implementors; `score_batch` with default body stays object-safe; `analyse_by_name` feeds consumers only `&[Entry]` — scoring restructure inside `read_view_with` is invisible downstream; ignored bench test full text; no candle threading knobs.
- [scout S8] model sha256 pins all MATCH on the test store; no CI config at all (README gate only); host 12 cores / 46 GiB; worktree clean on `main`; test store has 6 tx (the 1,068-tx store is not on this machine as far as scouts found).
- [scout S6/S3] UNVERIFIED: real batch speedup unmeasured (this plan replaces "measure first" with the ignored bench in T1/T2 shipping with the code); exact client `last_command` refresh site (`transport.rs:491`) not read verbatim.

## Decision log (planning)
| # | decision | rationale | decider | status |
|---|----------|-----------|---------|--------|
| 1 | Persist **sentence embeddings** (variant A), keyed by text + model identity — not final classification results (variant B). | Embeddings are the expensive artifact; dot-products + threshold stay live and cheap; threshold/tree edits cost zero re-encode; ~5 MB for 1,068 tx is acceptable; B would re-encode 32 min on every tuning tweak. User chose A. | user | NEEDS_USER resolved |
| 2 | Amend the "never stored" doctrine to allow a regenerable embedding cache in `state/`. | Cache is machine state like `models/`/`report/`; classification remains derived-as-fact; user approved the architecture.md wording change (AGENTS.md requires asking). | user | NEEDS_USER resolved |
| 3 | Cache file lives at `state/classifier-cache.csv`. | `state/` is the documented "machine state, not user data" home (`markers.csv` precedent); no XDG fallback exists (data-files.md:197-199). | agent | JUSTIFIED |
| 4 | Invalidation = model-identity stamp (`sha256(model_id;file-digests)`, first 20 hex) in a `# identity:` header comment; mismatch ⇒ treat cache empty and rewrite. | Any model swap invalidates wholesale; nothing else does (by variant A); mirrors markers' corrupt-is-empty tolerance. | agent | JUSTIFIED |
| 5 | Unparseable cache lines are skipped, never fatal; missing file = empty cache. | Markers precedent (`data-files.md:172`); a cache never corrupts facts. | agent | JUSTIFIED |
| 6 | Batch chunk = 64 texts (`SCORE_BATCH_CHUNK`), fixed constant. | BERT-small at batch 64 is ~13 MB per 128-token row, well inside 46 GiB; bench prints throughput for later tuning; no knob invented. | agent | JUSTIFIED |
| 7 | Batch encoding replicates the single-text semantics exactly: tokenize without tk-padding, manual truncate to `MAX_TOKENS`, manual right-pad ids/type-ids/mask (pad id 0, type 0, mask 0). | tk truncation strategies could drop special tokens differently from the pinned manual truncate (`sentence_encoder.rs:152-155`); manual path guarantees single==batch shape. | agent | JUSTIFIED |
| 8 | Idle fix option (c): the shared idle window re-arms at command start AND at command completion (a running command is not idle time); client read deadline follows the same rule. | User chose (c); without completion re-arming, a 30-min command would still die at 900 s; protocol text updated in T4. | user+agent | NEEDS_USER resolved |
| 9 | Add defaulted `score_batch`/`encode_batch`/`persist_cache` methods to the traits instead of new traits/types. | Both traits object-safe today; defaulted methods keep `Arc<dyn CategoryScorer>` slot and stubs compiling untouched. | agent | JUSTIFIED |
| 10 | Cache save = full atomic rewrite after each classifier-using command, only when misses occurred. | Whole-file rewrite keeps the sidecar a simple regenerable table (no incremental append complexity); `fs_atomic` single-owner rule. | agent | JUSTIFIED |
| 11 | Tree identity is NOT part of any cache key; tree edits just re-dot the cached embeddings. | Consequence of variant A; no tree hash must be invented (scout S4 confirms none exists). | agent | JUSTIFIED |
| 12 | No prototypes, no review barriers. | User explicitly answered "none"; work is well-specified, gated by `cargo test --workspace` per task. | user | NEEDS_USER resolved |
| 13 | No skill harvesting task. | One-off performance work; no repeatable pattern beyond the normal plan protocol. | agent | JUSTIFIED |
| 14 | T4 keeps liveness detection: while a command is in flight the client read blocks without a timeout; between commands the idle-remainder rule stays. TCP close (dead daemon) still yields `TextRead::Done`. | Any finite in-flight deadline reintroduces the bug for commands longer than the window; daemon exit/shutdown closes the socket, so the client still unblocks. Risk (hang on wedged-but-alive daemon) recorded in Risks. | agent | JUSTIFIED |
| 15 | Text cache key = first 20 lowercase hex of sha256 of the trimmed scoring text. | Same hash family as `id::sha256_hex`; 80 bits is collision-safe at store scale; dedups `#N` occurrences and cross-id identical texts. | agent | JUSTIFIED |
| 16 | Batched vs single embeddings may differ at ulp level (batched matmul); pinned by an ignored cosine-similarity ≥ 0.9999 test, not by exact equality. | Float non-associativity in candle batched matmul; scores move <1e-6, far from the 0.4 gate. | agent | JUSTIFIED |

## Coverage check
| requirement / user goal | task(s) | how verified |
|-------------------------|---------|--------------|
| persist sentence embeddings keyed by identity, invalidate on model change | T3 | unit tests (identity mismatch ⇒ empty; second load zero encoder calls) |
| threshold / tree edits don't re-encode | T3 | tests: threshold- and tree-changed re-scores with zero `StubEncoder` calls |
| batch encoding instead of one-at-a-time | T1, T2 | unit tests + asked-count batch tests + ignored real-model throughput/equivalence tests |
| rule/override hits already bypass the model (issue note) | none needed | existing precedence test `view.rs:773-804` passes unchanged in T2 |
| idle timeout shorter than first pass (issue note) | T4 | daemon test: sleeping plugin analysis outlives a 2 s idle window |
| docs/protocol kept up to date (AGENTS.md) | T1-T4 | each task's acceptance criteria name the doc lines |

## Risks / UNVERIFIED
- Real-world speedup of batched encoding is UNVERIFIED (scout S3); the T1/T2 ignored benches print batched-vs-single throughput on any machine with the pinned model; if batching turned out to be only ~1.2x on 12 cores, the plan still pays off via T3 (the cache), so no task ordering changes.
- T4's in-flight blocking read (decision 14) means a wedged-but-alive daemon can hang an interface forever; previously the idle timeout would have killed the session. Mitigated only by TCP-close detection (dead daemon) — the T4 tests pin the alive-daemon cases.
- The 1,068-transaction store is not present on this machine (scout S8); end-to-end 32-min→seconds timing claims cannot be re-measured here; the ignored benches extrapolate (~1.7 s/text single).
- T4's exact client `last_command` refresh site (`transport.rs:491`) is UNVERIFIED verbatim; the brief instructs reading it first.
- T4's analysis-plugin test fixture wiring location is UNVERIFIED; the brief instructs locating the `plugin_contract` mechanism first.

## Prerequisites
- The ignored real-model tests need the pinned model files; they auto-fetch through `model_store::ensure_model` (network) or reuse the warm cache dir created by the test itself; nothing else to set up.

## Handoff
Status: ready
Next: ./03_impl.md
