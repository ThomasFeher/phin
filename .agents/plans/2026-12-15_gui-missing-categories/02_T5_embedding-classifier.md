---
type: plan-task
title: Embedding decision model (candle) + classifier layer in the read view
id: T5
---
Plan: [02_plan.md](./02_plan.md)
# T5 - Embedding classifier + view layer

**Depends on:** T2 (starter tree for targets), T4 (on-disk model files), T3 (threshold/model config)
**Provisional until:** -
**Size:** ~450 production LOC + ~250 test LOC, 5 files; the ML glue lives in exactly two new modules so a runtime swap (D26 fallback) touches only them.
**Why:** D16/D18/D30 — the "decision model" core: multilingual sentence embeddings score each rule-unmatched transaction against every category name; ≥ threshold ⇒ category, below ⇒ stays `unknown` (= the model's "none" option).
**Current state (verified):**
- `view::read_view:152` (view.rs) classifies via `domain/classify.rs:87` (override last-wins, rule last-wins, else `Unknown`); `view::Entry { transaction, category } :53-57`; merge order documented at view.rs:143-151.
- `Transaction` fields: id;date;amount;currency;description;counterparty;source (domain/transaction.rs:42-65). `category::Tree` free functions `roots:218`/`children:224` (core/src/domain/category.rs); tree walk needed for category name paths — build `(path, name)` pairs from roots+children recursively.
- `AnalysisWork` construction `analysis_work.rs:220` (`new(data_dir)`), `analyse_by_name:358` calls `view::read_view(dir)` + `category_tree_at(data_dir)`; wired `main.rs:357-364` (daemon) / `:463-466` (pipe).
- candle/tokenizers versions UNVERIFIED: `cargo add candle-core candle-nlp tokenizers` (current majors); verify against the crate's own `bert`/embeddings example at implementation time. D26 fallback: `tract-onnx` running the same model's ONNX variant — keep all candle calls inside `sentence_encoder.rs` so the swap is single-file.
**Already done / do not redo:** rule/override derivation (untouched); model download (T4); do NOT store model results into rules/overrides (R004 is correction-driven only); `learn.rs` untouched.
**Planning facts corrected during implementation (C2/C3, see 03_impl.md):** (C2) `candle-nlp` does not exist on crates.io — the plan's `cargo add candle-core candle-nlp tokenizers` is impossible; implemented with `candle-core 0.11.1` + `candle-transformers 0.11.1` (models::bert, per candle's own BERT example) + `candle-nn 0.11.1` (VarBuilder) + `tokenizers 1.0.0`; D26 single-file isolation intent intact. (C3) the pinned model's config.json declares `model_type: "bert"`, `type_vocab_size: 2`, absolute positions — a BERT encoder behind the XLM-R tokenizer; forward passes ALL-ZERO token_type_ids exactly as the HF runtime does (verified working via ignored test: 8.9 s load+embed of 14-node tree, 394–548 ms/text debug build, sensible top matches). The brief's "xlm-roberta forward, no token type ids" wording is superseded by this verified fact.
**Files:**
- Create: `core/src/technical/sentence_encoder.rs`, `core/src/technical/category_classifier.rs`
- Modify: `core/Cargo.toml`, `core/src/technical/mod.rs`, `core/src/technical/view.rs`, `core/src/protocol/analysis_work.rs`
- Read first: `view.rs:104-192`, `domain/classify.rs:56-113`, `analysis_work.rs:196-233,358-389`, `domain/category.rs:64-277`.

**Interfaces:**
- Produces:
  - `sentence_encoder.rs`: `pub struct SentenceEncoder` — loads `model.safetensors`, `config.json`, `tokenizer.json` from a directory; `pub fn load(dir: &Path) -> Result<Self, String>`; `pub fn encode(&self, text: &str) -> Result<Vec<f32>, String>` (mean-pool over attention mask, L2-normalize). XLM-RoBERTa architecture via the candle NLP BERT implementation.
  - `category_classifier.rs`:
    - `pub trait CategoryScorer: Send + Sync { fn score(&self, text: &str) -> Option<(String, f64)>; }` — best candidate + cosine in `[0,1]`-ish range.
    - `pub struct Classifier { ... }` implements `CategoryScorer`; `pub fn load(data_dir: &Path, model_id: &str, tree: &category::Tree, ) -> Result<Classifier, String>` (encoder from `model_store::model_dir`, embeddings for EVERY tree node: text = colon-path segments joined by single space, e.g. `food:supermarket` → `"food supermarket"`; roots also scored with their own name).
    - `pub fn enabled(config: &ClassifierConfig) -> Option<String>` helper (model id or None, D17).
  - `view.rs`: `pub fn read_view_with(dir: &Path, classifier: Option<&dyn CategoryScorer>, threshold: f64) -> View`; `read_view(dir)` stays `read_view_with(dir, None, 0.0)`-equivalent (exact today-behavior).
  - `analysis_work.rs`: `AnalysisWork` gains cached classifier: `classifier_cell: std::sync::OnceLock<Option<std::sync::Arc<dyn CategoryScorer>>>`-style (load-once, poisoned ⇒ None ⇒ warn per attempt at most once per session).
- Consumes: `model_store::local_path/model_dir` (T4), `classifier_or_default` (T3), `category_tree_at` (unchanged).

**Implementation brief:**
1. `SentenceEncoder`: tokenizer from `tokenizer.json` (`tokenizers` crate, `encode(text, false)`); model forward per candle's current BERT example for `model_type = "xlm-roberta"` (no token type ids); mean-pool hidden state over the attention mask; L2 normalize; truncate input tokens at 128 (XLM-R max is larger; keep constant `MAX_TOKENS: usize = 128`). CPU device only (no CUDA feature).
2. `Classifier::load`: for each tree node build path strings; encode each ONCE at load; store `Vec<(String path, Vec<f32>)>`. `score(text)`: encode text, dot-product over category embeddings, return best `(path, score)`; empty tree ⇒ `None`.
3. `read_view_with`: for each entry, `classify(...)` first; if `Classification::Unknown` and `Some(scorer)`: `scorer.score(&format!("{} {}", tx.description, tx.counterparty).trim())` ⇒ `Some((path, score))` with `score >= threshold` ⇒ `Category(path)`; else stays `Unknown`. `View`/`Entry` shape UNCHANGED (source tracking not needed: prompt flow in T6 keys off the resulting `unknown` entries).
4. `AnalysisWork`: constructor reads `classifier_or_default(&data_dir)`; in `analyse_by_name` (and the later commands of T6) call `classifier_for()` (OnceLock): id ⇒ `Classifier::load(...)` with the tree from `category_tree_at`; load error ⇒ WARN log line via the existing `store_warnings` channel ("classifier model could not be loaded: {…} — classification stays rules-only") and None for the session. Threshold comes from config (default 0.4).
5. `read_view(dir)` callers unaffected (rules-only). analyze output difference is only visible when a model is configured.
**Pinned decisions:** D30 (precedence, never-stored), D17/D18, D26 (candle pinned; fallback = replace `sentence_encoder.rs` only).
**Edge cases / failure modes:** tokenizer OOV/empty text ⇒ score None (no panic); model dir missing ⇒ warn+None (no download attempt in this task); model present but registry id differs from cache ⇒ `Classifier::load` reads whatever id was configured — files already guaranteed by T4; candle arithmetic NaN ⇒ treat score 0.0; very long descriptions truncated at 128 tokens; rules that classify a transaction ⇒ model NEVER runs for it (test).
**Tests / acceptance criteria:**
- stub `CategoryScorer` (fixed table lookup) in view tests:
  - `model_classifies_only_rule_unmatched_rows` — rule matches win; stub text maps to path ⇒ `Category`; unmatched+stub-miss ⇒ `Unknown`.
  - `score_below_threshold_stays_unknown` — stub score 0.39 with threshold 0.4 ⇒ `Unknown`; 0.41 ⇒ `Category`.
  - `read_view_without_scorer_is_rules_only` — byte-identical to today (existing view tests must stay green).
- `classifier_load_scores_every_tree_node` unit test via stub encoder seam (encoder behind trait `Encoder { encode(&str)->Vec<f32> }` for tests; real `Classifier` constructor takes `Arc<dyn EncoderLike>`-style seam so no real model in unit tests).
- `#[ignore] measures_multilingual_model_on_fixture_text`: loads the real model from `models/` (requires T4 ignored test ran), embeds ~20 German + English bank-description strings, prints per-text latency and top match; documented run command `cargo test --workspace -- --ignored`.
**Success check:** `cargo test --workspace` green (ignored ML test not in gate); `cargo fmt --all -- --check` clean; `cargo tree -p core` shows candle/tokenizers CPU-only.
**Review focus:** model only consulted for `Unknown` rows; threshold comparison is `>=`; nothing persisted; candle calls isolated to `sentence_encoder.rs`; no network/feature-gated CUDA; view signature changes don't break plugin `analyse` payload (categories list `categories_of:928` still serializes the TREE, not model results — plugin-protocol.md untouched).
**Out of scope:** new commands (T6), UI (T7-T10), rules/overrides writes.
**References:** `view.rs:104-192`; `classify.rs:56-113`; `analysis_work.rs:196-389`; T4 interfaces; D26 fallback note.
