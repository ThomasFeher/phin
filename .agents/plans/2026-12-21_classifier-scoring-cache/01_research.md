---
type: research
title: Classifier scoring cache + batched encoding (issue #20) — research
---
Task: [00_task.md](./00_task.md)

# Research

## Questions asked
- S1: Locate and fetch the full content of "Gitlab issue #20" (host, project, title, body, comments) -> answered
- S2: Category-classifier scoring flow: how a scoring pass is driven, session lifecycle, rule/override bypass, threshold source, category tree representation, existing caches -> answered
- S3: Sentence encoding: encoder API, one-text-at-a-time details, model identity/digests, candle/tokenizers batch capability, encoder call sites -> answered
- S4: Store persistence: sidecar files, transaction-id stability, data-files.md conventions, locking, existing cache/derived files -> answered
- S5: Protocol/config/timeouts/tests: analyze command shape, idle timeout semantics, config key registry, tree/threshold identity for a cache key, existing tests, build/test commands -> answered

## Findings

### [scout S1] Issue identity and content
- Host/project for issue #20: **`github.com`, project `ThomasFeher/phin`** — the issue exists ONLY on GitHub; there is no GitLab mirror.
  - `git remote -v` / `git config --get-regexp remote`: only `origin git@github.com:ThomasFeher/phin.git` (fetch+push); no gitlab remote, no `url.<...>.insteadOf` rewrites.
  - `glab` CLI: not installed; `gh` IS installed and authenticated to github.com as `ThomasFeher`.
  - GitLab API probes: `https://gitlab.com/api/v4/projects/ThomasFeher%2Fphin` → 404 Project Not Found; GitLab user `ThomasFeher` (id 439401) has 0 public projects matching "phin".
  - `grep -rIin gitlab` over the worktree: no matches.
  - Verdict: "Gitlab issue #20" = GitHub issue #20 (user mis-remembers the host).
- Issue #20: <https://github.com/ThomasFeher/phin/issues/20> · state OPEN · author `ThomasFeher` · created/updated `2026-12-21T13:07:43Z` · GitHub project status "Backlog" · labels: `enhancement` · comments: none.
- Title: `Classifier scoring cache + batched encoding (first analyze pass took 32 min over 1068 real transactions)`.
- Body: quoted verbatim in [00_task.md](./00_task.md).
- Terrain touched by the issue (issue's own claims): `core/src/technical/category_classifier.rs`, `core/src/technical/sentence_encoder.rs`, `core/src/technical/model_registry.rs`, `core/src/technical/store_sidefiles.rs`, `core/src/technical/store_transactions.rs`, `core/src/protocol/analysis_work.rs`, `cli/src/session.rs:109,142,157,1207` (idle timeout), `doc/architecture/core-protocol.md:16,24`; referenced plan `.agents/plans/2026-12-15_gui-missing-categories/`; commit `76d53f4`, merge `ab04410` closes #16.
- Issue performance facts (from the referenced plan, `03_impl.md:94`): 32 min wall, ~1.7 s/text, ~4.4 cores, 1068 tx; the test store needed `core.idle_timeout` raised to 7200.

### [scout S2] Classifier scoring flow
- `core/src/technical/category_classifier.rs` (701 L) — the model scoring layer: `Classifier` = encoder + one embedding per tree node.
- `core/src/technical/sentence_encoder.rs` (291 L) — the ONLY candle call site; BERT forward, mean-pool, L2-normalize; CPU-only, `MAX_TOKENS=128` (`sentence_encoder.rs:38`).
- `core/src/technical/view.rs` — merge-on-read view; the per-transaction scoring loop and the threshold gate live here.
- `core/src/protocol/analysis_work.rs` (3519 L) — `analyze`/`report`/`list-unclassified`/`list-categories` handlers; session-lifetime classifier slot.
- `core/src/technical/analyse_categories.rs` (1190 L) — tree read from disk + the categories table builder.
- `core/src/domain/category.rs` — the `Tree` data structure + CSV build/validate. `struct category::Tree { names, parent, children }` @ domain/category.rs:64-68; `from_csv` :169; `validate` :241; `is_valid` :271 — plain in-memory, NOT Clone-annotated.
- `core/src/domain/classify.rs` — override > rule precedence (model runs after, in view); `classify(&transaction, &rules, &overrides) -> Classification` @ :87-103 — override (last match) beats rule (last match); model NOT involved.
- `core/src/technical/transport_cfg.rs` — `classifier.model` / `classifier.threshold` config keys.
- `core/src/technical/model_registry.rs` (147 L) — hash-pinned built-in model registry (sha256 per file). `DEFAULT_MODEL_ID = "sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2"` @ :20 (also cited as :19 by S3); `ModelFileSpec{name,url,sha256}` :36-43; `lookup(id)`.
- `core/src/technical/model_store.rs` (812 L) — on-disk model cache `models/<id>`, ensure/fetch/verify; `model_dir(data_dir,id)` = `models/<id>` @ :89ff; `ensure_model` :151 / `ensure_model_with` :161 — sha256-verified atomic download; corrupt cache re-fetched, `.bak` kept.
- `core/src/main.rs` — daemon/pipe process; `main.rs:404` daemon: ONE `AnalysisWork::new` before `serve_daemon` (shared across connections); `main.rs:575` pipe mode: `AnnotationWork::new(pipe_dir, AnalysisWork::new(pipe_dir))`; `transport::serve_daemon(listener,data_dir,idle_seconds,work,session,store)` @ transport.rs:215.

Key symbols:
- `trait CategoryScorer { fn score(&self, text:&str) -> Option<(String,f64)> }` @ category_classifier.rs:47-52
- `trait EncoderLike { fn encode_text(&self,&str)->Result<Vec<f32>,String> }` @ :60-63; impl for SentenceEncoder :65-69
- `struct Classifier { encoder: Arc<dyn EncoderLike>, embeddings: Vec<(String,Vec<f32>)> }` @ :74-79
- `Classifier::load(data_dir,&str model_id,&category::Tree) -> Result<Classifier,String>` @ :88-95 — `SentenceEncoder::load(models/<id>)` + embed tree
- `Classifier::with_encoder(Arc<dyn EncoderLike>, &Tree)` @ :104-127 — encodes EVERY tree node ONCE at load (text = `":"`-path joined by spaces, e.g. `"food supermarket"`)
- `impl CategoryScorer::score` @ :129-166 — encodes the ONE query text (one candle forward), then linear dot-product scan over all node embeddings; NaN→0.0; ties keep first walk order
- `every_path(tree) -> Vec<String>` @ :186-208 — DFS walk order (roots file order, parent before children)
- `enabled(&ClassifierConfig) -> Option<String>` @ :171-173 — `config.model.to_owned()`; `None` ⇒ classifier off
- `view::read_view(dir)` @ view.rs:159 = `read_view_with(dir, None, 0.0)`
- `view::read_view_with(dir, Option<&dyn CategoryScorer>, threshold: f64) -> View` @ view.rs:178-182 — per-transaction loop :196-221; gate at :209 `if score >= threshold`; scoring text = `format!("{} {}", row.description, row.counterparty)` then `.trim()` (:205-206)
- `AnalysisWork` struct @ analysis_work.rs:211-259: `classifier_config: ClassifierConfig` (:232), `classifier_issues` (:237), `classifier_cell: OnceLock<ClassifierSlot>` (:245), `classifier_warn_cell: OnceLock<()>` (:249), `classifier_fetch_test` seam (:255)
- `struct ClassifierSlot { scorer: Option<Arc<dyn CategoryScorer>>, warning: Option<String>, progress: Vec<String> }` @ :267-277
- `AnalysisWork::new(data_dir)` @ :280-305 — reads classifier keys ONCE via `transport_cfg::classifier_or_default(&data_dir)`
- `AnalysisWork::classifier_for(&self,&Tree) -> (Option<&dyn CategoryScorer>, Option<String>)` @ :314-423 — `classifier_cell.get_or_init`: ensure_model download → `Classifier::load(&data_dir,&id,tree)` → cached for whole process; never refetches/reloads
- `do_command` dispatch @ :430-455: `Command::Analyze(name,year) -> run_analyze` (:437); `run_analyze` @ :606-665; `analyse_by_name` @ :560-599 — `category_tree_at` (:564) → `classifier_for(&tree)` (:565) → `view::read_view_with(&data_dir, classifier, self.classifier_config.threshold)` (:566-567) → `built_in_table` (:587)
- `run_list_unclassified` @ :857ff: same tree→classifier→view triple at :866-868; `build_report(year)` @ :995ff: same triple at :997-999
- `category_tree_at(data_dir) -> (Tree, Vec<String>)` @ analyse_categories.rs:116-135 — reads `categories.csv` fresh per command, no cache; `STARTER_CATEGORIES` :79; `ensure_categories_csv` :166
- `transport_cfg::THRESHOLD_KEY = "classifier.threshold"` @ :179; `DEFAULT_THRESHOLD: f64 = 0.4` @ :187; `struct ClassifierConfig { model: Option<String>, threshold: f64 }` @ :594-601; `classifier_or_default(data_dir)` @ ~:603ff

Conventions & constraints (S2):
- Scoring pass is PER TRANSACTION (per row), inside the view read: `read_view_with` loop iterates all transactions; only rows still `Classification::Unknown` after override+rule reach the scorer (view.rs:199-213). Model never runs for rule/override-classified rows.
- Every scoring call encodes ONE text (transaction) via candle, then scans all node embeddings — no text-level dedup, no memoization.
- Result is DERIVED ON EVERY READ, NEVER STORED (category_classifier.rs module doc:14-16; view doc:168-172). R003/R004: classifier writes nothing.
- Gate: `score >= threshold` at view.rs:209; below ⇒ stays `Unknown` ("unknown IS the model's none option").
- Threshold source: `self.classifier_config.threshold`, read once at `AnalysisWork::new` from `phin.toml` (`classifier.model`, `classifier.threshold`, float in `(0,1]`, default `0.4`, D18). Malformed key ⇒ typed complaint + default, warned once per session (analysis_work.rs:283-290, 411-418).
- Model load: lazily at FIRST classifier-using command, `OnceLock` per process (T11/C7, analysis_work.rs:239-245, 307-330). Load failure ⇒ warn once ⇒ rules-only for whole session; never refetches ("no per-analyze 470 MB re-read").
- Tree embeddings encoded ONCE per `Classifier::load` (category_classifier.rs:104-127); the tree in effect at first load is embedded — later `categories.csv` edits do NOT re-embed (slot holds scorer for process lifetime).
- Category tree on disk: plain `categories.csv` (`# columns: parent;name`), directly user-editable (data-files.md:53-54). NO id/hash/version stamping of the tree (grep found none).
- Model cache IS content-addressed: sha256-pinned registry files under `models/<registry-id>` (model_registry.rs header; data-files.md:178) — cache is for weights only, not scores.
- Scoring state (embeddings + encoder) is in-memory per process only; nothing persisted; transaction/annotation/override CSVs re-read on every `read_view_with` (view.rs:183-194).
- Test conventions: per-module `test-scratch-<module>/p<pid>` scratch dirs; stub-encoder seam (`EncoderLike`, `StubEncoder`; `StubScorer` in view.rs:762) — no candle in unit tests; real-model test ignored: `measures_multilingual_model_on_fixture_text` (category_classifier.rs:641-700, `cargo test --workspace -- --ignored`).

Already done / do not redo (S2):
- Existing caches on this path (exhaustive grep): (1) `OnceLock<ClassifierSlot>` — model + tree embeddings loaded once per process (analysis_work.rs:245, 323); (2) `OnceLock<()>` warn-once token (analysis_work.rs:249); (3) on-disk model WEIGHTS cache `models/<id>` with sha256 verification (model_store.rs).
- NO cache exists for per-transaction/per-text scores — `Classifier::score` re-encodes the same text on every view read.
- Tree re-read from disk per command via `category_tree_at` — no tree cache. Config keys read once at `AnalysisWork::new` (not per command).
- Threshold `0.4` default already pinned (transport_cfg.rs:187); `>=` semantics pinned by tests view.rs:807-841.
- Model files/URLs: `https://huggingface.co/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2/resolve/main/{config.json,tokenizer.json,model.safetensors}` — pinned in model_registry.rs.

### [scout S3] Sentence encoding and batching capability
Map:
- `core/src/technical/sentence_encoder.rs` — the ONLY candle/tokenizer call site in core; tokenize → BERT forward → mean-pool → L2
- `core/src/technical/category_classifier.rs` — encoder seam (`EncoderLike`), tree-embedding loop, per-text scoring
- `core/src/technical/model_registry.rs` — hash-pinned model identity (id + 3 sha256 digests)
- `core/src/technical/model_store.rs` — cache dir layout, sha256 verify, atomic download
- `core/src/technical/view.rs` — the per-row scoring call site (text construction + threshold gate)

1) SentenceEncoder public API:
- `pub const MAX_TOKENS: usize = 128;` — sentence_encoder.rs:38 (model's own max is 512; 128 is pinned as working budget; test `the_truncation_limit_is_the_pinned_one_hundred_twenty_eight` at :299)
- `pub struct SentenceEncoder { tokenizer: Tokenizer, model: BertModel, device: Device }` — :48-52; all fields private
- `pub fn load(dir: &Path) -> Result<Self, String>` — :67; reads `tokenizer.json` (:68), `config.json` as `BertConfig` (:80-95), `model.safetensors` (:101); `let device = Device::Cpu;` — :99 (CPU-only, comment :18-21; candle-core `default = []`, no cuda/metal feature enabled anywhere: core/Cargo.toml:19-22); `VarBuilder::from_tensors(weights, BERT_DTYPE, &device)` — :107 (BERT_DTYPE = `DType::F32`, candle-transformers-0.11.1/src/models/bert.rs:15)
- `pub fn encode(&self, text: &str) -> Result<Vec<f32>, String>` — :132 (single text, `&self`, no mut)
  - tokenize: `EncodeOptions::default()` :136; `self.tokenizer.encode(text, &options)` :137 → takes only the first `(index, Result<Encoding>)` :138-150; `add_special_tokens: true`, `padding/truncation = Override::InheritConfig` (tk-encode encode_options.rs:5-25)
  - truncation is MANUAL, post-hoc: `if ids.len() > MAX_TOKENS { ids.truncate(MAX_TOKENS) }` :152-155; empty-ids error :156-158
  - mask: from `encoding.attention_mask()` (`Option<&[u8]>`), all-ones fallback, length-synchronized :160-174
  - tensor shapes: `input_ids` = `(1, ids.len())` :175-183; `token_type_ids` = `Tensor::zeros((1usize, ids.len()), DType::U32)` :189; `attention_mask` = `(1, ids.len())` :197-205 — i.e. batch dim hard-coded to 1
  - forward: `self.model.forward(&input_ids, &token_type_ids, Some(&attention_mask))` :206-210 → output `(1, seq, 384)`
  - read-out: `sequence.i(0).and_then(|first| first.to_vec2::<f32>())` :220 — row 0 only
  - pooling: sum over mask-present rows in f64 :228-262, divide by `count` :263-267; ragged check :249-255
  - L2 norm: `norm = sqrt(Σ (sums[i]/count)²)`, `if norm != 0.0 && !norm.is_nan()` → divide in place :269-287; zero/NaN vector returned as-is
  - returns `Vec<f32>` of length = config `hidden_size` = 384
- Private file-name consts: `CONFIG_FILE/TOKENIZER_FILE/MODEL_FILE` :41-43 (same names as registry)

2) Model identity / cache:
- `pub const DEFAULT_MODEL_ID: &str = "sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2"` — model_registry.rs:19
- `pub struct ModelFileSpec { name, url, sha256 }` — :35-42; `pub struct ModelSpec { id, files }` — :48-55
- `DEFAULT_MODEL_FILES: [ModelFileSpec; 3]` — :58-78; sha256 pins: config.json :65 `6300193c…76e4e`, tokenizer.json :70 `2c3387be…076b8`, model.safetensors :75 `eaa086f0…5917b` (only per-file digests exist; no model/repo revision/commit hash beyond `resolve/main` URLs)
- `pub const MODELS: &[ModelSpec]` — :82 (exactly 1 entry); `pub fn lookup(id) -> Option<&'static ModelSpec>` — :90
- Cache layout: `pub fn model_dir(data_dir, id) = data_dir/models/<id verbatim, '/' nests>` — model_store.rs:92; `local_path` :97; `sha256_hex(path)` :103
- `pub fn ensure_model` :153 / `ensure_model_with` :182: skip-if-digest-matches :192-200, streaming hash :210-238, mismatch keeps old bytes :240-248, atomic write :251 (`fs_atomic::write_atomic_bytes`, `.bak` of replaced bytes)
- Real on-disk copy: `/home/tom/phin-teststore/models/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2/` (config.json 645 B, tokenizer.json 9,081,518 B, model.safetensors 470,641,600 B)
- Pinned config values (`hidden_size: 384`, `max_position_embeddings: 512`, `num_hidden_layers: 12`, `num_attention_heads: 12`, `vocab_size: 250037`, `type_vocab_size: 2`, `model_type: "bert"`, `pad_token_id: 0`) — from that cached config.json
- Docs: data-files.md:174-178 (`models/` section); architecture.md:224,343

3) candle / tokenizers versions and batch-API facts:
- core/Cargo.toml:19-22: `candle-core = "0.11.1"`, `candle-transformers = "0.11.1"`, `tokenizers = "1.0.0"`, `candle-nn = "0.11.1"`; Cargo.lock pins candle-core/nn/transformers 0.11.1 (Cargo.lock:759,786,802), tokenizers 1.0.0 (:5576); `tokenizers 0.23.2` also in lock (:5542) as a candle-transitive dep — core compiles against 1.0.0
- Only encode call site in repo: sentence_encoder.rs:137 (`self.tokenizer.encode(text, &options)`); no other tokenizer/encode usage (grep over core/cli/tui/gui/plugins/tests)
- tokenizers 1.0.0 IS batch-capable: `pub fn encode(&self, inputs: impl Into<Inputs>, options: &EncodeOptions) -> EncodeHandle` — tk-encode-0.1.0/src/tokenizer/pipeline/mod.rs:694; `Inputs::Single`/`Inputs::Batch` :350; `From<&str>:383`, `From<String>:377`, `From<Vec<String>>:395`, `From<&[&str]>:401`, `From<Vec<&str>>:407`, pair forms :413-437
- `EncodeHandle`: `impl IntoIterator Item = (usize, Result<Encoding>)` — mod.rs:573-580 (matches current destructuring); `pub fn wait(self) -> Result<Vec<Encoding>>` — mod.rs:488 (input order, applies padding :496-498)
- Batch encoding is rayon-parallel by default: `parallelism = ["tk-serialize/parallelism"]` → `dep:rayon`; tokenizers-1.0.0 `default = ["parallelism", …]`; serial path `encode_serial` mod.rs:707-721
- Padding/truncation knobs: `EncodeOptions { add_special_tokens, encode_special_tokens, padding: Override<PaddingParams>, truncation: Override<TruncationParams> }` — encode_options.rs:5-15; builders `with_padding:51`, `without_padding:57`, `with_truncation:65`, `without_truncation:71`; `PaddingParams { strategy (default BatchLongest), direction, pad_to_multiple_of, pad_id, pad_type_id, pad_token }` — tk-encode src/utils/padding.rs:22-29; `pad_encodings` applied in `wait()` (mod.rs:497)
- candle BertModel batch-capable: `BertModel::forward(&self, input_ids:&Tensor, token_type_ids:&Tensor, attention_mask: Option<&Tensor>)` — candle-transformers-0.11.1/src/models/bert.rs:500-508; mask rank-2 → `unsqueeze(1).unsqueeze(1)` :520-525 (so a `(batch, seq)` mask works); `BertModel::load` :466; `DTYPE: F32` :15; no batch-size assumption in the forward (native batch dim)

4) Encoder call sites from the classifier:
- Seam trait: `pub trait EncoderLike: Send + Sync { fn encode_text(&self, text: &str) -> Result<Vec<f32>, String>; }` — category_classifier.rs:59-63; `impl EncoderLike for SentenceEncoder` → `SentenceEncoder::encode(self, text)` :65-68 (the single adapter to touch when adding a batched form)
- Constructor: `Classifier::load(data_dir, model_id, tree)` → `SentenceEncoder::load(&model_store::model_dir(data_dir, model_id))?` — :87-92
- Load-time tree embedding: `Classifier::with_encoder(Arc<dyn EncoderLike>, tree)` — :101; loop over `every_path(tree)` :105, text = colon path joined by `" "` :106, one `encoder.encode_text(&text)` per node :108; failure aborts whole load :109-113; store is `embeddings: Vec<(String, Vec<f32>)>` :76-78
- Score-time: `impl CategoryScorer for Classifier::score` — :127; one `self.encoder.encode_text(text)` :131; dot product over embeddings :138-144; NaN→0.0 :145-149; best `(path, cosine)` :150-163
- Upstream: `view::read_view_with(dir, Option<&dyn CategoryScorer>, threshold)` — view.rs:178-183; only `Classification::Unknown` rows scored :200-203; text = `format!("{} {}", row.description, row.counterparty)` then `.trim()` — view.rs:204-205; gate `score >= threshold` :207-210
- Session wiring: `AnalysisWork::classifier_for` — analysis_work.rs:314; `model_store::ensure_model` :347 (test seam `ensure_model_with` :348); `category_classifier::Classifier::load` :374; slot `Arc<dyn CategoryScorer>` :268, `get_or_init` (once per session) :321; consumers at :565, :866, :997
- `pub trait CategoryScorer: Send + Sync` — category_classifier.rs:47 (scorer shared across reads behind `Arc`)
- Stub encoder for tests: category_classifier.rs:409-419 (`impl EncoderLike for StubEncoder`, records asked texts)

Conventions & constraints (S3):
- Error type everywhere: plain `String` text, never panics (encoder, registry, store, classifier all return/collect text and warn-and-continue)
- Docs demand "the ONLY candle call site" (sentence_encoder.rs:1-21, category_classifier.rs:8-11): all candle/tokenizer types stay inside sentence_encoder.rs; classifier never sees a candle type
- Doc-comment style: `//!` module blocks + `///` on every item, issue/decision tags (D24/D26/D30/T5) — new API needs the same voice
- Tests: per-module inline `#[test]`, `p<pid>` scratch dirs, real-model runs are `#[ignore]` (category_classifier.rs:637 `measures_multilingual_model_on_fixture_text` prints per-text latency; model_store.rs `downloads_and_verifies_the_default_model`); gate = `cargo test --workspace`, real model via `cargo test --workspace -- --ignored`
- Threshold/tree/config identity for a cache key: `ClassifierConfig { model: Option<String>, threshold: f64 }`; category tree loaded from CSV (`category::from_csv`, starter set `analyse_categories::STARTER_CATEGORIES`)
- Nothing persisted by the classifier: score is derived per read (category_classifier.rs:16-22, architecture.md:224)

Already done / do not redo (S3):
- Encoding pipeline + L2 norm already single-text and `&self`-only; no batch API exists in repo (only call site sentence_encoder.rs:137)
- sha256-pinned registry + cache verification exists — a cache key can reuse `ModelFileSpec::sha256` triples (model_registry.rs:65,70,75) + `DEFAULT_MODEL_ID` (:19); no model commit/rev string exists

External sources (S3; verified locally offline):
- tokenizers 1.0.0 → tk-encode 0.1.0 batch encode/padding API: tk-encode-0.1.0/src/tokenizer/pipeline/mod.rs:350,377-437,488,573,694,707, pipeline/encode_options.rs:5-71, src/utils/padding.rs:22-34 (registry sources at /home/tom/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/) — UNVERIFIED online (no network fetch)
- candle-transformers 0.11.1 BERT forward/mask handling: src/models/bert.rs:15,466-530 (same registry path) — UNVERIFIED online
- Model dims from the cached pinned config.json (/home/tom/phin-teststore/models/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2/config.json) — matches registry sha256 model_registry.rs:65; NOT independently re-hash-verified in this run

### [scout S4] Store persistence and sidecar design
Map:
- `core/src/technical/store_sidefiles.rs` — reader/appender of `annotations.csv`, `overrides.csv`, `categories.csv`; pure text-in/text-out, NO I/O
- `core/src/technical/store_transactions.rs` — reader (`read`) + appender (`append`) of `transactions.csv`; pure, no I/O
- `core/src/technical/id.rs` — the content-hash id scheme (transaction ids, occurrence suffixes, sha256 helpers)
- `core/src/technical/fs_atomic.rs` — the ONLY owner of atomic writing (temp + rename + `.bak`), text and bytes
- `core/src/technical/csv.rs` — shared `;`-CSV codec (`parse_record`, `render_record`, `read_document`, `write_document`, `Line`)
- `core/src/technical/view.rs` — merge-on-read view of a store directory (`read_view`, `read_view_with`)
- `core/src/technical/state.rs` — `state/markers.csv` machine state (import markers)
- `core/src/technical/model_store.rs` — `models/<id>/` weight cache: the repo's only existing "cache" file family
- `core/src/technical/transport_cfg.rs` — data-dir constants, `state/core.lock` read/write/remove, `store_token` (store identity)
- `core/src/protocol/{import,refine,annotation,analysis}_work.rs` — the only code that WRITES store files (append helper + `fs_atomic::write_atomic`)

1) store_sidefiles.rs sidecars:
- Files handled: `annotations.csv`, `overrides.csv`, `categories.csv` — all plain text, `;`-separated CSV. No JSON, no binary, no parquet anywhere in the store-side modules (binary only via `fs_atomic::write_atomic_bytes`, used for model weights model_store.rs:241 and report pdf/ods analysis_work.rs)
- Columns: `ANNOTATION_COLUMN_COUNT = 6` (:37), `OVERRIDE_COLUMN_COUNT = 3` (:41), `CATEGORY_COLUMN_COUNT = 2` (:44)
- Public helpers: `read_annotations:121`, `read_overrides:181`, `append_annotation:242`, `replace_annotation:316`, `last_wins_annotations:368`, `append_override:425`, `Category` struct `:466` + ctor `category():476`, `read_categories:513`, `write_categories:553`, `append_category:567`; `store_transactions::read:94`, `append:203`
- Outcomes/errors: `ReadError` (:47, 1-BASED line number in every variant), `AppendOutcome:64`, `ReplaceOutcome:82`; `store_transactions::ReadError:56`, `AppendOutcome:170`
- Style rules (module doc :1-22): "text in, text out, NO I/O; `#` and blank lines are skipped; a corrupt line never aborts the read but becomes a typed `ReadError` carrying its 1-BASED line number; append leaves the existing bytes untouched and skips a record already known"
- Append pattern: rendered line appended after existing text, LF added first if missing (`append_rendered_line:289`; same shape `store_transactions.rs:228-236`). Existing text is always a byte-for-byte prefix
- Last-wins fold is a separate explicit helper: `last_wins_annotations:368`; `read_annotations` never dedupes (pinned by test `read_annotations_still_returns_duplicate_base_rows_unchanged_...`). `overrides.csv` last-wins by `.rev()` scan in `domain::classify::classify`
- Atomicity NOT in these modules: all writes go through `fs_atomic::write_atomic` at callers import_work.rs:376, refine_work.rs:654, annotation_work.rs:452, analyse_categories.rs:171, transport_cfg.rs:1223. fs_atomic facts: temp sibling `<path>.phiptmp` in SAME directory (:50), backup `<path>.bak` (one generation, :56), steps `write_temp:114` / `back_up:141` / `commit:159`, `write_atomic:174`, `write_atomic_bytes:214`, typed `WriteError:36`, `BackupOutcome:24`

2) Transaction id scheme — stability:
- Type: plain `String` — domain/transaction.rs:47 `pub id: String` ("Opaque short content hash … plus an optional `#N` occurrence suffix"). No newtype id
- Generation: `id::base_id:86` = first 10 lowercase hex of `sha256("date|amount|currency|description|counterparty|source-basename")` (`ID_HEX_CHARS:40`, `sha256_hex:207`, `source_basename:52`); `id::transaction_base_id:113`
- Occurrence suffix: `occurrence_id:135` → `base`, `base#2`, `base#3`… (one past the HIGHEST number on file); `occurrence_number:162`, `matches_base:184`, `base_id_of_id:192`
- Stable across re-imports: yes — id recomputed from stored fields, path-independent (`source` basename), same statement record from a new path yields the SAME id (test `append_skips_candidates_whose_id_is_already_on_file`; id.rs:278 `same_transaction_with_different_source_path_keeps_the_id`)
- NOT stable if a hashed field is hand-edited: test id.rs:347 `hand_edited_field_changes_the_id` — "a hand-edited transaction line silently becomes a *different* transaction, orphaning its overrides and annotations" (data-files.md, "Transaction id format"). Doc rule: refine only via overrides/annotations, never by editing a transaction line
- Annotation ids: `mail_annotate::annotation_id:452` = `sha256(source|text|items)[0..10]`; survives relinking (ref/confidence NOT hashed — test `annotation_id_survives_relinking:965`)
- Store identity token (useful as cache-key namespace): `transport_cfg::store_token:1307` = FULL 64-hex sha256 of the store path bytes (`canonicalize` when it exists), decision I5
- Store file writes never rewrite existing ids; append path with suffix logic: `import_work.rs:1343 append_transaction_rows`

3) doc/architecture/data-files.md — quoted conventions:
- "All files are plain text, human editable, diff-able." (header, lines 3-8)
- CSV codec table (lines 10-27): separator `;`; `#` comments + `# columns:` preamble, "There is **no** header line"; quoting with `"`; "A field must never contain a raw newline"; "CRLF tolerated on read, LF written on write"
- Append-only rule (lines 55-70): "`transactions.csv` holds **facts and is only ever appended to**"; "`annotations.csv` and `overrides.csv` are append-only as well: a superseded entry stays in the file, the **last** entry for an id wins"; "`categories.csv` and `rules/*` are directly editable (rewritten by hand)… the core may write `categories.csv` in exactly two cases"; "Every write is atomic: write a temporary file, rename it into place… a cancelled command discards its partial result"; "Idempotence: before appending, the core skips candidates whose id is already known."
- `state/` (lines 165-171): "`state/core.lock` … Lock file of the running core daemon: the address it listens on plus its nonce… Written at daemon start-up, removed on exit."; "`state/markers.csv` … A corrupt marker file is treated as empty, i.e. everything is reprocessed."
- `models/` (line 178, the cache precedent): "one directory per registry id… Writes are atomic (a temporary file plus rename into place) and every downloaded file is sha256-verified… a cached file that fails the check is re-fetched and replaced atomically, the bytes it replaced kept beside it as `.bak` — cache residue, not facts. Like `report/`, this is regenerated, not facts: deleting the directory loses nothing that cannot be re-downloaded."
- Generated documents (lines 182-188): "`report/` holds the rendered analysis documents… They are **output, not facts**: they are rewritten in place (an atomic temporary file plus rename, the previous version kept as `<path>.bak`), they are never read back by the core, and deleting them loses nothing that cannot be regenerated."
- Configuration (lines 190-205): data directory default = current directory; `phin.toml` inside the data directory is the ONLY place it is read, "there is no XDG-style or environment-variable fallback"; the seed is atomic and never rewrites an existing `phin.toml`

4) Store opening / locking / on-disk location:
- There is NO "store object": a store is a plain directory; each command work module reads/writes files by path. Data dir resolution: `--data-dir=` flag else current directory — main.rs:465 pipe_data_dir, transport.rs:245 DATA_DIR_FLAG, transport::daemon_settings:2316
- Reads are tolerant of missing files: `view.rs:87 read_optional`, used at view.rs:184-193 (`transactions.csv`, `annotations.csv`, `overrides.csv`, `rules/`)
- Locking = `state/core.lock` only (daemon liveness, not file locking): constants transport_cfg.rs:108 `LOCK_FILE_NAME="core.lock"`, :112 `STATE_DIR_NAME="state"`, :117 `CONFIG_FILE_NAME="phin.toml"`; `lock_path:1142`, `LockReading:1160` (`Read`/`Absent`/`Unreadable`/`Malformed`), `read_lock:1195`, `write_lock:1221` (atomic), `remove_lock:1249`; daemon `transport::daemon_start:1732` — bind, write lock, serve; `mint_nonce` transport_cfg.rs:1287
- Documented lock semantics: architecture.md:259-265 (interface reads lock; unreadable lock ⇒ no second daemon; store identity token refuses a cross-store daemon)
- On-disk layout: `<data dir>/{transactions.csv, annotations.csv, overrides.csv, categories.csv, rules/*, state/{core.lock,markers.csv}, models/<registry-id>/{config.json,tokenizer.json,model.safetensors}, report/<year|all>.<md|html|pdf|ods>, phin.toml}` (architecture.md:311; path constants: import_work.rs:101,104,108 STATE_DIR,111 MARKERS_FILE; refine_work.rs:87; annotation_work.rs:81,84; analysis_work.rs:122 REPORT_DIR,138 CATEGORIES_FILE; model_store.rs:92 model_dir, :97 local_path)
- `.bak` rotation is one generation (fs_atomic test `the_bak_holds_the_exact_previous_content_after_a_successful_write`); `*.bak` is in `.gitignore` (fs_atomic.rs doc, decision 7)

5) Existing cache / derived-data files today:
- `models/<registry-id>/` — the ONLY existing cache: model_store.rs:92 `model_dir`, :97 `local_path`, :103 `sha256_hex(path)`, `ensure_model:153`, `ensure_model_with:182` (fetch → verify → `write_atomic_bytes:241`); corrupt cache repaired by re-download (model_registry.rs:13-14); reader sentence_encoder.rs:40,56; classifier loads in-memory tree embeddings, nothing persisted (category_classifier.rs:75-121)
- `report/` — generated output, "never read back by the core" (data-files.md:182-188); write path analysis_work.rs:1090 (`data_dir.join(relative)`), `report/.phin-export-<pid>` scratch dir (analysis_work.rs:59, decision 19); write evidence export.rs:11,232
- `state/markers.csv` — resumable import offsets, "machine state, not user data" (data-files.md:165-171, state.rs:1-14, import_work.rs:282,351)
- `rules/90-learned.txt` — the only core-appended rule file (data-files.md:62-64, refine_work.rs:592)
- No embeddings/feature cache, no parquet, no sqlite, no index files exist today. Classification is explicitly "Derived, never Stored" (architecture.md:335-339), so any analysis cache must not change what is read back

Conventions & constraints (S4):
- Store modules: pure text in/text out, no `std::fs` under `core/src/domain` (purity test in `technical/mod.rs` doc; fs_atomic.rs module doc)
- Typed return values, never panics, for store problems (decision 10); typed `WriteError` carrying path + `io::ErrorKind` + OS message for I/O
- Store file name constants live in the work module that writes them; readers take `&std::path::Path` dir and `join` the name
- Fixture contract: `testdata/{transactions.csv,categories.csv,rules/sample.rules}`; data-files.md is the contract ("if a fixture and this file disagree, this file is the contract")
- Docs are source of truth and must be kept up to date (AGENTS.md); `cargo fmt --all -- --check` must be clean, edition 2024, reformatting in its own commit

Already done / do not redo (S4):
- Atomicity machinery exists (`fs_atomic::write_atomic` / `write_atomic_bytes`) — planning decision 18 makes it "the single owner of atomicity"; do not write a second temp+rename helper
- CSV codec exists (csv.rs:34,43,78,153,247,278,308,325) — do not re-implement quoting/`# comments`/document round-trip
- Last-wins fold exists for annotations (`last_wins_annotations:368`); markers have last-wins-by-path in `state::marker_of`; overrides last-wins via classify `.rev()`
- Store-identity token exists (`transport_cfg::store_token:1307`) — the canonical hash of a store's path
- `sha256_hex` helper exists in two places: `technical/id.rs:207` (string) and `model_store.rs:103` (file digest)
- No task code has been written for a cache sidecar: grepping the repo for a cache file in the store root found none (only `models/`, `report/`, `state/`)

### [scout S5] Protocol, config, timeouts, tests
Map:
- `doc/architecture/core-protocol.md` — protocol source of truth (analyze, list-categories, idle timeout)
- `doc/architecture/data-files.md` — file formats, config key list, classifier keys, model cache
- `core/src/technical/transport_cfg.rs` — config key registry: `core.idle_timeout`, `classifier.threshold`, parsing/validation
- `core/src/technical/transport.rs` — daemon idle clock, socket read-timeout wiring, store identity token use
- `core/src/technical/analyse_categories.rs` — built-in `analyze name=categories`; reads `categories.csv`
- `core/src/protocol/analysis_work.rs` — `analyze` / `list-categories` / `list-unclassified` command handlers
- `core/src/domain/category.rs` — category `Tree` type, `from_csv`
- `core/src/technical/category_classifier.rs` — decision-model scorer, threshold gate
- `core/src/technical/view.rs` — classification precedence incl. threshold gate
- `core/src/technical/store_sidefiles.rs` — `categories.csv` / `annotations.csv` / `overrides.csv` read/append
- `core/src/technical/model_registry.rs` / `model_store.rs` — hash-pinned model cache (sha256 of model files, not tree)

1) Protocol — analyze/categories + idle timeout:
- `analyze` params `name`, optional `year`; result carries `tables` (each `name`, `columns`, `column_types`, `rows`); unknown name → `error` code `unknown-command` — core-protocol.md:172, 272-285
- `list-categories` → one table `categories`, columns `parent`/`name` (both `text`), rows in **file order of categories.csv**, never sorted/folded — core-protocol.md:305-318
- Idle timeout quote (core-protocol.md:16): "The core exits after an idle timeout — the `core.idle_timeout` key of the configuration, an integer number of **seconds**, default **900** (15 minutes) without commands"
- Read-timeout relationship (core-protocol.md:27-32): "The idle window is ONE clock shared by all connections... The timeout is therefore counted 'without commands'... and the read timeout of one connection is the remainder of the shared window, never a fresh window."
- Handshake bounds: hello read times out after **5 seconds**; daemon-appearance poll **5 seconds** — core-protocol.md:145-149. Unterminated input bounded **65 536 bytes** — core-protocol.md:456
- Flag precedence: `--idle-timeout=SECONDS` flag wins over `core.idle_timeout` in child — core-protocol.md:20-26
- Impl: `DEFAULT_IDLE_SECONDS: i64 = 15*60` @ transport.rs:234; shared-window remainder as socket read timeout @ transport.rs:338-353, 1554, 1983; `set_read_timeout` @ transport.rs:1512-1520

2) Config system (key registry):
- All keys are `pub const` names in transport_cfg.rs: `CONFIG_FILE_NAME="phin.toml"` :117, `ADDRESS_KEY` :121, `PORT_KEY` :125, `IDLE_KEY="core.idle_timeout"` :139, `IDLE_TABLE_KEY` :143, `CLASSIFIER_KEY="classifier.model"` :164, `THRESHOLD_KEY="classifier.threshold"` :179, `THRESHOLD_TABLE_KEY` :183, `DEFAULT_THRESHOLD=0.4` :187, `PLUGINS_KEY`, `ANALYSIS_PLUGINS_KEY`
- File: `<data dir>/phin.toml`, parsed via `basic_toml` into `serde_json::Map` (dotted keys fold into tables)
- `idle_timeout_or_default()` @ transport_cfg.rs:424 — absent ⇒ default 900; present-but-wrong-type/zero/negative ⇒ `ConfigIssue::WrongType` (never defaulted silently)
- `ClassifierConfig { model: Option<String>, threshold: f64 }` @ transport_cfg.rs:594; `classifier_or_default()` :631; threshold range `(0,1]` enforced :710-716, out-of-range ⇒ `ConfigIssue::ThresholdOutOfRange(f64)` :398 with **default kept, warn-and-continue** (unlike idle/endpoint which refuse the run)
- `ConfigIssue` enum @ transport_cfg.rs:309 (`NotReadable`, `NotTOML`, `WrongType`, `PortOutOfRange`, `PluginsNotStrings`, `PluginNotFound`, `PluginNotExecutable`, `ThresholdOutOfRange`)
- Doc key list: data-files.md:195-196, 201-204 (keys `classifier.model`, `classifier.threshold` float `(0,1]` default 0.4)

3) Category tree + threshold for a cache key:
- Tree file: `categories.csv` (columns `parent;name`, order preserved) — data-files.md:135-145; const `CATEGORIES_FILE="categories.csv"` @ analyse_categories.rs:68; `ensure_categories_csv` :166; `category_tree_at` :116
- Tree type: `domain::category::Tree` @ category.rs:64; `from_csv` :169, `validate` :241, `is_valid` :271
- Threshold key: `classifier.threshold` (transport_cfg.rs:179), default `DEFAULT_THRESHOLD=0.4` (:187); gate applied with `>=` in view.rs:165-208 and category_classifier.rs:22-23
- Built-in categories analysis name: `NAME="categories"` @ analyse_categories.rs:60
- **Content hash/version for the tree: NONE exists.** No tree hash/version found in code or docs. Existing hash facts to model a cache key on: transaction ids are SHA-256 content hashes (data-files.md:29-39); model files sha256-verified against hash-pinned registry (`model_registry.rs` `ModelFileSpec`, `MODELS` :82; `model_store.rs::sha256_hex` :103, `ensure_model` :153); **store identity token** = lowercase-hex SHA-256 of store dir path bytes, `store_token()` @ transport_cfg.rs:1307-1319 (64 hex chars, core-protocol.md handshake `store` field; interface compares @ cli/src/session.rs:881). Model cache dir per registry id: `models/<registry-id>/` — data-files.md:178

4) Tests:
- Classifier unit (core/src/technical/category_classifier.rs): `classifier_load_scores_every_tree_node` :454, `empty_tree_and_empty_text_score_nothing` :533, `an_off_by_construction_model_id_stays_the_plain_text_refusal` :563, `enabled_names_the_configured_model_or_nothing` :585
- Analyze/categories command unit (core/src/protocol/analysis_work.rs): `analyze_biggest_spendings_returns_the_pinned_table` :2019, `analyze_unknown_name_is_an_error_naming_the_builtins` :2059, `analyze_cashflow_and_the_other_builtins_answer_tables` :2097, `list_analyses_lists_the_four_builtins_when_no_plugins_configured` :2259, `list_categories_lists_the_rows_of_the_file_in_file_order` :2535, `list_categories_of_a_store_without_categories_is_a_header_only_result` :2580, `list_unclassified_lists_the_rows...` :2602, `classifier_model_download_failure_warns_once_per_session` :3347, `the_model_fetch_is_the_first_classifier_uses_act_not_the_sessions_start` :3430
- Categories analysis unit (analyse_categories.rs): `fixture_store_yields_the_hand_computed_category_totals` :876, `unknown_categories_are_grouped_and_reported` :908, `year_filter_selects_rows_by_the_date_prefix` :950, `subcategory_rollup_is_a_parent_plus_descendants_only_once` :975, `empty_store_is_an_empty_table_with_a_header` :1005
- Sidecar files (core/src/technical/store_sidefiles.rs): `categories_fixture_round_trips_byte_identical_with_comments_and_order` :969, `append_category_keeps_the_old_bytes_untouched_and_skips_an_existing_row` :992, `corrupt_category_line_yields_a_typed_error...` :1020, plus annotation/override tests :621-924
- Daemon lifecycle (core/tests/): `category_commands_lifecycle.rs::the_three_category_verbs_through_the_daemon_list_append_and_refuse` :1804; `set_category_lifecycle.rs::a_correction_through_the_daemon_stores_an_override_and_teaches_a_rule` :1057; `transport_lifecycle.rs`: `a_daemon_child_handed_only_a_handshake_exits_on_its_idle_timeout_and_removes_its_lock` :473, `the_configured_idle_timeout_key_ends_a_spawned_daemon_child_at_that_length` :1265, `a_real_interface_sending_shutdown...` :628, `two_live_interfaces...interleave_whole_command_by_whole_command...` :990, `a_stale_lock_pointing_at_another_store_daemon_is_refused_by_name_never_spawned` :1428
- Also: core/tests/{annotation,import,plugin_contract,plugin_protocol_doc}_lifecycle/contract.rs; cli/tests/{cli,assign}_lifecycle.rs; tests/tests/{end_to_end,config_renderer_parity}.rs; tui/tests/*; gui/tests/model_headless.rs; doc-example harness pins via `<!-- test-example id=... -->` markers in core-protocol.md
- Tests exercising the idle_timeout pattern (from S1): tests/tests/end_to_end.rs:264, cli/tests/cli_lifecycle.rs:237, cli/tests/assign_lifecycle.rs:229

5) Commands:
- `cargo build --workspace`, `cargo test --workspace` — README.md:29-30, 37 ("`cargo test --workspace` is the gate every change has to pass")
- `cargo fmt --all` before committing; `cargo fmt --all -- --check` must be clean; reformat in its own commit — AGENTS.md (Formatting section); rustfmt default, edition 2024
- No Makefile/justfile; no clippy config found (UNVERIFIED whether clippy is run)
- Fixtures: `python3 testdata/generate.py [target-dir]` — README.md:106; fixtures in `testdata/` (transactions/categories CSVs, sample rules)
- Workspace members: proto, core, cli, tui, gui, plugins/importer-rust, plugins/analysis-rust, tests — Cargo.toml

Conventions & constraints (S5):
- Append-only data files; writes atomic (temp+rename, `fs_atomic::write_atomic`); order in `categories.csv` is the display order, never rewritten (data-files.md:53-54)
- Config rule: a key PRESENT with wrong shape never reads as absent; only absent file/key defaults; classifier bad value = warn+default, idle/endpoint bad value = refuse
- Idle window is daemon-wide shared; per-connection read timeout = remainder, set via `set_read_timeout` (transport.rs:1983)
- Cache precedent: `models/<registry-id>/` and `report/` are "regenerated, not facts" (data-files.md:178)

Already done / do not redo (S5):
- No caching layer for analyze/categories results exists anywhere (no tree hash, no result cache dir in data-files.md store table)
- Store identity token (`store_token`) already provides a per-store 64-hex identity usable as a cache-key prefix
- Threshold + model id already resolved centrally via `classifier_or_default` — a cache key should reuse it, not re-parse phin.toml

## Gaps / UNVERIFIED
- S1: GitHub "project status: Backlog" on issue #20 is GitHub Issues triage metadata, not a label — would be verified by querying the GitHub Projects (Projects v2) API.
- S2: "NO cache exists for per-transaction/per-text scores" rests on exhaustive grep, not on a proof of absence — would be verified by a full read of every module in the scoring path (partially done by S2/S4; consistent across both scouts).
- S3: tokenizers/tk-encode and candle batch-API facts were read from the local cargo registry sources (`/home/tom/.cargo/registry/src/index.crates.io-…/tk-encode-0.1.0`, `candle-transformers-0.11.1`), not fetched online — would be verified against upstream docs/CHANGELOG when network is available; also the actual runtime speedup of batched encoding is unmeasured (would be verified by a benchmark run, e.g. extending the ignored test `measures_multilingual_model_on_fixture_text`).
- S3: cached model `config.json` dims (hidden_size 384 etc.) match the registry sha256 per the scout report but were not independently re-hashed this run — would be verified by `sha256sum`-ing the three files against `model_registry.rs:65,70,75`.
- S5: whether clippy is part of the CI gate — no clippy config found; would be verified by checking CI workflow files / asking the user.
- General: the 32 min / ~1.7 s/text figures come from the issue text and `.agents/plans/2026-12-15_gui-missing-categories/03_impl.md:94`, not from a re-run — would be verified by re-running the ignored per-text-latency test or a fresh analyze on the test store.

## Handoff
Status: ready
Next: ./02_plan.md
Open questions for planning:
- Cache granularity: persist sentence embeddings vs. final classification results (the issue lists both as ideas); the tree embedding side is process-lifetime-cached today and invalidates only on process restart (S2).
- Cache invalidation identity: no content hash/version exists for `categories.csv`; a cache key must combine model identity (`DEFAULT_MODEL_ID` + the three `ModelFileSpec` sha256s), threshold, tree content, and possibly the store token (S3/S5).
- Where a cache sidecar would live and how it must be documented: data-files.md conventions require plain-text/atomic/regenerable artifacts; "Derived, never Stored" doctrine (architecture.md:335-339) constrains what a persisted score may change (S4).
- Whether batching also applies to tree-node embedding at `Classifier::load` and to the `EncoderLike` seam / stub-test story (S3).
- Whether the idle-timeout note in the issue implies a protocol/config change or is out of scope (S5 facts available: shared idle window, `--idle-timeout=` precedence).
