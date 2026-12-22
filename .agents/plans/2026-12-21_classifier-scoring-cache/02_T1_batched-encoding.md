---
type: plan-task
title: Batched sentence encoding in the encoder
id: T1
---
Plan: [02_plan.md](./02_plan.md)
# T1 - Batched sentence encoding in the encoder

**Depends on:** -
**Provisional until:** -
**Size:** 2 files, ~150-250 LOC — one module plus the `EncoderLike` seam; within budget.
**Why:** Deliverable "batched encoding instead of one-text-at-a-time" (issue #20 idea 2). Today each text gets its own candle forward with batch dim hard-coded to 1; batching amortizes the forward and lets T2/T3 score texts in bulk.

**Current state (verified):**
- `core/src/technical/sentence_encoder.rs` (291 L): `MAX_TOKENS: usize = 128` @ :38; `pub struct SentenceEncoder { tokenizer, model: BertModel, device }` @ :48-52; `load(dir) -> Result<Self,String>` @ :67 (CPU-only `Device::Cpu` @ :99, F32); `pub fn encode(&self, text: &str) -> Result<Vec<f32>, String>` @ :132 — tokenize `EncodeOptions::default()` @ :136-150, manual truncation `if ids.len() > MAX_TOKENS { truncate }` @ :152-155, empty-ids error @ :156-158, mask sync @ :160-174, tensors `(1, len)` @ :175-205, `model.forward` @ :206-210, read-out row 0 @ :220, mean-pool f64 @ :228-267, L2 norm @ :269-287.
- Candle `BertModel::forward(&self, input_ids, token_type_ids, Option<attention_mask>)` accepts any batch dim, rank-2 mask `(B, seq)` is unsqueezed internally (candle-transformers 0.11.1 bert.rs:500-525).
- `tokenizers 1.0.0`: `tokenizer.encode(inputs: impl Into<Inputs>, &EncodeOptions)`; `Vec<String>`/`&[&str]` convert to `Inputs::Batch`; handle `IntoIterator<Item=(usize, Result<Encoding>)>`; `EncodeOptions::without_padding()` exists (tk-encode encode_options.rs:51-71).
- Seam: `pub trait EncoderLike: Send + Sync { fn encode_text(&self, text: &str) -> Result<Vec<f32>, String>; }` @ `category_classifier.rs:59-63`; `impl EncoderLike for SentenceEncoder` @ :65-68; `StubEncoder` @ :409 (`table: Vec<(String, Vec<f32>)>`, `asked: Mutex<Vec<String>>`).
- No implementors of `EncoderLike` outside these two sites (scout S7).
- Object safety: adding a defaulted `fn encode_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String>` (calls only `self.encode_text`) keeps the trait object-safe.

**Already done / do not redo:** existing single-text `encode` path must stay semantically identical; do not switch to tk batch padding/truncation options (decision 7); do not touch `category_classifier::Classifier` scoring yet (that is T2); no candle threading knobs exist — do not add any.

**Files:**
- Modify: `core/src/technical/sentence_encoder.rs` (new `encode_batch`, private pooling refactor, private `pad_rows` helper).
- Modify: `core/src/technical/category_classifier.rs` (`EncoderLike` gains `encode_batch` default @ :59-63; `SentenceEncoder` impl @ :65-68 routes it; module doc note).
- Read first: `core/src/technical/sentence_encoder.rs` (whole), `category_classifier.rs:47-127`.

**Interfaces:**
- Consumes: `SentenceEncoder::{tokenizer, model, device}` (private fields, same module).
- Produces: `SentenceEncoder::pub fn encode_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String>`; `EncoderLike::fn encode_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> { default: map encode_text }`. Both consumed by T2.

**Implementation brief:**
1. In `sentence_encoder.rs`, extract the pooling+norm tail of `encode` (:220-287) into a private `fn pool_and_normalize(&self, sequence: &Tensor, mask: &[u8]) -> Result<Vec<f32>, String>` (same f64 accumulate, same count divide, same zero/NaN norm passthrough); `encode` calls it — behavior bit-identical.
2. Add private `fn pad_rows(batch_ids: Vec<Vec<u32>>, batch_masks: Vec<Vec<u8>>) -> Result<(Tensor, Tensor, Tensor), String>`-shaped helper operating on plain vectors first (unit-testable): truncate every row to `MAX_TOKENS` (replicating :152-155), compute `longest = max(len)`, right-pad with id `0`, type-id `0`, mask `0`; return flat vectors + `longest`. Empty `batch_ids` ⇒ empty result (Ok, zero rows).
3. Add `pub fn encode_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String>`:
   - `texts.is_empty()` ⇒ `Ok(Vec::new())`.
   - `self.tokenizer.encode(texts.to_vec(), EncodeOptions::default().without_padding())`; keep the existing first-error/empty-ids refusal style: any `(idx, Err)` or empty-ids row aborts the whole batch with the same `String` error voice.
   - per row: ids + mask (all-ones fallback, length-sync as @ :160-174) → `pad_rows` → build `input_ids (B, longest)`, `token_type_ids (B, longest)`, `attention_mask (B, longest)`; one `self.model.forward(...)`.
   - for row b: `sequence.i(b).to_vec2::<f32>()` → `pool_and_normalize` → push. Error if `sequence.dim(0) != B`.
   - Doc comment in the module's `///` voice (issue tag: "issue #20").
4. In `category_classifier.rs`: add `fn encode_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> { texts.iter().map(|t| self.encode_text(t)).collect() }` to `EncoderLike` with a `///` note ("batched fast path; default is one-at-a-time"); `impl EncoderLike for SentenceEncoder` adds a one-liner delegating to `encode_batch`. Update the "ONLY candle call site" module doc if wording needs it.
5. Tests (no candle): `pad_rows` — ragged batch pads to longest; over-long row truncated to 128 (assert exact lengths/mask values); empty batch ⇒ empty; all-same-length batch pads to that length (mask unchanged). Use `#[test]` in the module with the module's plain-value style.
6. Ignored real-model test in `sentence_encoder.rs`: `the_batched_encoding_matches_the_single_encoding_on_fixture_text` — reuse the bench's ensure-model route (category_classifier.rs:637 pattern); encode the same ~10 texts singly and in one batch; assert every pair cosine ≥ 0.9999; `println!` batched-vs-single seconds (throughput line for humans). `#[ignore]`.

**Pinned decisions:** 7 (manual truncate-then-pad, no tk padding options), 16 (cosine ≥ 0.9999 not exact equality), 6 (chunking is NOT done here — encode_batch takes the whole slice).
**Edge cases / failure modes:** empty texts slice ⇒ `Ok(vec![])` (never an error); one text only ⇒ works (B=1); a text that tokenizes to empty ids ⇒ whole batch errors with the existing single-text wording; truncation keeps the special-token order of the single path (truncate first, never drop `[CLS]`).
**Tests / acceptance criteria:** the `pad_rows` unit tests above; existing `the_truncation_limit_is_the_pinned_one_hundred_twenty_eight` @ :299 still passes; the ignored equivalence test cosine ≥ 0.9999; StubEncoder default `encode_batch` returns the same vectors as `encode_text` per text (add a small unit assertion at `category_classifier.rs:409` tests).
**Success check:** `cargo test --workspace` green (plus `cargo fmt --all -- --check`).
**Review focus:** pooling refactor must be behavior-identical (diff the extracted tail against the old lines); batch mask/ids padding must mirror the single path's mask handling exactly (all-ones fallback, length sync); error voice stays plain `String`, never panic.
**Out of scope:** no `CategoryScorer` changes, no view changes, no cache, no chunk-size constant, no threading/device knobs.
**References:** `core/src/technical/sentence_encoder.rs:38,132-287`; `category_classifier.rs:59-68`; candle bert.rs:500-525 (registry source); tk-encode encode_options.rs:51-71.
