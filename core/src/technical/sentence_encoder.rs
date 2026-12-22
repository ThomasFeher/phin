//! The ONLY candle/tokenizer call site of phin's core (issue #16, D26): the
//! sentence-embedding encoder of the decision model.
//!
//! [`SentenceEncoder`] loads the three cached files of a registry entry —
//! `tokenizer.json`, `config.json` and `model.safetensors` (T1's `models/`
//! section of `doc/architecture/data-files.md`, written by
//! [`crate::technical::model_store`]) — and turns one text into ONE
//! L2-normalized sentence embedding: tokenize (special tokens ON), run the
//! BERT forward of the candle-transformers crate (the very implementation
//! candle's own BERT/embeddings examples use), MEAN-POOL the hidden state
//! over the attention mask, then L2-normalize — the mean-pooling sentence
//! embedding of the `sentence-transformers` layout the default model of
//! D16/D23 was exported with. Every arithmetic detail of that recipe lives
//! HERE and nowhere else: D26's fallback (an ONNX runtime running the same
//! model) replaces this ONE file, and [`super::category_classifier`] never
//! sees a candle type.
//!
//! CPU-ONLY, always: the device is `Device::Cpu`, no CUDA/Metal feature is
//! enabled, and the tokenization truncates at [`MAX_TOKENS`] tokens so a
//! pathological description cannot drive a 512-long quadratic attention — the
//! pinned 128 (the model's own maximum is larger; the classification of a
//! long merchant line only needs its first tokens).
//!
//! MANY TEXTS AT ONCE (issue #20): [`SentenceEncoder::encode_batch`] hands a
//! whole batch of texts to ONE tokenizer call and ONE BERT forward. It is not
//! a second recipe: every row of the batch goes through the SAME manual
//! truncate-then-pad and the SAME pooling [`SentenceEncoder::encode`]
//! (decision 7 of the issue-#20 plan), so the batched embedding of a text and
//! its single-text embedding are the same vector up to the ulp-level float
//! difference a batched matmul allows (decision 16 — pinned by the ignored
//! equivalence test at the END of this file).
//!
//! LOADS ONLY: nothing here downloads — a missing or unreadable file is the
//! plain-text error the caller renders into its warn-and-continue log line
//! ([`crate::technical::model_store`] is the only downloader, and the
//! classifier NEVER re-triggers a fetch from the analysis path, T5's brief).

use std::path::Path;

use candle_core::{DType, Device, IndexOp, Tensor};
use candle_transformers::models::bert::{BertModel, Config as BertConfig, DTYPE as BERT_DTYPE};
use tokenizers::{EncodeOptions, Encoding, Tokenizer};

/// The token budget of one encoded text: the tokenization truncates at this
/// number of tokens (the model's own maximum is larger; D26 pins the smaller
/// working limit, and the limit is what bounds the forward pass cost).
pub const MAX_TOKENS: usize = 128;

/// The three files of the cache directory the encoder reads — the SAME names
/// [`crate::technical::model_registry`] pins, spelled as the SAME names.
const CONFIG_FILE: &str = "config.json";
const TOKENIZER_FILE: &str = "tokenizer.json";
const MODEL_FILE: &str = "model.safetensors";

/// One loaded model: the tokenizer, the BERT forward pass and the CPU device
/// every tensor of every encode lands on.
pub struct SentenceEncoder {
    tokenizer: Tokenizer,
    model: BertModel,
    device: Device,
}

impl SentenceEncoder {
    /// Load tokenizer, config and weights from the directory `dir` — the
    /// cache directory of one registry entry, i.e. `models/<id>` below a data
    /// directory ([`crate::technical::model_store::model_dir`]). Every
    /// failure is the plain text of the attempt (path plus reason) the caller
    /// warns with; a model that loads is complete, there is no partial state.
    ///
    /// The config is read as a BERT config (the model card of the default
    /// model of D16/D23 declares `model_type: "bert"` — an XLM-RoBERTa
    /// TOKENIZER in front of a BERT encoder — so
    /// [`candle_transformers::models::bert`] is the implementation candle's
    /// embeddings example runs for this layout, and the BERT forward is
    /// handed ALL-ZERO token-type ids exactly as the HF runtime does).
    pub fn load(dir: &Path) -> Result<Self, String> {
        let tokenizer = match tokenizers::from_file(dir.join(TOKENIZER_FILE)) {
            Err(reason) => {
                return Err(format!(
                    "the tokenizer of the model cache [{}] could not be read: {reason}",
                    dir.display()
                ));
            }
            Ok(loaded) => loaded,
        };
        let config_path = dir.join(CONFIG_FILE);
        let config_text = match std::fs::read_to_string(&config_path) {
            Err(reason) => {
                return Err(format!(
                    "the config of the model cache [{}] could not be read: {reason}",
                    config_path.display()
                ));
            }
            Ok(text) => text,
        };
        let config: BertConfig = match serde_json::from_str(&config_text) {
            Err(reason) => {
                return Err(format!(
                    "the config of the model cache [{}] is not a BERT config: {reason}",
                    config_path.display()
                ));
            }
            Ok(parsed) => parsed,
        };
        let model_path = dir.join(MODEL_FILE);
        // CPU ONLY — the device of D26's working mode, spelled out so no
        // default device can ever land on a GPU build of candle.
        let device = Device::Cpu;
        let weights = match candle_core::safetensors::load(&model_path, &device) {
            Err(reason) => {
                return Err(format!(
                    "the weights of the model cache [{}] could not be read: {reason}",
                    model_path.display()
                ));
            }
            Ok(weights) => weights,
        };
        let builder = candle_nn::VarBuilder::from_tensors(weights, BERT_DTYPE, &device);
        let model = match BertModel::load(builder, &config) {
            Err(reason) => {
                return Err(format!(
                    "the weights of the model cache [{}] do not form the BERT model the config describes: {reason}",
                    model_path.display()
                ));
            }
            Ok(loaded) => loaded,
        };
        return Ok(SentenceEncoder {
            tokenizer: tokenizer,
            model: model,
            device: device,
        });
    }

    /// The ONE sentence embedding of `text`: tokenize (special tokens ON),
    /// truncate to [`MAX_TOKENS`] tokens, forward, mean-pool over the
    /// attention mask, L2-normalize. The result is exactly
    /// [`MAX_TOKENS`]-bounded in cost and exactly the hidden size of the
    /// loaded model long; failures (an empty tokenization, a broken forward)
    /// are the plain text the caller warns with, never a panic.
    pub fn encode(&self, text: &str) -> Result<Vec<f32>, String> {
        // The tokenizer's OWN special tokens and post-processing from the
        // loaded `tokenizer.json`; the batch this call hands holds the one
        // text, and the handle yields exactly one encoding for it.
        let options = EncodeOptions::default();
        let mut handle = self.tokenizer.encode(text, &options).into_iter();
        let encoding = match handle.next() {
            None => {
                return Err(format!(
                    "the tokenizer of the model produced no encoding for a text of {} characters",
                    text.chars().count()
                ));
            }
            Some((_index, Err(reason))) => {
                return Err(format!(
                    "the tokenizer of the model refused a text: {reason}"
                ));
            }
            Some((_index, Ok(one))) => one,
        };
        let mut ids: Vec<u32> = encoding.ids().to_vec();
        if ids.len() > MAX_TOKENS {
            ids.truncate(MAX_TOKENS);
        }
        if ids.len() == 0 {
            return Err("the tokenizer of the model produced no token at all".to_string());
        }
        // The mask travels WITH the truncated ids: the tokenizer may name no
        // mask (a plain single-sequence encode usually does name one) — the
        // all-present form is the honest stand-in then.
        let mut mask: Vec<u8> = match encoding.attention_mask() {
            None => vec![1u8; ids.len()],
            Some(given) => {
                let taken = if given.len() < ids.len() {
                    given.len()
                } else {
                    ids.len()
                };
                given[..taken].to_vec()
            }
        };
        while mask.len() < ids.len() {
            mask.push(1);
        }
        let input_ids = match Tensor::new(ids.as_slice(), &self.device)
            .and_then(|one| one.reshape((1, ids.len())))
        {
            Err(reason) => {
                return Err(format!("the token ids could not become a tensor: {reason}"));
            }
            Ok(built) => built,
        };
        // ALL-ZERO token-type ids: the HF runtime passes exactly these for
        // this checkpoint (its `type_vocab_size` carries the single segment
        // the sentence layout ever encodes), and an XLM-RoBERTa tokenizer
        // names no second segment at all.
        let token_type_ids = match Tensor::zeros((1usize, ids.len()), DType::U32, &self.device) {
            Err(reason) => {
                return Err(format!(
                    "the token type ids could not become a tensor: {reason}"
                ));
            }
            Ok(built) => built,
        };
        let mask_u32: Vec<u32> = mask.iter().map(|one| u32::from(*one)).collect();
        let attention_mask = match Tensor::new(mask_u32.as_slice(), &self.device)
            .and_then(|one| one.reshape((1, ids.len())))
        {
            Err(reason) => {
                return Err(format!(
                    "the attention mask could not become a tensor: {reason}"
                ));
            }
            Ok(built) => built,
        };
        let sequence = match self
            .model
            .forward(&input_ids, &token_type_ids, Some(&attention_mask))
        {
            Err(reason) => {
                return Err(format!("the model forward pass failed: {reason}"));
            }
            Ok(built) => built,
        };
        // The hidden state of the ONE row this encode reads, and the pooling
        // tail every embedding of this module shares.
        let first_row = match sequence.i(0) {
            Err(reason) => {
                return Err(format!(
                    "the hidden state of the model could not be read: {reason}"
                ));
            }
            Ok(row) => row,
        };
        return self.pool_and_normalize(&first_row, &mask);
    }

    /// The embeddings of MANY texts at once (issue #20): ONE tokenizer call
    /// over the whole slice, ONE BERT forward over the padded batch, then the
    /// pooling tail of [`SentenceEncoder::encode`] for every row. The batch
    /// is the whole slice — chunking is the CALLER's job, this function
    /// invents no chunk size (decision 6 of the issue-#20 plan).
    ///
    /// The batch replicates the single-text semantics EXACTLY (decision 7): no
    /// tokenizer-side padding and no tokenizer-side truncation is ever used,
    /// every row is truncated to [`MAX_TOKENS`] the way `encode` truncates
    /// and then right-padded (token id `0`, mask `0`, and — as in `encode` —
    /// all-zero token-type ids for every column). An embedding of the batched
    /// path and the embedding of the single path for the SAME text are thus
    /// the same vector up to the ulp-level float difference a batched matmul
    /// allows (decision 16), which the ignored test at the end of this file
    /// pins by cosine similarity.
    ///
    /// An EMPTY slice is the empty answer `Ok(vec![])`, never an error. Any
    /// tokenizer failure (a refused text, a row that tokenizes to no token at
    /// all, a broken forward) aborts the WHOLE batch with the same plain
    /// `String` voice the single text uses — a partially embedded batch is
    /// never handed back, the caller warns and falls back to its own.
    pub fn encode_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        // The tokenizer's OWN special tokens and post-processing, padding
        // OFF: every row keeps its own length and [`pad_rows`] does the
        // manual, single-path-identical padding (decision 7). The handle of a
        // batch yields its encodings in COMPLETION order, so the index it
        // carries places every row back into the input order.
        let options = EncodeOptions::default().without_padding();
        let mut slots: Vec<Option<Encoding>> = vec![None; texts.len()];
        for (index, outcome) in self.tokenizer.encode(texts.to_vec(), &options).into_iter() {
            let slot = match slots.get_mut(index) {
                None => {
                    return Err(format!(
                        "the tokenizer of the model named an encoding outside the batch of {} texts: [{index}]",
                        texts.len()
                    ));
                }
                Some(held) => held,
            };
            *slot = Some(match outcome {
                Err(reason) => {
                    return Err(format!(
                        "the tokenizer of the model refused a text: {reason}"
                    ));
                }
                Ok(one) => one,
            });
        }
        // One row of ids and one row of mask per text, each mask travelling
        // WITH its ids exactly as the single path syncs it, and the very same
        // refusals: no encoding at all, no token at all.
        let mut batch_ids: Vec<Vec<u32>> = Vec::new();
        let mut batch_masks: Vec<Vec<u8>> = Vec::new();
        for (index, slot) in slots.into_iter().enumerate() {
            let encoding = match slot {
                None => {
                    return Err(format!(
                        "the tokenizer of the model produced no encoding for a text of {} characters",
                        texts[index].chars().count()
                    ));
                }
                Some(held) => held,
            };
            let ids: Vec<u32> = encoding.ids().to_vec();
            if ids.len() == 0 {
                return Err("the tokenizer of the model produced no token at all".to_string());
            }
            let mut mask: Vec<u8> = match encoding.attention_mask() {
                None => vec![1u8; ids.len()],
                Some(given) => {
                    let taken = if given.len() < ids.len() {
                        given.len()
                    } else {
                        ids.len()
                    };
                    given[..taken].to_vec()
                }
            };
            while mask.len() < ids.len() {
                mask.push(1);
            }
            batch_ids.push(ids);
            batch_masks.push(mask);
        }
        let rows: usize = batch_ids.len();
        let (padded_ids, padded_masks, longest) =
            pad_rows(batch_ids.as_slice(), batch_masks.as_slice());
        let input_ids = match Tensor::new(padded_ids.as_slice(), &self.device)
            .and_then(|flat| flat.reshape((rows, longest)))
        {
            Err(reason) => {
                return Err(format!("the token ids could not become a tensor: {reason}"));
            }
            Ok(built) => built,
        };
        // ALL-ZERO token-type ids for EVERY column of EVERY row: the same
        // choice the single path makes, and the padding adds nothing to it.
        let token_type_ids = match Tensor::zeros((rows, longest), DType::U32, &self.device) {
            Err(reason) => {
                return Err(format!(
                    "the token type ids could not become a tensor: {reason}"
                ));
            }
            Ok(built) => built,
        };
        let mask_u32: Vec<u32> = padded_masks.iter().map(|one| u32::from(*one)).collect();
        let attention_mask = match Tensor::new(mask_u32.as_slice(), &self.device)
            .and_then(|flat| flat.reshape((rows, longest)))
        {
            Err(reason) => {
                return Err(format!(
                    "the attention mask could not become a tensor: {reason}"
                ));
            }
            Ok(built) => built,
        };
        let sequence = match self
            .model
            .forward(&input_ids, &token_type_ids, Some(&attention_mask))
        {
            Err(reason) => {
                return Err(format!("the model forward pass failed: {reason}"));
            }
            Ok(built) => built,
        };
        // The forward of a (rows, longest) batch is (rows, longest, hidden):
        // anything else is a broken forward, and the row-wise read-out below
        // would index past the mask it travels with.
        let dims: Vec<usize> = sequence.dims().to_vec();
        if dims.len() != 3 || dims[0] != rows || dims[1] != longest {
            return Err(format!(
                "the model forward pass of {rows} text(s) of {longest} token(s) returned the shape {dims:?}"
            ));
        }
        let mut vectors: Vec<Vec<f32>> = Vec::new();
        for row in 0..rows {
            let one_row = match sequence.i(row) {
                Err(reason) => {
                    return Err(format!(
                        "the hidden state of the model could not be read: {reason}"
                    ));
                }
                Ok(held) => held,
            };
            let start: usize = row * longest;
            let mask_row: &[u8] = &padded_masks[start..start + longest];
            vectors.push(self.pool_and_normalize(&one_row, mask_row)?);
        }
        return Ok(vectors);
    }

    /// THE mean-pool over the attention mask followed by the L2 normalization
    /// — the SAME tail [`SentenceEncoder::encode`] has always run, now shared
    /// with the batched path of [`SentenceEncoder::encode_batch`] (issue
    /// #20). `sequence` is the hidden state of ONE row (the `sequence.i(row)`
    /// of a forward result, [`MAX_TOKENS`] or fewer tokens wide) and `mask`
    /// is the attention mask that very row was forwarded with, one entry per
    /// column. Nothing of the recipe moved out of here: the f64 accumulate,
    /// the count divide, the zero/NaN passthrough and the error voice are
    /// byte-for-byte what the single path did, and a change to this function
    /// changes EVERY embedding phin produces.
    fn pool_and_normalize(&self, sequence: &Tensor, mask: &[u8]) -> Result<Vec<f32>, String> {
        let rows = match sequence.to_vec2::<f32>() {
            Err(reason) => {
                return Err(format!(
                    "the hidden state of the model could not be read: {reason}"
                ));
            }
            Ok(read) => read,
        };
        // THE mean-pool over the attention mask — sentence-transformers'
        // pooling of the sentence layout: the SUM of the rows the mask
        // presents, divided by their number.
        let mut count: usize = 0;
        let mut sums: Option<Vec<f64>> = None;
        for (position, row) in rows.iter().enumerate() {
            if mask[position] == 0 {
                continue;
            }
            count += 1;
            match sums.as_mut() {
                None => {
                    sums = Some(row.iter().map(|one| f64::from(*one)).collect());
                }
                Some(known) => {
                    if known.len() != row.len() {
                        return Err(format!(
                            "the hidden state of the model is ragged: {} versus {} columns",
                            known.len(),
                            row.len()
                        ));
                    }
                    for (column, value) in row.iter().enumerate() {
                        known[column] += f64::from(*value);
                    }
                }
            }
        }
        let sums = match sums {
            None => {
                return Err("the attention mask of the model presents no token".to_string());
            }
            Some(held) => held,
        };
        let divisor: f64 = f64::from(count as u32);
        let mut pooled: Vec<f32> = sums.iter().map(|one| (one / divisor) as f32).collect();
        // THE L2 normalization: divide by the vector length, an all-zero
        // (or a NaN-ridden) vector stays what it is — the classifier turns a
        // NaN score into 0.0 anyway, and a zero vector never beats a real
        // match, so neither is a lie and neither is a crash.
        let norm: f64 = sums
            .iter()
            .map(|one| (one / divisor) * (one / divisor))
            .fold(0.0, |summand, term| summand + term)
            .sqrt();
        if norm != 0.0 && !norm.is_nan() {
            for value in pooled.iter_mut() {
                *value = (f64::from(*value) / norm) as f32;
            }
        }
        return Ok(pooled);
    }
}

/// The manual right-pad of a ragged batch, on PLAIN vectors and therefore
/// testable without a model (issue #20, decision 7): every row of
/// `batch_ids` is first TRUNCATED to [`MAX_TOKENS`] exactly as
/// [`SentenceEncoder::encode`] truncates its one row (the special tokens keep
/// their order — truncating never drops `[CLS]`), then every row is right-
/// padded with the token id `0` and the mask value `0` up to `longest`, the
/// length of the longest (post-truncation) row. The mask of a row is synced
/// to its (truncated) ids the same way the single path syncs it — the given
/// mask cut to the ids, the all-present `1` filling the rest — BEFORE the
/// zero pad, so a row's own `0` mask entries (a tokenizer that names a pad
/// for another reason) survive in the middle of the row.
///
/// The token-type id of every column of every row of this checkpoint is `0`
/// (the single path builds its one row with `Tensor::zeros`), so the padding
/// needs no type-id vector: the caller builds an all-zero one.
///
/// The returned vectors are ROW-MAJOR and flat: row `r` starts at
/// `r * longest`. An EMPTY batch is the empty padding — zero rows, `longest`
/// `0`, empty vectors — never an error.
fn pad_rows(batch_ids: &[Vec<u32>], batch_masks: &[Vec<u8>]) -> (Vec<u32>, Vec<u8>, usize) {
    let mut longest: usize = 0;
    for ids in batch_ids.iter() {
        let kept = if ids.len() > MAX_TOKENS {
            MAX_TOKENS
        } else {
            ids.len()
        };
        if kept > longest {
            longest = kept;
        }
    }
    let mut ids_flat: Vec<u32> = Vec::new();
    let mut mask_flat: Vec<u8> = Vec::new();
    for (row, ids) in batch_ids.iter().enumerate() {
        let kept_ids: &[u32] = if ids.len() > MAX_TOKENS {
            &ids[..MAX_TOKENS]
        } else {
            ids.as_slice()
        };
        let given: &[u8] = match batch_masks.get(row) {
            None => &[],
            Some(mask) => mask.as_slice(),
        };
        let taken = if given.len() < kept_ids.len() {
            given.len()
        } else {
            kept_ids.len()
        };
        let mut mask_row: Vec<u8> = given[..taken].to_vec();
        while mask_row.len() < kept_ids.len() {
            mask_row.push(1);
        }
        ids_flat.extend_from_slice(kept_ids);
        mask_flat.extend_from_slice(mask_row.as_slice());
        while ids_flat.len() < (row + 1) * longest {
            ids_flat.push(0);
            mask_flat.push(0);
        }
    }
    return (ids_flat, mask_flat, longest);
}

// ============================================================================
// Tests: the ONE constant the truncation pins, and the batch padding of
// [`pad_rows`] — plain values, no model. The pooling arithmetic itself is
// pinned against the REAL model by the ignored test
// [`super::category_classifier::measures_multilingual_model_on_fixture_text`]
// and the batch-vs-single equivalence by the ignored test at the END of this
// module — there is no stand-in for a BERT forward pass, and inventing a fake
// one would pin nothing.
// ============================================================================

#[test]
fn the_truncation_limit_is_the_pinned_one_hundred_twenty_eight() {
    // D26's working limit: 128 tokens per text, NOT the model's own (larger)
    // maximum — the cost of every forward pass is bounded by this number.
    assert!(MAX_TOKENS == 128, "the token budget is the pinned 128");
}

#[test]
fn a_ragged_batch_pads_to_its_longest_row() {
    // Decision 7's shape: the longest row sets the width, the shorter rows
    // are right-padded with id 0 and mask 0 — never with the tokenizer's own
    // padding, and the row's own ids keep their order.
    let ids: Vec<Vec<u32>> = vec![vec![7, 8, 9], vec![4], vec![5, 6]];
    let masks: Vec<Vec<u8>> = vec![vec![1, 1, 1], vec![1], vec![1, 1]];
    let (padded_ids, padded_masks, longest) = pad_rows(ids.as_slice(), masks.as_slice());
    assert!(
        longest == 3,
        "the longest row of three tokens sets the width"
    );
    assert!(
        padded_ids == vec![7, 8, 9, 4, 0, 0, 5, 6, 0],
        "every row is right-padded with the id 0: {padded_ids:?}"
    );
    assert!(
        padded_masks == vec![1, 1, 1, 1, 0, 0, 1, 1, 0],
        "every mask is right-padded with the 0 that means do-not-attend: {padded_masks:?}"
    );
}

#[test]
fn an_over_long_row_is_truncated_to_the_pinned_one_hundred_twenty_eight() {
    // The batch truncates EXACTLY like the single path does (decision 7):
    // truncate FIRST, then pad — so the special tokens of the row keep their
    // order and a 200-token row never reaches the forward wider than 128.
    let long_ids: Vec<u32> = (0..200u32).collect();
    let long_mask: Vec<u8> = vec![1u8; 200];
    let ids: Vec<Vec<u32>> = vec![long_ids.clone(), vec![42, 43, 44, 45, 46]];
    let masks: Vec<Vec<u8>> = vec![long_mask, vec![1, 1, 1, 1, 1]];
    let (padded_ids, padded_masks, longest) = pad_rows(ids.as_slice(), masks.as_slice());
    assert!(
        longest == MAX_TOKENS,
        "the batch is as wide as the pin: {longest}"
    );
    assert!(
        padded_ids.len() == 2 * MAX_TOKENS,
        "two rows of {} columns: {} ids",
        MAX_TOKENS,
        padded_ids.len()
    );
    // The first 128 ids of the over-long row survive — the head of the row,
    // `[CLS]` included — and the 128th surviving id is the 128th token.
    assert!(padded_ids[0] == 0, "the head of the row survives");
    assert!(
        padded_ids[MAX_TOKENS - 1] == (MAX_TOKENS - 1) as u32,
        "the row is cut at the pin, not somewhere else: {}",
        padded_ids[MAX_TOKENS - 1]
    );
    assert!(
        padded_ids[MAX_TOKENS] == 42 && padded_ids[MAX_TOKENS + 5] == 0,
        "the second row keeps its five ids and the rest of its width is the id-0 pad"
    );
    // The mask of the truncated row is the 128 ones of its kept tokens; the
    // short row keeps its five ones and gets 123 zeros.
    assert!(
        padded_masks[..MAX_TOKENS].iter().all(|one| *one == 1),
        "the truncated row attends to every token it kept"
    );
    let second: &[u8] = &padded_masks[MAX_TOKENS..];
    assert!(
        second[..5] == [1, 1, 1, 1, 1] && second[5..].iter().all(|one| *one == 0),
        "the short row keeps its ones and gains only zeros: {second:?}"
    );
}

#[test]
fn an_empty_batch_pads_to_nothing() {
    // The empty batch is a valid nothing-to-do batch, never an error and
    // never a zero-wide forward.
    let (padded_ids, padded_masks, longest) = pad_rows(&[], &[]);
    assert!(longest == 0, "no row, no width");
    assert!(padded_ids.is_empty(), "no row, no ids");
    assert!(padded_masks.is_empty(), "no row, no mask");
}

#[test]
fn a_batch_of_equal_length_rows_pads_nothing_and_keeps_its_masks() {
    // A already-rectangular batch is padded to its own width: no id, no mask
    // entry moves, and a mask the tokenizer ALREADY set to 0 in the middle of
    // a row survives there (only the tail pad is new).
    let ids: Vec<Vec<u32>> = vec![vec![1, 2, 3, 4], vec![5, 6, 7, 8]];
    let masks: Vec<Vec<u8>> = vec![vec![1, 0, 1, 1], vec![1, 1, 0, 1]];
    let (padded_ids, padded_masks, longest) = pad_rows(ids.as_slice(), masks.as_slice());
    assert!(longest == 4, "the equal rows ARE the width");
    assert!(
        padded_ids == vec![1, 2, 3, 4, 5, 6, 7, 8],
        "nothing is added between rows: {padded_ids:?}"
    );
    assert!(
        padded_masks == vec![1, 0, 1, 1, 1, 1, 0, 1],
        "the given masks survive untouched: {padded_masks:?}"
    );
}

#[test]
fn a_mask_shorter_than_its_row_is_filled_as_the_single_path_fills_it() {
    // The single path's all-present fallback (the `while mask.len() <
    // ids.len()` of `encode`) reaches the batch too: a tokenizer that names
    // no mask gets a row of ones, and a mask that stops short is filled with
    // ones up to the row, zeros only beyond it.
    let ids: Vec<Vec<u32>> = vec![vec![1, 2, 3, 4], vec![9]];
    let masks: Vec<Vec<u8>> = vec![vec![1, 1], vec![]];
    let (_padded_ids, padded_masks, longest) = pad_rows(ids.as_slice(), masks.as_slice());
    assert!(longest == 4, "the first row sets the width: {longest}");
    assert!(
        padded_masks == vec![1, 1, 1, 1, 1, 0, 0, 0],
        "the missing mask entries are the all-present stand-in: {padded_masks:?}"
    );
}

/// The data dir of one ignored run of this module: this module's OWN scratch
/// parent, the `p<pid>` segment no concurrent `cargo test` run can name
/// (GitHub issue #11 shape), holding the `name` directory the model cache
/// below it is ensured into.
#[cfg(test)]
fn scratch_dir(name: &str) -> std::path::PathBuf {
    let root = std::path::PathBuf::from(format!(
        "test-scratch-sentence-encoder/p{}",
        std::process::id()
    ));
    let dir = root.join(name);
    match std::fs::create_dir_all(&dir) {
        Err(reason) => {
            panic!(
                "the scratch directory [{}] of a sentence-encoder test cannot be created: {reason}",
                dir.display()
            );
        }
        Ok(()) => {}
    }
    return dir;
}

/// Best-effort cleanup of one ignored run: the 470 MB model cache it ensured
/// is machine state below the scratch root, and the workspace tree is not the
/// place to keep it.
#[cfg(test)]
fn remove_scratch(dir: std::path::PathBuf) {
    match std::fs::remove_dir_all(&dir) {
        Err(_) => {}
        Ok(()) => {}
    }
    match std::fs::remove_dir_all(format!(
        "test-scratch-sentence-encoder/p{}",
        std::process::id()
    )) {
        Err(_) => {}
        Ok(()) => {}
    }
    match std::fs::remove_dir("test-scratch-sentence-encoder") {
        Err(_) => {}
        Ok(()) => {}
    }
}

/// The texts of the ignored equivalence test: a handful of the German and
/// English bank-line descriptions the classifier scores, NONE of them longer
/// than [`MAX_TOKENS`] and none of them blank.
#[cfg(test)]
fn batch_fixture_texts() -> Vec<String> {
    return vec![
        "REWE MARKT 12 BERLIN".to_string(),
        "TAXI AIRPORT NIGHT".to_string(),
        "PAYMENT TO TOBIAS".to_string(),
        "SUPERMARKT EKZ MITTE".to_string(),
        "BACKEREI FRANZ MUELLER".to_string(),
        "TAXIFAHRT VOM FLUGHAFEN".to_string(),
        "GEZAEHKONTO GEBUEHHAREFEN".to_string(),
        "S-BAHN MONATSKARTE".to_string(),
        "CAFETERIA LUNCH MENU".to_string(),
        "STROM RECHNUNG JAHR".to_string(),
    ];
}

/// The batched path of [`SentenceEncoder::encode_batch`] against the single
/// path of [`SentenceEncoder::encode`] on the REAL default model: the ignored
/// run of the issue-#20 plan (decision 16). IGNORED on purpose (the workspace
/// gate never loads a model); run it manually with
/// `cargo test -p core -- --ignored the_batched_encoding`. It fetches the
/// pinned cache through [`crate::technical::model_store::ensure_model`] (the
/// T4 route, warm cache after the FIRST run), encodes every fixture text
/// singly, encodes the SAME texts in ONE batch call, and pins that every
/// pair is the same vector within the cosine similarity decision 16 allows
/// (a batched matmul moves the arithmetic at the ulp level, never at the
/// 0.4 gate). The line it prints is the throughput line a human reads.
#[test]
#[ignore]
fn the_batched_encoding_matches_the_single_encoding_on_fixture_text() {
    let data_dir = scratch_dir("the_batched_encoding_matches_the_single_encoding_on_fixture_text");
    let spec = match crate::technical::model_registry::lookup(
        crate::technical::model_registry::DEFAULT_MODEL_ID,
    ) {
        None => {
            panic!("the default model id resolves in the registry");
        }
        Some(entry) => entry,
    };
    match crate::technical::model_store::ensure_model(&data_dir, spec, &mut |text| {
        eprintln!("{text}")
    }) {
        Err(reason) => {
            remove_scratch(data_dir);
            panic!("the real cache could not be ensured: {reason}");
        }
        Ok(()) => {}
    }
    let encoder = match SentenceEncoder::load(&crate::technical::model_store::model_dir(
        &data_dir, spec.id,
    )) {
        Err(reason) => {
            remove_scratch(data_dir);
            panic!("the REAL encoder refused to load: {reason}");
        }
        Ok(held) => held,
    };
    let texts: Vec<String> = batch_fixture_texts();
    let names: Vec<&str> = texts.iter().map(|one| one.as_str()).collect();

    let singly_at = std::time::Instant::now();
    let mut singles: Vec<Vec<f32>> = Vec::new();
    for text in names.iter() {
        match encoder.encode(text) {
            Err(reason) => {
                remove_scratch(data_dir);
                panic!("the single path refused [{text}]: {reason}");
            }
            Ok(vector) => singles.push(vector),
        }
    }
    let single_elapsed = singly_at.elapsed();

    let batched_at = std::time::Instant::now();
    let batched = match encoder.encode_batch(names.as_slice()) {
        Err(reason) => {
            remove_scratch(data_dir);
            panic!(
                "the batched path refused a batch of {} texts: {reason}",
                names.len()
            );
        }
        Ok(vectors) => vectors,
    };
    let batched_elapsed = batched_at.elapsed();

    assert!(
        batched.len() == singles.len(),
        "the batch answers one vector per text: {} versus {}",
        batched.len(),
        singles.len()
    );
    let mut worst: f64 = 1.0;
    for (index, (one, many)) in singles.iter().zip(batched.iter()).enumerate() {
        assert!(
            one.len() == many.len(),
            "the batch changed the width of the embedding of [{}]: {} versus {}",
            texts[index],
            one.len(),
            many.len()
        );
        // Both sides are L2-normalized, so the DOT PRODUCT is the cosine.
        let mut cosine: f64 = 0.0;
        for (column, value) in one.iter().enumerate() {
            cosine += f64::from(*value) * f64::from(many[column]);
        }
        println!(
            "cosine {:>9}  single {} columns, batched {} columns  for [{}]",
            format!("{cosine:.9}"),
            one.len(),
            many.len(),
            texts[index]
        );
        if cosine < worst {
            worst = cosine;
        }
    }
    println!(
        "throughput over {} texts: single {:>12?} ({:?} per text), batched {:>12?} ({:?} per text)",
        texts.len(),
        single_elapsed,
        single_elapsed / (texts.len() as u32),
        batched_elapsed,
        batched_elapsed / (texts.len() as u32)
    );
    remove_scratch(data_dir);
    assert!(
        worst >= 0.9999,
        "decision 16: the worst batch-vs-single cosine is {worst}"
    );
}
