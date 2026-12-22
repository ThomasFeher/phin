---
type: plan-task
title: Batched scoring through the view
id: T2
---
Plan: [02_plan.md](./02_plan.md)
# T2 - Batched scoring through the view

**Depends on:** T1 (`EncoderLike::encode_batch` exists)
**Provisional until:** -
**Size:** 2 files, ~150-250 LOC — trait default + `Classifier` override + `read_view_with` two-phase rework; within budget.
**Why:** the view scores one row per `score()` call today, so T1's batching cannot be reached by callers; this task makes every classifier-using read collect the still-Unknown texts first and score them in batches, with byte-for-byte identical table output.

**Current state (verified):**
- `view::read_view_with(dir, Option<&dyn CategoryScorer>, threshold) -> View` @ `core/src/technical/view.rs:178-221`: rows in `transactions.csv` order; per row `classify(&row,&rules,&overrides)` @ :196; only `Classification::Unknown` rows score; text `format!("{} {}", row.description, row.counterparty)` then `.trim()` @ :203-205; gate `if score >= threshold { category = Classification::Category(path) }` @ :208-210; `entries.push` keeps order.
- `CategoryScorer` @ `category_classifier.rs:47-52`: `fn score(&self, text: &str) -> Option<(String, f64)>`; `impl for Classifier` @ :126-166: empty text/tree ⇒ `None` (:128-130), one `encode_text` @ :131, dot-product scan @ :138-144, NaN→0.0 @ :145-149, ties keep first walk order (`every_path` DFS @ :186-208).
- Consumers pass only `&[Entry]` on (`analyse_by_name` @ `analysis_work.rs:574-598`) — the restructure stays invisible downstream (scout S7).
- `impl for StubScorer` @ `view.rs:762` (exact-match table, `None` miss); threshold tests @ :806-841 pin `>=` including exact-0.4 crossing; precedence test @ :773-804 pins rule-row bypass; `read_view == read_view_with(None, 0.4)` @ :844-856.
- `CategoryScorer` object-safe; a defaulted `score_batch` stays object-safe (scout S7).

**Already done / do not redo:** text shape (`format!` + `.trim()`) — tests pin it; threshold gate `>=` semantics; rule/override bypass (`classify` first); the per-process `OnceLock` slot — do not restructure it here (that is T3).

**Files:**
- Modify: `core/src/technical/category_classifier.rs` (trait @ :47-52 gains `score_batch`; `Classifier` override; `SCORE_BATCH_CHUNK` const).
- Modify: `core/src/technical/view.rs:195-221` (two-phase loop).
- Read first: `category_classifier.rs:47-208`, `view.rs:57-221,739-856`.

**Interfaces:**
- Consumes: `EncoderLike::encode_batch` (T1).
- Produces: `CategoryScorer::fn score_batch(&self, texts: &[String]) -> Vec<Option<(String, f64)>>` — default body `texts.iter().map(|t| self.score(t)).collect()`; `Classifier::score_batch` override; `const SCORE_BATCH_CHUNK: usize = 64` (pub in `category_classifier`). Consumed by T3 (cache wraps the batch path) and by `read_view_with`.

**Implementation brief:**
1. Add the defaulted `score_batch` to `CategoryScorer` (doc: "batch fast path; default is one-at-a-time; order of results mirrors `texts`").
2. `impl CategoryScorer for Classifier`: override `score_batch` — keep empty-tree ⇒ all `None` (check once); for each text, empty-text (after the view already trims — treat `text.is_empty()` as before at call level) ⇒ `None` at that position without encoding; collect the non-empty texts; for each chunk of `SCORE_BATCH_CHUNK` call `self.encoder.encode_batch`; per vector run the existing dot-product scan (extract the scan @ :138-163 into a private `fn best(&self, vector: &[f32]) -> Option<(String, f64)>` shared by `score` and `score_batch` — NaN→0.0, ties keep first); re-splice results into the original positions; encoder error (chunk refuses) ⇒ all `None` for that chunk's texts (same voice as `score`'s encoder-error `None`).
3. `read_view_with`: replace the inline score block with two passes — pass A: build `entries` with `classify` exactly as today, remember `(entry index, trimmed text)` for still-Unknown rows when `classifier` is `Some`; pass B: `let scores = scorer.score_batch(&texts)`; then for each remembered `(idx, text, position)` apply the unchanged gate `score >= threshold` on `scores[position]`. Keep the exact text construction (one shared line: pass A builds the text once and pushes it into both the remembered list and the batch). `None` classifier ⇒ no pass B at all (identical to today).
4. Stub-side tests (no candle): in `category_classifier.rs` tests — `StubEncoder` gets a counted `encode_batch` override (counts chunk calls AND per-text calls); assert: 100 non-empty texts ⇒ exactly 2 `encode_batch` calls (64+36); duplicate texts are encoded twice by the batch path (dedup is T3's job, not here); empty text inside a batch ⇒ `None` at that index and not present in the encoder call; encoder chunk error ⇒ chunk all-`None`. In `view.rs` tests — existing precedence @ :773-804, threshold @ :806-841 (`>=` exact-0.4 case), and `None`-classifier @ :844-856 tests must pass WITHOUT modification (StubScorer default-routes through `score`); add one new test `a_batch_of_65_unknown_rows_scores_all_rows` (1,000-row store not needed: 65 synthetic rows, two distinct texts alternating, stub table, assert all crossed rows classified and `StubEncoder`-backed `Classifier`… if too heavy keep StubScorer variant and pin chunk split in the classifier test only).
5. Doc comments: `read_view_with` doc @ :168-172 stays "derived on every read"; add a sentence "scoring happens in batches, order-preserving".

**Pinned decisions:** 6 (`SCORE_BATCH_CHUNK = 64` fixed constant), 9 (defaulted trait methods, slot type unchanged), 11 (no tree in any key — not used here), 15 (text shape unchanged).
**Edge cases / failure modes:** zero Unknown rows ⇒ `score_batch(&[])` never called or returns empty (either fine, but no encoder call); chunk boundary exactly 64 ⇒ single call; duplicate texts both scored (no dedup yet); a `None` result for index i must leave that row `Unknown` without shifting others.
**Tests / acceptance criteria:** all T1 tests still green; the two new classifier tests pin 2-call chunking and empty-text positions; the 65-row view test pins >1-chunk view behavior; `cargo test --workspace` green.
**Success check:** `cargo test --workspace` green.
**Review focus:** `score_batch`'s index re-splicing (a shifted index silently mislabels transactions); the gate and text construction must be byte-identical to the removed inline block; `best()` extraction must preserve NaN→0.0 and first-walk tie order.
**Out of scope:** no disk cache, no dedup, no `EncoderLike` changes (T1's done), no `analysis_work` changes, no docs beyond module doc lines.
**References:** `view.rs:178-221,762,806-841`; `category_classifier.rs:47-52,126-166,186-208`; scout S7 (object safety, consumer invisibility).
