---
type: plan-task
title: Persisted embedding cache sidecar
id: T3
---
Plan: [02_plan.md](./02_plan.md)
# T3 - Persisted embedding cache sidecar

**Depends on:** T2 (`score_batch` batch path exists; cache keys hit it on misses)
**Provisional until:** -
**Size:** 5 files (1 new module + 2 code + 2 docs), ~300-450 LOC — one new module plus wiring; above the 150-LOC warning but one coherent deliverable (the sidecar and its doctrine/docs cannot be reviewed apart); not split.
**Why:** issue #20's core ask — the 32-minute encoding pass happens once per (store, model); later analyze/list-unclassified/report commands re-use persisted embeddings and the threshold gate re-runs for free against any tree.

**Current state (verified):**
- `Classifier::load(data_dir, model_id, tree)` @ `category_classifier.rs:88-95` → `SentenceEncoder::load(model_store::model_dir(data_dir,id))` + embeds `every_path(tree)` texts (colon paths joined by " ", :104-127); no disk state.
- Slot: `AnalysisWork::classifier_for` @ `analysis_work.rs:314-423` keeps `Arc<dyn CategoryScorer>` for the process; consumers call `read_view_with` at :565-567, :866-868, :997-999; warnings from the slot join at :390-414 and reach the wire as ONE `log` line (:638-645).
- Model identity pins: `ModelSpec { id, files }`, `ModelFileSpec { name, url, sha256 }` @ `model_registry.rs:35-55,82,90`; three digests for the default model @ :58-78 (verified MATCH against the test store, scout S8).
- Machine-state precedent: `state/` table @ `data-files.md:167-172` ("a corrupt marker file is treated as empty"); atomicity only via `fs_atomic::write_atomic` @ `fs_atomic.rs:174`; CSV codec `read_document/write_document/render_record` @ `csv.rs`.
- `data_files.md` store table has no cache row; doctrine to amend @ `architecture.md:335-339` ("never stored ... the model never writes"), `:343`, `:224`, layout `:311`.
- `id::sha256_hex` @ `id.rs:207` exists as string helper (technical purity is fine for this module — it does I/O like `model_store.rs`).

**Already done / do not redo:** T1/T2 batch machinery; `fs_atomic` (do NOT write a second temp+rename); `csv.rs` codec; `store_token` (not needed — the cache is store-local by path); no tree hash anywhere (decision 11 — none is invented).

**Files:**
- Create: `core/src/technical/classifier_cache.rs`.
- Modify: `core/src/technical/category_classifier.rs` (Classifier gains cache field + load/persist; `CategoryScorer::persist_cache`).
- Modify: `core/src/protocol/analysis_work.rs` (call `persist_cache` after each classifier-using read; fold errors into warnings).
- Modify: `doc/architecture/data-files.md` (add a `state/classifier-cache.csv` row to the table @ :167-172; the store layout mention @ `architecture.md:311` gains the file).
- Modify: `doc/architecture/architecture.md` (§ "Classification is Derived, never Stored" :335-339 + :343 + :224 wording).
- Read first: `category_classifier.rs:88-166`, `analysis_work.rs:314-423,560-665,857-870,995-1000`, `data-files.md:160-196`, `architecture.md:224,309-311,335-343`.

**Interfaces:**
- Consumes: `EncoderLike::encode_batch` (via T2's `Classifier::score_batch`), `model_registry::{lookup, ModelFileSpec.sha256}`, `fs_atomic::write_atomic`, `csv` codec.
- Produces:
  - `classifier_cache::CACHE_FILE_NAME: &str = "classifier-cache.csv"`; `fn cache_path(dir) -> PathBuf` (= `dir/state/classifier-cache.csv`); `fn identity(model_id: &str) -> Option<String>` (first 20 hex of sha256 over `model_id + ";" + ` file digests `;`-joined; `None` when the id is unknown to the registry); `struct Cache { identity: String, entries: HashMap<String, Vec<f32>>, dirty: bool }` with `parse(text,&identity) -> Cache`, `render(&self) -> String`, `get(&self, key) -> Option<&Vec<f32>>`, `insert(&mut self, key, vector)`, and `fn text_key(text: &str) -> String` (first 20 hex of sha256 of the trimmed text).
  - `CategoryScorer::fn persist_cache(&self) -> Result<(), String> { Ok(()) }` (default; object-safe).
  - `Classifier::load` reads the cache; `Classifier::score_batch` consults it; `impl CategoryScorer for Classifier::persist_cache` writes the file via `fs_atomic` when dirty.

**Implementation brief:**
1. `classifier_cache.rs`: pure text-in/text-out parse/render + `text_key`/`identity` (use `id::sha256_hex`); file shape (its module doc pins it):
```
# columns: text_key;dim;embedding
# identity: <20hex>
<20hex>;384;-0.0117293 0.03884172 0.02948371 …(f32 Display, space-separated)
```
   - `parse`: skip `#`/blank lines; a row whose identity header mismatches the expected identity ⇒ `Cache::empty(new_identity)` (whole file ignored, decision 4); any row failing hex/len/float/`dim` parse is skipped and counted (never aborts, decision 5); round-trip test byte-identical after render→parse→render.
   - floats via Rust `Display`/`FromStr` (shortest round-trip ⇒ exact restore).
2. `Classifier` gains `cache: Mutex<Cache>` (path stored as `Option<PathBuf>` — `None` for `with_encoder` without a data dir, keeping the test constructor cache-free) and `tree_dim: usize` (from first embedding). `load`: after encoder load, `std::fs::read_to_string(cache_path)` (missing file ⇒ empty), identity from `model_registry::lookup(model_id)` (unknown id ⇒ cache disabled, warn-and-continue as today).
3. `Classifier::score_batch`: before batching, split texts by `text_key` — cache hits compute `best(&cached_vector)` directly (zero encoder calls); misses (deduped by key within the run) go through the T2 chunked `encode_batch`; every miss `insert`ed (dirty=true). `score` (single) leaves the cache untouched (view uses `score_batch` since T2).
4. `CategoryScorer::persist_cache` default `Ok(())`; `Classifier`: if dirty and path `Some`, `fs_atomic::write_atomic(path, &cache.render())`; reset dirty on success; on `WriteError` map to `String` text.
5. `analysis_work.rs`: after each classifier-using read (the three call sites :565-567, :866-868, :997-999 — factor a small helper `fn persist_classifier_cache(&self, scorer: Option<&dyn CategoryScorer>, warnings: &mut Vec<String>)`), `Err(text)` ⇒ push `"classifier embedding cache not saved: {text}"` into the run's warnings (rides the existing warn path, no new event type).
6. Docs, exactly:
   - `data-files.md` `state/` table: new row `state/classifier-cache.csv` — "Cached sentence embeddings of already-encoded transaction texts: columns `text_key;dim;embedding` (text key = first 20 hex of the SHA-256 of the trimmed scoring text), with a `# identity:` comment stamping the configured model (its id plus the registry file digests). Machine state, regenerable: a changed identity, a corrupt line, or a missing file just means re-encoding; deleting the file loses nothing but time. Like `models/`, this is cache, not facts, and the core never reads it back into anything the user sees directly." (match table voice).
   - `architecture.md:335-339` append/reword: classification stays **a fact that is never stored**; add one sentence: "The decision model may persist its *intermediate embeddings* in the regenerable `state/classifier-cache.csv` (machine state, see `data-files.md`); the category itself stays derived from (transaction, rules, overrides, model, threshold) on every read." Keep the precedence sentence verbatim.
   - `architecture.md:343` and `:224`: extend the cache sentence from "weights are cached" to "weights and (regenerable) transaction embeddings are cached…".
   - `architecture.md:311` store layout: add `state/classifier-cache.csv` to the `state/` mention.
7. Tests (stub encoder, scratch dir): (a) `a_second_load_encodes_nothing` — `Classifier::load` into scratch, score batch, persist; second `Classifier::load` same dir: `StubEncoder` asked-count stays 0 across `score_batch` of the same texts; (b) threshold change re-scores with 0 encodes; (c) tree change (add a category) re-scores with 0 encodes and the new node encoded once; (d) identity mismatch (`# identity:` edited) ⇒ file ignored, full re-encode; (e) corrupt line skipped (one bad row, rest hits); (f) persist writes atomically — assert existing file replaced, `.bak` holds previous (fs_atomic pattern @ its test), second persist with no misses writes nothing (mtime content identical); (g) analysis_work: persist error surfaces in warnings (use a scratch dir made read-only? prefer unit-level at classifier level + one analysis test with the seam).

**Pinned decisions:** 1 (embeddings cached, never categories), 3 (`state/` location), 4 (identity stamp wholesale invalidation), 5 (corrupt tolerant), 10 (full rewrite, only when dirty), 15 (20-hex text key), 16 (restored vectors keep cosine ≥ 0.9999 path), 11 (no tree hash invented).
**Edge cases / failure modes:** cache file in a store without `state/` dir (create it — `markers` does the same); model id not in registry ⇒ cache disabled (identity unknown) but scoring works; vector length ≠ current tree dim ⇒ row skipped (model swap with different hidden size cannot happen silently — identity covers it, but keep the guard); concurrent daemon command cannot interleave mid-persist (core is command-serial).
**Tests / acceptance criteria:** named tests (a)-(f) above, each with the stub `asked` assertions spelled out; docs tests: none pin data-files.md text (verify by grep that the row + doctrine sentence exist — acceptance is textual).
**Success check:** `cargo test --workspace` green, and a manual-observable: run the (ignored) bench route twice — second `Classifier::load` prints zero encoding latency for cached texts.
**Review focus:** identity stamp must cover ALL three registry digests + id (a bumped model file invalidates); cache lookups keyed on the EXACT trimmed text the view builds (shape drift = silent misses); `best()` on cached vectors identical to fresh path; write happens only after a command that encoded something.
**Out of scope:** no cross-store sharing (path-local), no cache of tree-node embeddings (already process-cached; do not persist tree embeddings separately), no eviction policy, no CLI/TUI/GUI changes.
**References:** `data-files.md:167-172,174-178`; `architecture.md:311,335-343`; `model_registry.rs:58-78`; `fs_atomic.rs:174`.
