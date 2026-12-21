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
//! LOADS ONLY: nothing here downloads — a missing or unreadable file is the
//! plain-text error the caller renders into its warn-and-continue log line
//! ([`crate::technical::model_store`] is the only downloader, and the
//! classifier NEVER re-triggers a fetch from the analysis path, T5's brief).

use std::path::Path;

use candle_core::{DType, Device, IndexOp, Tensor};
use candle_transformers::models::bert::{BertModel, Config as BertConfig, DTYPE as BERT_DTYPE};
use tokenizers::{EncodeOptions, Tokenizer};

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
        let rows = match sequence.i(0).and_then(|first| first.to_vec2::<f32>()) {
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

// ============================================================================
// Tests: the ONE constant the truncation pins. The pooling arithmetic itself
// is pinned against the REAL model by the ignored test
// [`super::category_classifier::measures_multilingual_model_on_fixture_text`]
// — there is no stand-in for a BERT forward pass, and inventing a fake one
// would pin nothing.
// ============================================================================

#[test]
fn the_truncation_limit_is_the_pinned_one_hundred_twenty_eight() {
    // D26's working limit: 128 tokens per text, NOT the model's own (larger)
    // maximum — the cost of every forward pass is bounded by this number.
    assert!(MAX_TOKENS == 128, "the token budget is the pinned 128");
}
