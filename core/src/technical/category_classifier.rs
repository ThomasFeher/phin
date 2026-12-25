//! The classifier layer of the decision model (issue #16, D30): one scored
//! category for every text the rules and overrides left `Unknown`.
//!
//! A [`Classifier`] holds the sentence embeddings of EVERY node of the
//! category tree — one text per node, the node's colon-path segments joined
//! by single spaces (`"food:supermarket"` → `"food supermarket"`, a root
//! simply its own name) — encoded ONCE at load time through the
//! [`SentenceEncoder`] of [`super::sentence_encoder`], the one and only
//! candle call site (D26). [`CategoryScorer::score`] encodes one text and
//! answers the best-matching node path with its cosine similarity: the two
//! sides are L2-normalized embeddings, so the DOT PRODUCT is the cosine, and
//! a NaN score collapses to `0.0` rather than poisoning the comparison.
//!
//! The [`EncoderLike`] seam carries a batched `encode_batch` besides
//! `encode_text` (issue #20): a DEFAULTED method, one text at a time unless
//! the implementor offers a real batch. The scoring side of the seam —
//! [`CategoryScorer::score_batch`] below — reaches it through
//! [`Classifier::score_batch`]'s chunking.
//!
//! BATCHED SCORING (issue #20): [`CategoryScorer::score_batch`] answers a
//! WHOLE list of texts at once — the [`Classifier`] override cuts them into
//! [`SCORE_BATCH_CHUNK`]-sized chunks and asks the encoder one batch per
//! chunk — and [`super::view::read_view_with`] routes every still-`Unknown`
//! row of a read through it, order-preserving, so the table output stays
//! byte-for-byte what one-at-a-time scoring produced.
//!
//! THE PERSISTED EMBEDDING CACHE (issue #20, decision 1): the expensive
//! artifact of that pass is the SENTENCE EMBEDDING, and a [`Classifier`]
//! loaded from a store reads and rewrites the regenerable sidecar
//! `state/classifier-cache.csv` (decision 3, doctrine in
//! [`super::classifier_cache`]) — the encoding of a text happens ONCE per
//! (store, model), every later command dots the STORED vector and pays the
//! dot-product only. A cache HIT never touches the encoder; a MISS goes
//! through the batch path above and lands in the cache. The sidecar's
//! `# identity:` stamp covers the model id and EVERY digest of its registry
//! entry (decision 4), so a model swap invalidates wholesale, and the
//! category itself stays derived on every read (decision 1, R003/R004
//! untouched): the cache holds no answer, no path, no threshold. The write
//! is the full atomic rewrite of decision 10 —
//! [`CategoryScorer::persist_cache`] — and it happens only after a command
//! that actually encoded something.
//!
//! THE PRECEDENCE (D30, spelled out where it is enforced): the classifier
//! runs LAST, after override and rule, and only for [`crate::domain::
//! classify::Classification::Unknown`] rows — see
//! [`super::view::read_view_with`] — and its answer is DERIVED ON EVERY READ
//! and NEVER STORED (R003/R004 survive: the model never writes a rule, an
//! override or any other byte; [`super::learn`] is untouched).
//!
//! THE GATE: the score travels UNGATED up to the view, which compares it
//! against the `classifier.threshold` of the configuration with `>=`
//! (D18's default 0.4). Below the threshold the row simply stays `Unknown`
//! — `unknown` IS the model's "none" option (D30).
//!
//! NO CONFIG, NO MODEL (D17): [`enabled`] answers the configured registry id
//! or [`None`], and a `None` classifier means the view is rules-and-overrides
//! only, exactly as before this module existed. A model that CANNOT be loaded
//! (missing cache, corrupt files) is the plain-text error the caller warns
//! and continues with — the classifier never downloads (the session's FIRST
//! classifier use does, T11's lazy fetch in
//! [`crate::protocol::analysis_work::AnalysisWork::classifier_for`], never
//! at core start-up), never panics, and never blocks the rules.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;

use crate::domain::category;
use crate::technical::classifier_cache;
use crate::technical::fs_atomic;
use crate::technical::model_store;
use crate::technical::sentence_encoder::SentenceEncoder;
use crate::technical::transport_cfg::ClassifierConfig;

/// The scored best candidate of [`Classifier::load`]: a category path of the
/// tree and the cosine similarity in `[-1.0, 1.0]` (practically the
/// `[0.0, 1.0]` half for a matched sentence) the view gates against the
/// configured threshold.
pub trait CategoryScorer: Send + Sync {
    /// The best `(path, score)` for `text`, or [`None`] when NOTHING can be
    /// scored (an empty tree, an empty text, an encoder that refuses): the
    /// caller leaves the row `Unknown` in every `None` case.
    fn score(&self, text: &str) -> Option<(String, f64)>;

    /// The batch fast path (issue #20): the answers for `texts`, the order
    /// of results mirroring the order of `texts` — position `i` of the
    /// answer is exactly what `score(&texts[i])` answers. The DEFAULT is
    /// one text at a time, so a scorer owes an implementor of the seam
    /// nothing; [`Self::score_batch`] of [`Classifier`] is the real batch.
    ///
    /// `report` (issue #21, D1-A) hears `(done, total)` once per text as it
    /// RESOLVES — resolution, not success: a text answering `None` still
    /// advances `done`, and `total` is the same `texts.len()` on every
    /// report. The DEFAULT reports per position.
    fn score_batch(
        &self,
        texts: &[String],
        report: &mut dyn FnMut(usize, usize),
    ) -> Vec<Option<(String, f64)>> {
        let total = texts.len();
        let mut answers = Vec::<Option<(String, f64)>>::new();
        for one in texts.iter() {
            answers.push(self.score(one));
            report(answers.len(), total);
        }
        return answers;
    }

    /// Persist what the scorer regenerates (issue #20, decision 10): the
    /// DEFAULT is "the scorer regenerates nothing", so a scorer that caches
    /// nothing owes its caller nothing. The write of a cache that MUST be
    /// rewritten is the full atomic rewrite of decision 10 — never
    /// incremental, never twice in one command — and the returned text is
    /// the complaint the caller warns and continues with: a cache that
    /// cannot be written costs the NEXT run its encoding time, never a
    /// command.
    fn persist_cache(&self) -> Result<(), String> {
        return Ok(());
    }
}

/// The fixed chunk [`Classifier::score_batch`] cuts its texts into (issue
/// #20): 64 texts per [`EncoderLike::encode_batch`] call — BERT-small at a
/// batch of 64 is a few tens of MB, memory stays far from a problem, and
/// the constant is deliberately a constant, not a knob.
pub const SCORE_BATCH_CHUNK: usize = 64;

/// The ENCODER SEAM of [`Classifier`]: the tests of this module drive a stub
/// encoder through it, and the production constructor
/// ([[`Classifier::load`]]) hands in the real [`SentenceEncoder`] — so no
/// unit test of the workspace needs a model file, and the candle side stays
/// where [`super::sentence_encoder`] put it.
pub trait EncoderLike: Send + Sync {
    /// The ONE embedding of one text — the mean-pooled, L2-normalized
    /// sentence vector of [`super::sentence_encoder`]'s recipe.
    fn encode_text(&self, text: &str) -> Result<Vec<f32>, String>;

    /// The embeddings of MANY texts at once, in the order of `texts` (issue
    /// #20): the batched fast path an encoder offers when one forward can
    /// carry a whole batch. The DEFAULT is one text at a time, so an
    /// implementor owes it nothing; the vectors it returns are the very
    /// vectors `encode_text` returns per text, and an empty slice is the
    /// empty answer, never an error.
    fn encode_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        return texts
            .iter()
            .map(|one| self.encode_text(one))
            .collect::<Result<Vec<Vec<f32>>, String>>();
    }
}

impl EncoderLike for SentenceEncoder {
    fn encode_text(&self, text: &str) -> Result<Vec<f32>, String> {
        return SentenceEncoder::encode(self, text);
    }

    fn encode_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        return SentenceEncoder::encode_batch(self, texts);
    }
}

/// The loaded classifier: one encoder plus the embedding of EVERY tree node,
/// `(path, embedding)` in tree-walk order (roots in file order, each node
/// before its children), plus the persisted EMBEDDING CACHE of the scored
/// texts (issue #20, decision 1) the load reads and
/// [`CategoryScorer::persist_cache`] rewrites.
pub struct Classifier {
    /// The encoder kept for the SCORE-TIME side: the tree embeddings are
    /// computed once at load, the scored text once per read — and a read
    /// that the cache can answer does not ask the encoder at all.
    encoder: Arc<dyn EncoderLike>,
    embeddings: Vec<(String, Vec<f32>)>,
    /// The embedding cache of the SCORING texts (never the tree node
    /// embeddings, which the load computes and the process keeps): behind a
    /// `Mutex` because the seam is `Sync`, and the core runs one command at
    /// a time — the lock never contends with anything.
    cache: Mutex<classifier_cache::Cache>,
    /// Where [`CategoryScorer::persist_cache`] writes: [`None`] for a
    /// cache-free classifier (the test constructor below, and the load of a
    /// model id the registry does not list — an unknown model has no
    /// identity to stamp a sidecar with, decision 4).
    cache_path: Option<PathBuf>,
    /// The width of a tree embedding, taken from the FIRST one: the guard
    /// that keeps a vector of a foreign width out of the cache and off the
    /// dot product (a model whose hidden size moved cannot happen silently).
    tree_dim: usize,
}

impl Classifier {
    /// Load the REAL classifier for the model cache of `model_id` below
    /// `data_dir` (`models/<id>`, [`super::model_store::model_dir`]) and the
    /// category tree `tree`: the encoder first (a model that cannot be read
    /// fails the whole load, warn-and-continue upstream), then the sidecar
    /// of `state/classifier-cache.csv` (issue #20: the read of what earlier
    /// commands already encoded), then the embedding of every tree node,
    /// ONCE.
    ///
    /// `on_node` (issue #21, D10-B) hears `(done, total)` once per encoded
    /// tree node — `total` is the WHOLE node count, known before the first
    /// encode, so a refusing encode leaves the reported events partial.
    pub fn load(
        data_dir: &Path,
        model_id: &str,
        tree: &category::Tree,
        on_node: &mut dyn FnMut(usize, usize),
    ) -> Result<Classifier, String> {
        let encoder = SentenceEncoder::load(&model_store::model_dir(data_dir, model_id))?;
        return Classifier::with_encoder_cached(
            Arc::new(encoder),
            tree,
            data_dir,
            model_id,
            on_node,
        );
    }

    /// The load on the ENCODER SEAM: every tree node encoded exactly once,
    /// in the walk order of [`every_path`], with NO cache at all — the cache-
    /// free shape every classifier test of this module drives. An encoder
    /// that refuses a node fails the whole load — a classifier scoring
    /// against a PARTIAL tree is a silent mis-scoring, and the caller's
    /// warn-and-continue handles one error text just as it handles the
    /// encoder's own.
    pub fn with_encoder(
        encoder: Arc<dyn EncoderLike>,
        tree: &category::Tree,
        on_node: &mut dyn FnMut(usize, usize),
    ) -> Result<Classifier, String> {
        return Classifier::assemble(
            encoder,
            tree,
            classifier_cache::Cache::empty(""),
            None,
            on_node,
        );
    }

    /// The load on the ENCODER SEAM WITH the sidecar: [`Self::with_encoder`]
    /// plus the persisted embedding cache of the store below `data_dir`
    /// stamped by the registry identity of `model_id` (decision 4). The
    /// sidecar is READ, missing file or mismatched stamp ⇒ empty cache
    /// (decisions 4/5), and an id the registry does not list ⇒ NO cache path
    /// at all, scoring exactly as it always scored.
    pub fn with_encoder_cached(
        encoder: Arc<dyn EncoderLike>,
        tree: &category::Tree,
        data_dir: &Path,
        model_id: &str,
        on_node: &mut dyn FnMut(usize, usize),
    ) -> Result<Classifier, String> {
        let (cache, cache_path) = match classifier_cache::identity(model_id) {
            None => {
                // D24's unknown id: no identity, no sidecar — the CACHE is
                // off, the scoring is untouched (the warn-and-continue text
                // of the caller already named the id).
                (classifier_cache::Cache::empty(""), None)
            }
            Some(stamp) => {
                let path = classifier_cache::cache_path(data_dir);
                // A file that is NOT there (or not readable) is the empty
                // cache, never a load failure: a cache never corrupts facts.
                let text = match std::fs::read_to_string(&path) {
                    Err(_) => String::new(),
                    Ok(held) => held,
                };
                (
                    classifier_cache::Cache::parse(text.as_str(), stamp.as_str()),
                    Some(path),
                )
            }
        };
        return Classifier::assemble(encoder, tree, cache, cache_path, on_node);
    }

    /// The shared body of both constructors: the tree embeddings, and the
    /// width the FIRST of them fixes. `on_node` (issue #21, D10-B) hears
    /// `(done, total)` after each SUCCESSFUL node encode, `total` fixed at
    /// [`every_path`]'s length BEFORE the first encode; a refusing encode
    /// aborts the load as ever, the reported events staying partial.
    fn assemble(
        encoder: Arc<dyn EncoderLike>,
        tree: &category::Tree,
        cache: classifier_cache::Cache,
        cache_path: Option<PathBuf>,
        on_node: &mut dyn FnMut(usize, usize),
    ) -> Result<Classifier, String> {
        let mut embeddings = Vec::<(String, Vec<f32>)>::new();
        let paths = every_path(tree);
        let node_total = paths.len();
        for (index, path) in paths.into_iter().enumerate() {
            let text = path.split(":").collect::<Vec<&str>>().join(" ");
            match encoder.encode_text(&text) {
                Err(reason) => {
                    return Err(format!(
                        "the category [{path}] could not be embedded: {reason}"
                    ));
                }
                Ok(vector) => {
                    embeddings.push((path, vector));
                    on_node(index + 1, node_total);
                }
            }
        }
        let tree_dim = match embeddings.first() {
            None => 0,
            Some((_, vector)) => vector.len(),
        };
        return Ok(Classifier {
            encoder: encoder,
            embeddings: embeddings,
            cache: Mutex::new(cache),
            cache_path: cache_path,
            tree_dim: tree_dim,
        });
    }

    /// The cache of the classifier, taken through its `Mutex`: the poison of
    /// a panicking holder is the SAME single owner resuming, so the guard of
    /// the poisoned lock is the honest answer, never a panic.
    fn cache_guard(&self) -> std::sync::MutexGuard<'_, classifier_cache::Cache> {
        match self.cache.lock() {
            Err(poisoned) => poisoned.into_inner(),
            Ok(guard) => guard,
        }
    }
}

impl CategoryScorer for Classifier {
    fn score(&self, text: &str) -> Option<(String, f64)> {
        if text.trim().len() == 0 || self.embeddings.len() == 0 {
            return None;
        }
        let encoded = match self.encoder.encode_text(text) {
            Err(_) => {
                return None;
            }
            Ok(vector) => vector,
        };
        return self.best(&encoded);
    }

    /// The batched fast path of issue #20: the non-empty texts are encoded
    /// in chunks of [`SCORE_BATCH_CHUNK`] through [`EncoderLike::encode_batch`]
    /// (NEVER one at a time — 100 texts are TWO encoder calls, 64 + 36), and
    /// every vector runs the very same [`Self::best`] scan `score` uses, so
    /// the answer at index `i` is exactly `score(&texts[i])`. An empty text
    /// answers [`None`] at its position WITHOUT reaching the encoder, and a
    /// chunk the encoder refuses answers [`None`] for EVERY text of that
    /// chunk — the same voice as `score`'s encoder-error [`None`], and the
    /// positions never shift.
    ///
    /// The persisted sidecar of issue #20 (decision 1) runs in FRONT of the
    /// batch: a text the sidecar already encoded is dotted from its stored
    /// vector and never reaches the encoder, and every miss that DOES reach
    /// the encoder is deduped by text key within the run and lands in the
    /// sidecar — while a chunk the encoder refuses enters NOTHING, so a
    /// failing text stays the re-encodable miss it always was.
    ///
    /// `report` (issue #21, D1-A) fires once per RESOLVED position — cache
    /// hits and deduped duplicates alike, and the positions of a chunk the
    /// encoder refused too (resolution, not success) — `total` being
    /// `texts.len()` on every call. The early return on an empty tree reports
    /// nothing.
    fn score_batch(
        &self,
        texts: &[String],
        report: &mut dyn FnMut(usize, usize),
    ) -> Vec<Option<(String, f64)>> {
        let mut answers = vec![None; texts.len()];
        let total = texts.len();
        // Positions RESOLVED so far — cache hits, chunk answers and refused
        // chunks alike all advance it (D1-A: the SCORING progress counts
        // every text the batch answered, scored or not).
        let mut resolved = 0usize;
        if self.embeddings.len() == 0 {
            return answers;
        }
        // The (position, text) pairs that reach the encoder at all; the
        // empty texts keep their `None` and are NOT asked of the encoder.
        let mut wanted = Vec::<(usize, &str)>::new();
        for (position, text) in texts.iter().enumerate() {
            if text.trim().len() != 0 {
                wanted.push((position, text.as_str()));
            }
        }
        // THE CACHE SPLIT (issue #20, decision 1): a text the sidecar
        // already encoded is dotted from the STORED vector — zero encoder
        // calls — and only the misses below reach the batched encoder.
        // Without a sidecar (the cache-free classifier of `with_encoder`, or
        // an unlistable model id) NOTHING is deduped and NOTHING is stored:
        // the T2 shape, text for text.
        let cached = self.cache_path.is_some();
        // `(key, text, positions)` of the texts that DO reach the encoder:
        // one entry per distinct key, every position of that key answered by
        // the very vector the key is stored under.
        let mut misses = Vec::<(String, String, Vec<usize>)>::new();
        {
            let held = self.cache_guard();
            for (position, text) in wanted.into_iter() {
                if !cached {
                    misses.push((String::new(), text.to_string(), vec![position]));
                    continue;
                }
                let key = classifier_cache::text_key(text);
                match held.get(key.as_str()) {
                    // A stored vector of a FOREIGN width is not an answer:
                    // it is a miss that re-encodes (and replaces) the row.
                    Some(vector) if vector.len() == self.tree_dim => {
                        answers[position] = self.best(vector);
                        resolved = resolved + 1;
                        report(resolved, total);
                        continue;
                    }
                    _ => {}
                }
                match misses.iter().position(|one| one.0 == key) {
                    Some(at) => {
                        misses[at].2.push(position);
                    }
                    None => {
                        misses.push((key, text.to_string(), vec![position]));
                    }
                }
            }
        }
        for chunk in misses.chunks(SCORE_BATCH_CHUNK) {
            let faces: Vec<&str> = chunk.iter().map(|one| one.1.as_str()).collect();
            match self.encoder.encode_batch(faces.as_slice()) {
                Err(_) => {
                    // The whole chunk keeps its `None` — a chunk the
                    // encoder refuses is the very refusal `score` answers
                    // `None` for, one text at a time. And NOTHING of the
                    // chunk enters the cache: a persistently failing text
                    // stays a miss the next command re-encodes (and can
                    // warn about), never a permanently poisoned entry.
                    // The positions of the refused chunk are still RESOLVED
                    // for the SCORING progress (D1-A): the batch answered
                    // them, the answer is `None`.
                    for one in chunk.iter() {
                        for _position in one.2.iter() {
                            resolved = resolved + 1;
                            report(resolved, total);
                        }
                    }
                    continue;
                }
                Ok(vectors) => {
                    let mut held = self.cache_guard();
                    for (one, vector) in chunk.iter().zip(vectors.into_iter()) {
                        let answer = self.best(&vector);
                        for position in one.2.iter() {
                            answers[*position] = answer.to_owned();
                            resolved = resolved + 1;
                            report(resolved, total);
                        }
                        // Only the tree's OWN width belongs in the sidecar:
                        // a foreign width would be a poisoned entry.
                        if cached && vector.len() == self.tree_dim {
                            held.insert(one.0.to_string(), vector.to_vec());
                        }
                    }
                }
            }
        }
        return answers;
    }

    /// The full atomic rewrite of decision 10: the WHOLE sidecar, through
    /// [`super::fs_atomic`] (the single owner of atomicity), and ONLY when
    /// this command encoded something. A cache-free classifier (no path) or
    /// a clean one (no miss) writes not one byte; the failure of a write is
    /// the plain text the caller warns and continues with.
    fn persist_cache(&self) -> Result<(), String> {
        let path = match &self.cache_path {
            None => {
                return Ok(());
            }
            Some(held) => held,
        };
        let rendered = {
            let held = self.cache_guard();
            if !held.is_dirty() {
                return Ok(());
            }
            held.render()
        };
        match fs_atomic::write_atomic(path, rendered.as_str()) {
            Err(reason) => {
                return Err(cache_write_text(&reason));
            }
            Ok(_) => {}
        }
        self.cache_guard().mark_saved();
        return Ok(());
    }
}

impl Classifier {
    /// The best `(path, score)` of `vector` over the tree embeddings: the
    /// dot-product scan (the embeddings are L2-normalized, so the DOT
    /// PRODUCT is the cosine) shared by [`CategoryScorer::score`] and
    /// [`CategoryScorer::score_batch`] — NaN collapses to `0.0` rather than
    /// poisoning the comparison, and a tie keeps the FIRST walk order.
    fn best(&self, vector: &[f32]) -> Option<(String, f64)> {
        let mut best: Option<(String, f64)> = None;
        for (path, embedding) in self.embeddings.iter() {
            let mut cosine: f64 = 0.0;
            for (column, value) in vector.iter().enumerate() {
                if column < embedding.len() {
                    cosine += f64::from(*value) * f64::from(embedding[column]);
                }
            }
            if cosine.is_nan() {
                // Candle arithmetic that overflowed into NaN must not
                // poison the comparison: 0.0 treats it (T5's edge case).
                cosine = 0.0;
            }
            match &best {
                None => {
                    best = Some((path.to_string(), cosine));
                }
                Some((_known, known_score)) => {
                    if cosine > *known_score {
                        best = Some((path.to_string(), cosine));
                    }
                }
            }
        }
        return best;
    }
}

/// The configured model of `config` that is ON (D17): the registry id, or
/// [`None`] when the configuration names no model — the caller then leaves
/// the view rules-and-overrides-only, and NOTHING here resolves the id
/// against the registry (D24 lives in [`super::model_registry`], the load
/// failure of an uncached id is the warn-and-continue text of the caller).
pub fn enabled(config: &ClassifierConfig) -> Option<String> {
    return config.model.to_owned();
}

/// The plain text of a sidecar write failure (decision 10's warning): the
/// sidecar is regenerable machine state, so the complaint is a warning that
/// costs the NEXT run its encoding time, never a refused command.
fn cache_write_text(reason: &fs_atomic::WriteError) -> String {
    match reason {
        fs_atomic::WriteError::DirectoryRejected(path, _kind, message) => {
            return format!(
                "the cache directory [{}] could not be reached: {message}",
                path.display()
            );
        }
        fs_atomic::WriteError::PreviousUnreadable(path, _kind, message) => {
            return format!(
                "the cache file [{}] could not be read to be replaced: {message}",
                path.display()
            );
        }
        fs_atomic::WriteError::TempWriteFailed(path, _kind, message) => {
            return format!(
                "the cache temporary file [{}] could not be written: {message}",
                path.display()
            );
        }
        fs_atomic::WriteError::BackupWriteFailed(path, _kind, message) => {
            return format!(
                "the cache backup [{}] could not be written: {message}",
                path.display()
            );
        }
        fs_atomic::WriteError::RenameFailed(path, _kind, message) => {
            return format!(
                "the cache file [{}] could not be renamed into place: {message}",
                path.display()
            );
        }
    }
}

/// Every node path of `tree`, roots first in file order, each node before
/// its children, children in file order — the walk
/// [`super::view`] and the analysis both display, and the order whose FIRST
/// hit a score tie keeps.
fn every_path(tree: &category::Tree) -> Vec<String> {
    let mut paths = Vec::<String>::new();
    let mut pending = Vec::<String>::new();
    for root in category::roots(tree).into_iter().rev() {
        pending.push(root);
    }
    while let Some(name) = pending.pop() {
        let position = name.find(":");
        let tail = match position {
            None => name.as_str(),
            Some(at) => &name[(at + 1)..],
        };
        let children = category::children(tree, tail);
        // Children push back ONTO the pending stack, reversed, so the walk
        // visits them in file order.
        for child in children.into_iter().rev() {
            pending.push(format!("{name}:{child}"));
        }
        paths.push(name);
    }
    return paths;
}

// ============================================================================
// Tests: a stub encoder and a stub scorer — no model file, no candle. The
// REAL model is pinned by the ignored test at the END of this module.
// ============================================================================

#[cfg(test)]
const SCRATCH_PARENT: &str = "test-scratch-category-classifier";

/// The scratch root of one test process: the `p<pid>` segment no other
/// concurrent `cargo test` run of this workspace (GitHub issue #11) can
/// name, below this module's OWN parent.
#[cfg(test)]
fn scratch_root() -> std::path::PathBuf {
    return std::path::PathBuf::from(SCRATCH_PARENT).join(format!("p{}", std::process::id()));
}

/// Sweep this module's scratch parent down to the `p<pid>` segments of
/// processes that are gone (crash-residue reclaim, GitHub issue #11 cycle-2
/// review): only an entry whose WHOLE name is `p<digits>` whose `/proc/<pid>`
/// entry is gone gets removed; if `/proc` cannot be read, nothing is removed.
#[cfg(test)]
fn sweep_dead_scratch_segments() {
    match std::fs::metadata("/proc") {
        Err(_) => return,
        Ok(_) => {}
    }
    let siblings: Vec<std::path::PathBuf> =
        match std::fs::read_dir(std::path::PathBuf::from(SCRATCH_PARENT)) {
            Err(_) => return,
            Ok(entries) => {
                let mut paths = Vec::<std::path::PathBuf>::new();
                for entry in entries {
                    match entry {
                        Err(_) => {}
                        Ok(one) => paths.push(one.path()),
                    }
                }
                paths
            }
        };
    for path in siblings.into_iter() {
        let name = match path.file_name() {
            None => continue,
            Some(given) => given.to_string_lossy().to_string(),
        };
        let digits = match name.strip_prefix("p") {
            None => continue,
            Some(rest) => rest,
        };
        if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let pid = match digits.parse::<u32>() {
            Err(_) => continue,
            Ok(number) => number,
        };
        if pid == std::process::id() {
            continue;
        }
        match std::fs::metadata(format!("/proc/{pid}")) {
            Ok(_) => continue,
            Err(_) => {}
        }
        match std::fs::remove_dir_all(&path) {
            Err(_) => {}
            Ok(_) => {}
        }
    }
}

/// Create `dir` with every missing segment above it, bounded-retrying and
/// verifying the leaf after EVERY attempt (the GitHub-issue-#11 shape every
/// technical module of this repo carries).
#[cfg(test)]
fn create_scratch_dir(dir: &std::path::Path) {
    sweep_dead_scratch_segments();
    let mut tries: u64 = 0;
    while tries < 5 {
        match std::fs::create_dir_all(dir) {
            Err(_) => {}
            Ok(_) => {}
        }
        if dir.is_dir() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        tries += 1;
    }
    panic!(
        "cannot create the scratch directory of a category-classifier test after 5 attempts: {}",
        dir.display()
    );
}

/// The scratch directory of one test, below the test's working directory.
#[cfg(test)]
fn scratch_dir(name: &str) -> std::path::PathBuf {
    let dir = scratch_root().join(name).to_path_buf();
    match std::fs::exists(&dir) {
        Ok(true) => match std::fs::remove_dir_all(&dir) {
            Err(_) => {}
            Ok(_) => {}
        },
        Ok(false) => {}
        Err(_) => {}
    }
    create_scratch_dir(&dir);
    return dir;
}

/// Remove `dir` and everything below it, then this module's own root and
/// parent (best effort while siblings run).
#[cfg(test)]
fn remove_scratch(dir: std::path::PathBuf) {
    let mut pending = Vec::<std::path::PathBuf>::new();
    let mut visited = Vec::<std::path::PathBuf>::new();
    pending.push(dir);
    while !pending.is_empty() {
        let current = pending.pop().unwrap();
        visited.push(current.to_path_buf());
        match std::fs::read_dir(&current) {
            Err(_) => {}
            Ok(entries) => {
                for entry in entries {
                    let path = entry.unwrap().path();
                    if path.is_dir() {
                        pending.push(path.to_path_buf());
                        continue;
                    }
                    match std::fs::remove_file(&path) {
                        Err(_) => {}
                        Ok(_) => {}
                    }
                }
            }
        }
    }
    let mut index = visited.len();
    while index > 0 {
        index = index - 1;
        match std::fs::remove_dir(&visited[index]) {
            Err(_) => {}
            Ok(_) => {}
        }
    }
    match std::fs::remove_dir(scratch_root()) {
        Err(_) => {}
        Ok(_) => {}
    }
    match std::fs::remove_dir(std::path::PathBuf::from(SCRATCH_PARENT)) {
        Err(_) => {}
        Ok(_) => {}
    }
}

/// The category fixture of `category.rs` / `view.rs`: twelve nodes, three
/// roots, the fixture every other module scores against.
#[cfg(test)]
fn fixture_tree() -> category::Tree {
    let text = "# columns: parent;name\n\
        ;food\n\
        ;finance\n\
        ;leisure\n\
        food;supermarket\n\
        food;restaurant\n\
        finance;income\n\
        finance;expense\n\
        expense;transport\n\
        expense;utilities\n\
        leisure;books\n\
        leisure;games\n";
    match category::from_csv(text) {
        Err(reason) => {
            panic!("the category-classifier fixture does not build a tree: {reason:?}");
        }
        Ok(tree) => {
            return tree;
        }
    }
}

/// The stub encoder: a fixed table `text → vector`, RECORDING every text it
/// was asked for. A text off the table embeds as the all-zero vector. The
/// batch side (T2's tests) RECORDS every chunk it is asked for and mimics
/// the trait's DEFAULT body exactly — one `encode_text` per text — so the
/// chunk CALLS and the per-text CALLS are both countable; [`StubEncoder::new_failing`]
/// hands the refusal of a whole batch.
#[cfg(test)]
struct StubEncoder {
    table: Vec<(String, Vec<f32>)>,
    asked: std::sync::Mutex<Vec<String>>,
    batches: std::sync::Mutex<Vec<Vec<String>>>,
    fail_batch: bool,
}

#[cfg(test)]
impl StubEncoder {
    fn new(table: Vec<(String, Vec<f32>)>) -> StubEncoder {
        return StubEncoder {
            table: table,
            asked: std::sync::Mutex::new(Vec::<String>::new()),
            batches: std::sync::Mutex::new(Vec::<Vec<String>>::new()),
            fail_batch: false,
        };
    }

    /// The stub that REFUSES every batch call with an error, keeping its
    /// one-at-a-time path working — the shape of an encoder whose chunked
    /// forward fails.
    fn new_failing(table: Vec<(String, Vec<f32>)>) -> StubEncoder {
        let mut stub = StubEncoder::new(table);
        stub.fail_batch = true;
        return stub;
    }

    fn asked_texts(&self) -> Vec<String> {
        let guard = match self.asked.lock() {
            Err(poisoned) => poisoned.into_inner(),
            Ok(guard) => guard,
        };
        return guard.to_vec();
    }

    /// The sizes of the batches `encode_batch` was asked for, in the order
    /// asked — the chunk SPLIT the tests count.
    fn batch_sizes(&self) -> Vec<usize> {
        return self.batch_texts().iter().map(|one| one.len()).collect();
    }

    /// The whole texts of every batch `encode_batch` was asked for, in the
    /// order asked.
    fn batch_texts(&self) -> Vec<Vec<String>> {
        let guard = match self.batches.lock() {
            Err(poisoned) => poisoned.into_inner(),
            Ok(guard) => guard,
        };
        return guard.to_vec();
    }
}

#[cfg(test)]
impl EncoderLike for StubEncoder {
    fn encode_text(&self, text: &str) -> Result<Vec<f32>, String> {
        match self.asked.lock() {
            Err(guard) => guard.into_inner().push(text.to_string()),
            Ok(mut guard) => guard.push(text.to_string()),
        }
        for (known, vector) in self.table.iter() {
            if known == text {
                return Ok(vector.to_vec());
            }
        }
        return Ok(vec![0.0f32; 1]);
    }

    /// The counting batch of T2's tests: every chunk is RECORDED, then the
    /// very body the trait's DEFAULT answers runs on — one `encode_text`
    /// call per text, in the order asked — so the per-text asks of the
    /// default path stay visible. A `new_failing` stub refuses every batch.
    fn encode_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        let chunk: Vec<String> = texts.iter().map(|one| one.to_string()).collect();
        match self.batches.lock() {
            Err(poisoned) => poisoned.into_inner().push(chunk),
            Ok(mut guard) => guard.push(chunk),
        }
        if self.fail_batch {
            return Err("the stub refuses every batch it is asked for".to_string());
        }
        return texts
            .iter()
            .map(|one| self.encode_text(one))
            .collect::<Result<Vec<Vec<f32>>, String>>();
    }
}

/// The unit vector of position `index` — the deterministic embedding the
/// stub gives the `index`-th category text.
#[cfg(test)]
fn unit(index: usize) -> Vec<f32> {
    let mut vector = vec![0.0f32; 16];
    vector[index] = 1.0;
    return vector;
}

/// The category texts of the fixture tree, in the walk order the classifier
/// embeds them in: joined by single spaces, roots in file order, each node
/// before its children.
#[cfg(test)]
fn fixture_category_texts() -> Vec<String> {
    return vec![
        "food".to_string(),
        "food supermarket".to_string(),
        "food restaurant".to_string(),
        "finance".to_string(),
        "finance income".to_string(),
        "finance expense".to_string(),
        "finance expense transport".to_string(),
        "finance expense utilities".to_string(),
        "leisure".to_string(),
        "leisure books".to_string(),
        "leisure games".to_string(),
    ];
}

#[test]
fn classifier_load_scores_every_tree_node() {
    // The seam test of T5's brief: EVERY tree node is embedded ONCE at load,
    // with the colon-path segments joined by single SPACES (a root is its own
    // name), and every node is a score candidate afterwards.
    let stub = std::sync::Arc::new(StubEncoder::new(Vec::<(String, Vec<f32>)>::new()));
    let tree = fixture_tree();
    let stub_classifier = match Classifier::with_encoder(
        stub.clone(),
        &tree,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the stub classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    assert!(stub_classifier.embeddings.len() == 11);
    assert!(stub.asked_texts() == fixture_category_texts());
    // Every node is a candidate: the stub's unit vectors make the DEEPEST
    // node the query's own twin, and every other node scores 0.0 — so a
    // query aimed at EACH node names exactly that node.
    let table: Vec<(String, Vec<f32>)> = fixture_category_texts()
        .into_iter()
        .enumerate()
        .map(|(index, text)| (text, unit(index)))
        .collect();
    let aimed = std::sync::Arc::new(StubEncoder::new(table.clone()));
    let aimed_classifier =
        match Classifier::with_encoder(aimed.clone(), &tree, &mut |_done: usize, _total: usize| {})
        {
            Err(reason) => {
                panic!("the aimed stub classifier should load: {reason}");
            }
            Ok(held) => held,
        };
    // (the walk covers every node; the candidate count is pinned at the end)
    // The node paths in the SAME walk order the embeddings sit in.
    let paths: Vec<String> = vec![
        "food",
        "food:supermarket",
        "food:restaurant",
        "finance",
        "finance:income",
        "finance:expense",
        "finance:expense:transport",
        "finance:expense:utilities",
        "leisure",
        "leisure:books",
        "leisure:games",
    ]
    .into_iter()
    .map(|one| one.to_string())
    .collect();
    for (index, path) in paths.iter().enumerate() {
        // Query text the encoder maps to the SAME unit vector as the
        // embedded category text of `index`.
        let query = format!("query-{index}");
        let mut aimed_table = table.clone();
        aimed_table.push((query.clone(), unit(index)));
        let one_encoder = std::sync::Arc::new(StubEncoder::new(aimed_table));
        let one_classifier = match Classifier::with_encoder(
            one_encoder,
            &tree,
            &mut |_done: usize, _total: usize| {},
        ) {
            Err(reason) => {
                panic!("the aimed stub classifier should load: {reason}");
            }
            Ok(held) => held,
        };
        match one_classifier.score(&query) {
            None => {
                panic!("the node [{path}] is a score candidate");
            }
            Some((found, score)) => {
                assert!(
                    found == *path,
                    "the query aimed at unit [{index}] scores the node [{path}], not [{found}]"
                );
                assert!(score > 0.5, "the aimed cosine is a perfect 1.0: {score}");
            }
        }
    }
    // The aimed classifier itself has the SAME eleven candidates the plain
    // classifier built (the walk covers every node of the fixture tree).
    assert!(aimed_classifier.embeddings.len() == 11);
}

/// The stub encoder that REFUSES one exact text's `encode_text` (a
/// per-node encode failure of the TREE, not a refused batch) and records
/// every other text it embedded through its inner [`StubEncoder`].
#[cfg(test)]
struct FailingNodeEncoder {
    fail_on: String,
    inner: std::sync::Arc<StubEncoder>,
}

#[cfg(test)]
impl EncoderLike for FailingNodeEncoder {
    fn encode_text(&self, text: &str) -> Result<Vec<f32>, String> {
        if text == self.fail_on {
            return Err("the stub refuses this node".to_string());
        }
        return self.inner.encode_text(text);
    }
}

#[test]
fn classifier_load_reports_every_tree_node_and_stays_partial_on_failure() {
    // Issue #21 (D10-B): `on_node` hears `(done, total)` once per encoded
    // tree node, `total` the WHOLE walk count fixed BEFORE the first encode,
    // in the very walk order of `fixture_category_texts()`. A node whose
    // encode REFUSES aborts the load as ever — the reported events stay
    // PARTIAL, the last one being the last node that succeeded.
    let tree = fixture_tree();
    let stub = std::sync::Arc::new(StubEncoder::new(Vec::<(String, Vec<f32>)>::new()));
    let mut reported = Vec::<(usize, usize)>::new();
    let classifier = match Classifier::with_encoder(stub.clone(), &tree, &mut |done, total| {
        reported.push((done, total));
    }) {
        Err(reason) => {
            panic!("the stub classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    assert!(classifier.embeddings.len() == 11);
    let expected: Vec<(usize, usize)> = (1usize..=11).map(|one| (one, 11)).collect();
    assert!(
        reported == expected,
        "the tree nodes report (1..=11, 11) in walk order: {reported:?}"
    );
    // The EMPTY tree: total 0, NO events at all.
    let empty = match category::from_csv("") {
        Err(reason) => {
            panic!("the empty category text builds an empty tree: {reason:?}");
        }
        Ok(tree) => tree,
    };
    let stub_empty = std::sync::Arc::new(StubEncoder::new(Vec::<(String, Vec<f32>)>::new()));
    let mut empty_reported = Vec::<(usize, usize)>::new();
    match Classifier::with_encoder(stub_empty, &empty, &mut |done, total| {
        empty_reported.push((done, total));
    }) {
        Err(reason) => {
            panic!("the empty classifier should load: {reason}");
        }
        Ok(_held) => {}
    }
    assert!(empty_reported.is_empty(), "an empty tree reports nothing");
    // The REFUSING node: the events stop AT the node before the refusing
    // one, and the load's error text is unchanged.
    let failing = std::sync::Arc::new(FailingNodeEncoder {
        fail_on: "finance income".to_string(),
        inner: std::sync::Arc::new(StubEncoder::new(Vec::<(String, Vec<f32>)>::new())),
    });
    let mut partial = Vec::<(usize, usize)>::new();
    match Classifier::with_encoder(failing, &tree, &mut |done, total| {
        partial.push((done, total));
    }) {
        Ok(_held) => {
            panic!("the refusing node must abort the load");
        }
        Err(reason) => {
            assert!(
                reason.contains("finance:income"),
                "the refusal names the node: [{reason}]"
            );
        }
    }
    // Walk order: "finance income" is the FIFTH node (1-based), so the four
    // that succeeded reported (1..=4, 11) and the fifth never was.
    let expected: Vec<(usize, usize)> = (1usize..=4).map(|one| (one, 11)).collect();
    assert!(
        partial == expected,
        "the events stop at the refusing node: {partial:?}"
    );
}

#[test]
fn score_batch_reports_every_resolved_position_honour_by_honour() {
    // Issue #21 (D1-A): the `report` callback hears `(done, total)` once per
    // RESOLVED position — resolution, not success. CACHE HITS resolve without
    // reaching the encoder and still report; a REFUSED chunk's positions are
    // resolved (`None` answers) and still report; a DUPLICATE text shares one
    // encode but reports per position. `total` is `texts.len()` throughout.
    let tree = fixture_tree();
    let scratch = scratch_dir("score_batch_reports_positions");
    // (a) The CACHE-HIT-ONLY case: the sidecar answers every text, ZERO
    // `encode_batch` asks, and the scoring phase still sees N events.
    let first = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let warmed = match Classifier::with_encoder_cached(
        first.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the caching classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    match warmed
        .score_batch(
            cache_query_texts().as_slice(),
            &mut |_d: usize, _t: usize| {},
        )
        .len()
    {
        2 => {}
        other => {
            panic!("two texts, two answers: {other}");
        }
    }
    match warmed.persist_cache() {
        Err(reason) => {
            panic!("the sidecar should be written: {reason}");
        }
        Ok(()) => {}
    }
    let second = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let reread = match Classifier::with_encoder_cached(
        second.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the second classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let mut hits = Vec::<(usize, usize)>::new();
    let answers = reread.score_batch(cache_query_texts().as_slice(), &mut |done, total| {
        hits.push((done, total));
    });
    assert!(
        answers.iter().all(|one| one.is_some()),
        "the cached texts are answered"
    );
    assert!(
        second.batch_texts().is_empty(),
        "the cache answered WITHOUT an encode_batch: {:?}",
        second.batch_texts()
    );
    assert!(
        hits == vec![(1, 2), (2, 2)],
        "cache hits still report per position: {hits:?}"
    );
    // (b) The REFUSED CHUNK: a chunk the encoder refuses resolves every one
    // of its positions at `None` — the positions still report, exactly once.
    let failing = std::sync::Arc::new(StubEncoder::new_failing(aimed_table()));
    let refusing =
        match Classifier::with_encoder(failing, &tree, &mut |_done: usize, _total: usize| {}) {
            Err(reason) => {
                panic!("the refusing-batch classifier should load: {reason}");
            }
            Ok(held) => held,
        };
    let mut refused = Vec::<(usize, usize)>::new();
    let answers = refusing.score_batch(cache_query_texts().as_slice(), &mut |done, total| {
        refused.push((done, total));
    });
    assert!(
        answers.iter().all(|one| one.is_none()),
        "the refused chunk answers `None` at every position"
    );
    assert!(
        refused == vec![(1, 2), (2, 2)],
        "the refused positions resolve and report once each: {refused:?}"
    );
    // (c) The DUPLICATE text: ONE encode per key (dedup is cache-owned and
    // the cache-free classifier dedups by position), but EVERY position
    // reports.
    let plain_tree = fixture_tree();
    let dup_stub = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let dup = match Classifier::with_encoder(
        dup_stub,
        &plain_tree,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the duplicate classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let twice = vec!["query-0".to_string(), "query-0".to_string()];
    let mut doubled = Vec::<(usize, usize)>::new();
    let answers = dup.score_batch(twice.as_slice(), &mut |done, total| {
        doubled.push((done, total));
    });
    assert!(answers.len() == 2 && answers[0].is_some() && answers[1].is_some());
    assert!(
        doubled == vec![(1, 2), (2, 2)],
        "a duplicate text reports every position it occupies: {doubled:?}"
    );
    remove_scratch(scratch);
}

#[test]
fn empty_tree_and_empty_text_score_nothing() {
    // T5's edge cases: an empty tree scores NOTHING (no candidate), and so
    // does an empty or blank text (no panic, no zero-vector search).
    let stub = std::sync::Arc::new(StubEncoder::new(Vec::<(String, Vec<f32>)>::new()));
    let empty = match category::from_csv("") {
        Err(reason) => {
            panic!("the empty category text builds an empty tree: {reason:?}");
        }
        Ok(tree) => tree,
    };
    let classifier =
        match Classifier::with_encoder(stub.clone(), &empty, &mut |_done: usize, _total: usize| {})
        {
            Err(reason) => {
                panic!("the empty classifier should load: {reason}");
            }
            Ok(held) => held,
        };
    assert!(classifier.score("REWE MARKT 12").is_none());
    // A tree WITH nodes, but a blank query.
    let fixture = fixture_tree();
    let loaded = match Classifier::with_encoder(
        stub.clone(),
        &fixture,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the fixture classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    assert!(loaded.score("").is_none());
    assert!(loaded.score("   ").is_none());
}

#[test]
fn an_off_by_construction_model_id_stays_the_plain_text_refusal() {
    // D17's ON edge: the id is what it is, and the load reads `models/<id>`
    // WITHOUT the registry — a missing cache directory is the warn-and-
    // continue text, never a download, never a panic.
    let scratch = scratch_dir("off_by_model_refusal");
    let tree = fixture_tree();
    match Classifier::load(
        &scratch,
        "some/in-registry-but-never-cached",
        &tree,
        &mut |_done: usize, _total: usize| {},
    ) {
        Ok(_) => {
            remove_scratch(scratch);
            panic!("a cache that is NOT there must not load");
        }
        Err(reason) => {
            assert!(
                reason.contains("some/in-registry-but-never-cached"),
                "the refusal names the id's cache directory: [{reason}]"
            );
        }
    }
    remove_scratch(scratch);
}

#[test]
fn the_seam_batches_the_very_vectors_it_ones_at_a_time() {
    // Issue #20's DEFAULTED batch method: an implementor that offers no batch
    // of its own (the stub here) gets exactly one `encode_text` call per
    // text, in the order asked, with the very same vectors — and the empty
    // batch is the empty answer, never an error.
    let table: Vec<(String, Vec<f32>)> = vec![
        ("REWE MARKT".to_string(), vec![1.0f32, 0.0]),
        ("S-BAHN MONATSKARTE".to_string(), vec![0.0f32, 1.0]),
    ];
    let stub = StubEncoder::new(table);
    let asked: [&str; 3] = ["REWE MARKT", "S-BAHN MONATSKARTE", "not on the table"];
    let batched = match stub.encode_batch(asked.as_slice()) {
        Err(reason) => {
            panic!("the stub batch should work: {reason}");
        }
        Ok(vectors) => vectors,
    };
    let mut singly: Vec<Vec<f32>> = Vec::new();
    for text in asked.iter() {
        match stub.encode_text(text) {
            Err(reason) => {
                panic!("the stub single path should work: {reason}");
            }
            Ok(vector) => singly.push(vector),
        }
    }
    assert!(
        batched == singly,
        "the default batch answers what the texts answer one at a time: {batched:?} versus {singly:?}"
    );
    assert!(
        batched.len() == 3 && batched[2] == vec![0.0f32; 1],
        "a text off the table still embeds as the zero vector through the batch"
    );
    // The default path asks the encoder ONE text at a time: the batch of
    // three is six asks (the batch's three, then the single three).
    assert!(
        stub.asked_texts()
            == vec![
                "REWE MARKT".to_string(),
                "S-BAHN MONATSKARTE".to_string(),
                "not on the table".to_string(),
                "REWE MARKT".to_string(),
                "S-BAHN MONATSKARTE".to_string(),
                "not on the table".to_string()
            ],
        "the default batch is one ask per text: {:?}",
        stub.asked_texts()
    );
    match stub.encode_batch(&[]) {
        Err(reason) => {
            panic!("the empty batch is the empty answer, not [{reason}]");
        }
        Ok(vectors) => {
            assert!(vectors.is_empty(), "the empty batch answers nothing");
        }
    }
}

#[test]
fn score_batch_of_a_hundred_texts_asks_two_chunks() {
    // T2's batch fast path at the CLASSIFIER: 100 non-empty texts are
    // exactly TWO `encode_batch` calls, 64 + 36 (decision 6 pins the
    // chunk at 64), exactly 64 texts are exactly ONE call, a duplicate
    // text is encoded TWICE (dedup is T3's job, not here), and every
    // position answers what `score` answers for that very text.
    let tree = fixture_tree();
    let mut table: Vec<(String, Vec<f32>)> = fixture_category_texts()
        .into_iter()
        .enumerate()
        .map(|(index, text)| (text, unit(index)))
        .collect();
    // One hundred query texts, the i-th aimed at the walk node `i % 11`.
    for number in 0..100 {
        table.push((format!("query-{number}"), unit(number % 11)));
    }
    let paths: Vec<String> = vec![
        "food",
        "food:supermarket",
        "food:restaurant",
        "finance",
        "finance:income",
        "finance:expense",
        "finance:expense:transport",
        "finance:expense:utilities",
        "leisure",
        "leisure:books",
        "leisure:games",
    ]
    .into_iter()
    .map(|one| one.to_string())
    .collect();
    assert!(
        SCORE_BATCH_CHUNK == 64,
        "decision 6 fixes the batch chunk at 64"
    );
    let stub = std::sync::Arc::new(StubEncoder::new(table.clone()));
    let classifier = match Classifier::with_encoder(
        stub.clone(),
        &tree,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the stub classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let texts: Vec<String> = (0..100).map(|number| format!("query-{number}")).collect();
    let answers = classifier.score_batch(texts.as_slice(), &mut |_done: usize, _total: usize| {});
    assert!(
        stub.batch_sizes() == vec![64, 36],
        "one hundred texts are TWO encoder calls, 64 + 36: {:?}",
        stub.batch_sizes()
    );
    assert!(answers.len() == 100, "one answer per text");
    for (number, answer) in answers.iter().enumerate() {
        match answer {
            None => {
                panic!("text [query-{number}] is scored");
            }
            Some((path, score)) => {
                assert!(
                    *path == paths[number % 11] && *score > 0.5,
                    "text [query-{number}] answers [{path}] at {score}, \
                    expected the aimed node [{}]",
                    paths[number % 11]
                );
            }
        }
    }
    // EXACTLY 64 texts are exactly ONE chunk call — the boundary.
    let boundary_stub = std::sync::Arc::new(StubEncoder::new(table.clone()));
    let boundary = match Classifier::with_encoder(
        boundary_stub.clone(),
        &tree,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the boundary stub classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let sixty_four: Vec<String> = (0..64).map(|number| format!("query-{number}")).collect();
    boundary.score_batch(sixty_four.as_slice(), &mut |_done: usize, _total: usize| {});
    assert!(
        boundary_stub.batch_sizes() == vec![64],
        "sixty-four texts are ONE encoder call: {:?}",
        boundary_stub.batch_sizes()
    );
    // A DUPLICATE text is encoded TWICE — no dedup before T3.
    let duplicate_stub = std::sync::Arc::new(StubEncoder::new(table.clone()));
    let duplicate = match Classifier::with_encoder(
        duplicate_stub.clone(),
        &tree,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the duplicate stub classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let twice = vec!["query-0".to_string(), "query-0".to_string()];
    let answers = duplicate.score_batch(twice.as_slice(), &mut |_done: usize, _total: usize| {});
    assert!(
        duplicate_stub.batch_texts() == vec![vec!["query-0".to_string(), "query-0".to_string()]],
        "the duplicate text reaches the encoder twice: {:?}",
        duplicate_stub.batch_texts()
    );
    assert!(
        answers.len() == 2 && answers[0].is_some() && answers[1].is_some(),
        "both occurrences of the duplicate text are scored"
    );
}

#[test]
fn score_batch_keeps_empty_positions_and_refused_chunks_at_none() {
    // T2's edge cases at the batch fast path: an EMPTY (or blank) text
    // inside a batch answers `None` at ITS position and never reaches the
    // encoder, and a chunk the encoder refuses answers `None` for EVERY
    // text of that chunk — the same voice as `score`'s encoder-error
    // `None`. Neither shifts any other position.
    let tree = fixture_tree();
    let mut table: Vec<(String, Vec<f32>)> = fixture_category_texts()
        .into_iter()
        .enumerate()
        .map(|(index, text)| (text, unit(index)))
        .collect();
    table.push(("query-0".to_string(), unit(1))); // aimed at food:supermarket
    table.push(("query-1".to_string(), unit(4))); // aimed at finance:income
    let stub = std::sync::Arc::new(StubEncoder::new(table.clone()));
    let classifier = match Classifier::with_encoder(
        stub.clone(),
        &tree,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the stub classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let texts = vec![
        "query-0".to_string(),
        "".to_string(),
        "   ".to_string(),
        "query-1".to_string(),
    ];
    let answers = classifier.score_batch(texts.as_slice(), &mut |_done: usize, _total: usize| {});
    assert!(
        stub.batch_texts() == vec![vec!["query-0".to_string(), "query-1".to_string()]],
        "the encoder sees ONLY the two non-empty texts: {:?}",
        stub.batch_texts()
    );
    match (&answers[0], &answers[1], &answers[2], &answers[3]) {
        (Some((before, _)), None, None, Some((after, _))) => {
            assert!(
                before == "food:supermarket" && after == "finance:income",
                "the positions answer their OWN texts: [{before}] versus [{after}]"
            );
        }
        other => {
            panic!("the empty positions answer None, the others do NOT: {other:?}");
        }
    }
    // A chunk the ENCODER refuses answers `None` for every one of its
    // texts — and only the batch side fails: `score` still answers.
    let failing = std::sync::Arc::new(StubEncoder::new_failing(table));
    let failing_classifier = match Classifier::with_encoder(
        failing.clone(),
        &tree,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the refusing-batch classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let answers =
        failing_classifier.score_batch(texts.as_slice(), &mut |_done: usize, _total: usize| {});
    assert!(
        answers.len() == texts.len() && answers.iter().all(|one| one.is_none()),
        "the refused chunk leaves every one of its texts without a score"
    );
    assert!(
        failing_classifier.score("query-0").is_some(),
        "only the batch call is refused, `score` still answers"
    );
}

#[test]
fn enabled_names_the_configured_model_or_nothing() {
    // D17: the CONFIG decides — the classifier module only reads the id.
    let off = crate::technical::transport_cfg::ClassifierConfig {
        model: None,
        threshold: crate::technical::transport_cfg::DEFAULT_THRESHOLD,
    };
    assert!(enabled(&off).is_none());
    let on = crate::technical::transport_cfg::ClassifierConfig {
        model: Some("a/registry-id".to_string()),
        threshold: crate::technical::transport_cfg::DEFAULT_THRESHOLD,
    };
    assert!(enabled(&on) == Some("a/registry-id".to_string()));
}

/// The stub encoder that offers NO batch of its own: every ask lands in the
/// trait's DEFAULT [`EncoderLike::encode_batch`] body, which the counting
/// [`StubEncoder::encode_batch`] override otherwise shadows (the T2 review's
/// carry-over). The delegation keeps the per-text asks of the DEFAULT body
/// countable — and the batch recorder stays EMPTY, which is the proof that
/// the default body ran.
#[cfg(test)]
struct DefaultBatchEncoder {
    inner: std::sync::Arc<StubEncoder>,
}

#[cfg(test)]
impl EncoderLike for DefaultBatchEncoder {
    fn encode_text(&self, text: &str) -> Result<Vec<f32>, String> {
        return self.inner.encode_text(text);
    }
}

/// The aimed table of the cache tests: every fixture category text and the
/// two query texts, each mapped to the unit vector of its walk index.
#[cfg(test)]
fn aimed_table() -> Vec<(String, Vec<f32>)> {
    let mut table: Vec<(String, Vec<f32>)> = fixture_category_texts()
        .into_iter()
        .enumerate()
        .map(|(index, text)| (text, unit(index)))
        .collect();
    // query-0 → the node of index 1, query-1 → the node of index 4.
    table.push(("query-0".to_string(), unit(1)));
    table.push(("query-1".to_string(), unit(4)));
    return table;
}

/// The two texts every cache test scores, and the node paths they aim at.
#[cfg(test)]
fn cache_query_texts() -> Vec<String> {
    return vec!["query-0".to_string(), "query-1".to_string()];
}

#[cfg(test)]
fn cache_query_paths() -> Vec<String> {
    return vec!["food:supermarket".to_string(), "finance:income".to_string()];
}

/// Read the sidecar of a scratch store, panicking with the path when it is
/// not there to read.
#[cfg(test)]
fn read_sidecar(scratch: &std::path::Path) -> String {
    let path = classifier_cache::cache_path(scratch);
    match std::fs::read_to_string(&path) {
        Err(reason) => {
            panic!(
                "the sidecar [{}] should be readable: {reason}",
                path.display()
            );
        }
        Ok(held) => held,
    }
}

/// The text of `sidecar` with the `# identity:` stamp replaced by `other`.
#[cfg(test)]
fn restamp(sidecar: &str, other: &str) -> String {
    let mut lines = Vec::<String>::new();
    for line in sidecar.split('\n') {
        match line.strip_prefix("# identity:") {
            None => lines.push(line.to_string()),
            Some(_) => lines.push(format!("# identity: {other}")),
        }
    }
    return lines.join("\n");
}

#[test]
fn the_default_batch_body_still_encodes_one_text_at_a_time() {
    // The seam of the DEFAULT batch body (the T2 review carry-over): an
    // implementor that offers no batch gets the trait's DEFAULT, one text
    // per ask — and the batch recorder of the inner stub never sees a call.
    let tree = fixture_tree();
    let inner = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let wrapper = std::sync::Arc::new(DefaultBatchEncoder {
        inner: inner.to_owned(),
    });
    let classifier =
        match Classifier::with_encoder(wrapper, &tree, &mut |_done: usize, _total: usize| {}) {
            Err(reason) => {
                panic!("the default-batch classifier should load: {reason}");
            }
            Ok(held) => held,
        };
    let answers = classifier.score_batch(
        cache_query_texts().as_slice(),
        &mut |_done: usize, _total: usize| {},
    );
    assert!(
        inner.batch_texts().is_empty(),
        "the DEFAULT body never asks for a batch: {:?}",
        inner.batch_texts()
    );
    // The load asked the eleven tree texts, and the batch asked EACH query
    // separately, in order — the very body T2's stub mimics.
    let mut asked = fixture_category_texts();
    asked.push("query-0".to_string());
    asked.push("query-1".to_string());
    assert!(
        inner.asked_texts() == asked,
        "one ask per text through the DEFAULT body: {:?}",
        inner.asked_texts()
    );
    for (index, answer) in answers.iter().enumerate() {
        match answer {
            None => {
                panic!("the default batch scored nothing at [{index}]");
            }
            Some((path, score)) => {
                assert!(
                    *path == cache_query_paths()[index] && *score > 0.5,
                    "the default batch answers the aimed node: [{path}] at {score}"
                );
            }
        }
    }
}

#[test]
fn a_second_load_encodes_nothing_the_store_already_encoded() {
    // THE point of issue #20 (decision 1): the 32-minute encoding pass
    // happens ONCE per (store, model). The first classifier encodes its
    // queries and persists the sidecar; the SECOND load into the SAME store
    // answers the very same texts with ZERO encoder asks.
    let tree = fixture_tree();
    let scratch = scratch_dir("second_load_encodes_nothing");
    let first = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let classifier = match Classifier::with_encoder_cached(
        first.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the caching classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let before = classifier.score_batch(
        cache_query_texts().as_slice(),
        &mut |_done: usize, _total: usize| {},
    );
    assert!(
        first.batch_sizes() == vec![2],
        "the misses of the first run go to the encoder in ONE batch: {:?}",
        first.batch_sizes()
    );
    match classifier.persist_cache() {
        Err(reason) => {
            panic!("the sidecar should be written: {reason}");
        }
        Ok(()) => {}
    }
    let path = classifier_cache::cache_path(scratch.as_path());
    assert!(
        path.is_file(),
        "decision 3: the sidecar is state/classifier-cache.csv ({} does not exist)",
        path.display()
    );
    // The second load: the tree embeddings are the load's own (never
    // persisted, by design), the QUERY texts are not asked a second time.
    let second = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let reread = match Classifier::with_encoder_cached(
        second.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the second caching classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    assert!(
        second.asked_texts() == fixture_category_texts(),
        "the second load asked ONLY the tree nodes: {:?}",
        second.asked_texts()
    );
    let after = reread.score_batch(
        cache_query_texts().as_slice(),
        &mut |_done: usize, _total: usize| {},
    );
    assert!(
        second.asked_texts() == fixture_category_texts() && second.batch_texts().is_empty(),
        "the cached texts reach neither the encoder nor a batch: {:?} / {:?}",
        second.asked_texts(),
        second.batch_texts()
    );
    assert!(
        after == before,
        "the cached dots are the very scores of the encoded run: {before:?} versus {after:?}"
    );
    remove_scratch(scratch);
}

#[test]
fn a_changed_threshold_needs_not_one_encoding() {
    // Decision 1's WHOLE point: the threshold gates the DOT PRODUCT, and the
    // dot product runs on the cached vectors — the gate itself lives in
    // [`super::view::read_view_with`], so a threshold the user tunes re-dots
    // the SAME sidecar and costs ZERO encodes. Pinned here as the classifier
    // half: a second load answers the identical scores for the identical
    // texts, without ever asking the encoder.
    let tree = fixture_tree();
    let scratch = scratch_dir("changed_threshold_needs_no_encoding");
    let first = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let classifier = match Classifier::with_encoder_cached(
        first.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the caching classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let first_scores = classifier.score_batch(
        cache_query_texts().as_slice(),
        &mut |_done: usize, _total: usize| {},
    );
    match classifier.persist_cache() {
        Err(reason) => {
            panic!("the sidecar should be written: {reason}");
        }
        Ok(()) => {}
    }
    let second = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let reread = match Classifier::with_encoder_cached(
        second.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the second caching classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    // Every threshold the store may configure — the gate takes whatever the
    // classifier answers, so the SAME answers are what a different threshold
    // gates, and zero encodes is what tuning costs.
    for threshold in [0.0f64, 0.4f64, 0.95f64].into_iter() {
        let answers = reread.score_batch(
            cache_query_texts().as_slice(),
            &mut |_done: usize, _total: usize| {},
        );
        assert!(
            answers == first_scores,
            "the gate at [{threshold}] dots the SAME cached vectors: {answers:?}"
        );
    }
    assert!(
        second.asked_texts() == fixture_category_texts() && second.batch_texts().is_empty(),
        "a threshold change re-encodes NOTHING: {:?}",
        second.asked_texts()
    );
    remove_scratch(scratch);
}

#[test]
fn a_changed_tree_encodes_only_its_own_new_node() {
    // Decision 11: no tree hash exists, because a tree edit costs ZERO
    // re-encoding of the transaction texts — the new node is a TREE node,
    // which the load embeds once, and the cached texts are simply dotted
    // against twelve nodes instead of eleven.
    let scratch = scratch_dir("changed_tree_encodes_only_new_node");
    let tree = fixture_tree();
    let first = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let classifier = match Classifier::with_encoder_cached(
        first.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the caching classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    match classifier
        .score_batch(
            cache_query_texts().as_slice(),
            &mut |_done: usize, _total: usize| {},
        )
        .len()
    {
        2 => {}
        other => {
            panic!("two texts, two answers: {other}");
        }
    }
    match classifier.persist_cache() {
        Err(reason) => {
            panic!("the sidecar should be written: {reason}");
        }
        Ok(()) => {}
    }
    // The GROWN tree: one new root beside the fixture's eleven nodes.
    let grown = match category::from_csv(
        "# columns: parent;name\n\
         ;food\n\
         ;finance\n\
         ;leisure\n\
         ;travel\n\
         food;supermarket\n\
         food;restaurant\n\
         finance;income\n\
         finance;expense\n\
         expense;transport\n\
         expense;utilities\n\
         leisure;books\n\
         leisure;games\n",
    ) {
        Err(reason) => {
            panic!("the grown tree builds: {reason:?}");
        }
        Ok(held) => held,
    };
    let second = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let reread = match Classifier::with_encoder_cached(
        second.to_owned(),
        &grown,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the grown-tree classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let mut asked = fixture_category_texts();
    asked.push("travel".to_string());
    assert!(
        second.asked_texts() == asked,
        "the grown load encoded its twelve tree nodes, the NEW one exactly ONCE: {:?}",
        second.asked_texts()
    );
    let answers = reread.score_batch(
        cache_query_texts().as_slice(),
        &mut |_done: usize, _total: usize| {},
    );
    assert!(
        second.asked_texts() == asked && second.batch_texts().is_empty(),
        "the grown tree re-dots the cached texts and encodes NOTHING of them: {:?}",
        second.batch_texts()
    );
    for (index, answer) in answers.iter().enumerate() {
        match answer {
            None => {
                panic!("the grown tree scored nothing at [{index}]");
            }
            Some((path, _)) => {
                assert!(
                    *path == cache_query_paths()[index],
                    "the grown tree still answers the aimed node: [{path}]"
                );
            }
        }
    }
    remove_scratch(scratch);
}

#[test]
fn an_edited_identity_stamp_re_encodes_everything() {
    // Decision 4, seen from the file: hand-edit the stamp and the whole
    // sidecar is IGNORED — every text is a miss, and the rewrite stamps the
    // file with the current model again.
    let tree = fixture_tree();
    let scratch = scratch_dir("edited_identity_stamp_re_encodes");
    let first = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let classifier = match Classifier::with_encoder_cached(
        first.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the caching classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    match classifier
        .score_batch(
            cache_query_texts().as_slice(),
            &mut |_done: usize, _total: usize| {},
        )
        .len()
    {
        2 => {}
        other => {
            panic!("two texts, two answers: {other}");
        }
    }
    match classifier.persist_cache() {
        Err(reason) => {
            panic!("the sidecar should be written: {reason}");
        }
        Ok(()) => {}
    }
    let path = classifier_cache::cache_path(scratch.as_path());
    let sidecar = read_sidecar(scratch.as_path());
    let tampered = restamp(sidecar.as_str(), "f0f0f0f0f0f0f0f0f0f0");
    match std::fs::write(&path, tampered.as_str()) {
        Err(reason) => {
            panic!("the tampered sidecar should be writable: {reason}");
        }
        Ok(()) => {}
    }
    let second = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let reread = match Classifier::with_encoder_cached(
        second.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the re-stamped classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let answers = reread.score_batch(
        cache_query_texts().as_slice(),
        &mut |_done: usize, _total: usize| {},
    );
    assert!(
        second.batch_sizes() == vec![2],
        "a foreign stamp is the WHOLE cache re-encoded: {:?}",
        second.batch_texts()
    );
    for (index, answer) in answers.iter().enumerate() {
        match answer {
            None => {
                panic!("the re-encoded text [{index}] is scored");
            }
            Some((path, _)) => {
                assert!(
                    *path == cache_query_paths()[index],
                    "the re-encoded run scores the very same node: [{path}]"
                );
            }
        }
    }
    // And the rewrite writes the CURRENT stamp back, so a third load is
    // silent again.
    match reread.persist_cache() {
        Err(reason) => {
            panic!("the re-stamped sidecar should be written: {reason}");
        }
        Ok(()) => {}
    }
    let third = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let reread = match Classifier::with_encoder_cached(
        third.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the third classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    match reread
        .score_batch(
            cache_query_texts().as_slice(),
            &mut |_done: usize, _total: usize| {},
        )
        .len()
    {
        2 => {}
        other => {
            panic!("two texts, two answers: {other}");
        }
    }
    assert!(
        third.batch_texts().is_empty(),
        "the rewritten stamp is the current one: {:?}",
        third.batch_texts()
    );
    remove_scratch(scratch);
}

#[test]
fn one_corrupt_row_costs_one_row_and_not_the_sidecar() {
    // Decision 5, seen from the file: hand-write a row nothing wrote and the
    // parse skips IT — the good rows of the same file still answer, and the
    // corrupt text is a miss that re-encodes (and repairs) its row.
    let tree = fixture_tree();
    let scratch = scratch_dir("one_corrupt_row_costs_one_row");
    let first = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let classifier = match Classifier::with_encoder_cached(
        first.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the caching classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    match classifier
        .score_batch(
            cache_query_texts().as_slice(),
            &mut |_done: usize, _total: usize| {},
        )
        .len()
    {
        2 => {}
        other => {
            panic!("two texts, two answers: {other}");
        }
    }
    match classifier.persist_cache() {
        Err(reason) => {
            panic!("the sidecar should be written: {reason}");
        }
        Ok(()) => {}
    }
    let path = classifier_cache::cache_path(scratch.as_path());
    let sidecar = read_sidecar(scratch.as_path());
    let corrupted = format!("{sidecar}this;is;a;corrupt;row\nthis-is-not-hex;2;0.5 -0.25\n");
    match std::fs::write(&path, corrupted.as_str()) {
        Err(reason) => {
            panic!("the corrupted sidecar should be writable: {reason}");
        }
        Ok(()) => {}
    }
    let second = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let reread = match Classifier::with_encoder_cached(
        second.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the classifier reading a corrupt sidecar should load: {reason}");
        }
        Ok(held) => held,
    };
    let answers = reread.score_batch(
        cache_query_texts().as_slice(),
        &mut |_done: usize, _total: usize| {},
    );
    assert!(
        second.batch_texts().is_empty() && second.asked_texts() == fixture_category_texts(),
        "the two good rows survive a corrupt one: {:?}",
        second.asked_texts()
    );
    for (index, answer) in answers.iter().enumerate() {
        match answer {
            None => {
                panic!("the good row [{index}] is answered");
            }
            Some((path, _)) => {
                assert!(
                    *path == cache_query_paths()[index],
                    "the surviving row still scores the aimed node: [{path}]"
                );
            }
        }
    }
    remove_scratch(scratch);
}

#[test]
fn the_sidecar_is_rewritten_atomically_and_only_after_a_miss() {
    // Decision 10: the FULL rewrite through `fs_atomic` (temp + rename, the
    // previous version in `.bak`), and NOTHING written by a command that
    // encoded nothing.
    let tree = fixture_tree();
    let scratch = scratch_dir("sidecar_written_atomically");
    let path = classifier_cache::cache_path(scratch.as_path());
    let backup = format!("{}{}", path.to_string_lossy(), ".bak");
    let backup = std::path::PathBuf::from(backup);
    // RUN 1: one miss, one rewrite — and no `.bak` yet, the file did not
    // exist to keep a version of.
    let first = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let classifier = match Classifier::with_encoder_cached(
        first.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the caching classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    match classifier
        .score_batch(
            vec!["query-0".to_string()].as_slice(),
            &mut |_done: usize, _total: usize| {},
        )
        .len()
    {
        1 => {}
        other => {
            panic!("one text, one answer: {other}");
        }
    }
    match classifier.persist_cache() {
        Err(reason) => {
            panic!("the first rewrite should happen: {reason}");
        }
        Ok(()) => {}
    }
    let run_one = read_sidecar(scratch.as_path());
    assert!(
        run_one.contains(classifier_cache::text_key("query-0").as_str()),
        "the miss of run one is in the file: [{run_one}]"
    );
    assert!(
        !std::path::Path::new(backup.as_path()).exists(),
        "a first rewrite keeps nothing: {} should not exist",
        backup.display()
    );
    // RUN 2: the second miss rewrites the WHOLE file, and the version it
    // replaced survives byte-for-byte in `.bak` (fs_atomic's promise).
    let second = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let reread = match Classifier::with_encoder_cached(
        second.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the second classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    match reread
        .score_batch(
            cache_query_texts().as_slice(),
            &mut |_done: usize, _total: usize| {},
        )
        .len()
    {
        2 => {}
        other => {
            panic!("two texts, two answers: {other}");
        }
    }
    assert!(
        second.batch_sizes() == vec![1],
        "only the SECOND query reached the encoder: {:?}",
        second.batch_texts()
    );
    match reread.persist_cache() {
        Err(reason) => {
            panic!("the second rewrite should happen: {reason}");
        }
        Ok(()) => {}
    }
    let run_two = read_sidecar(scratch.as_path());
    assert!(run_two != run_one, "the second rewrite is a different file");
    assert!(
        run_two.contains(classifier_cache::text_key("query-0").as_str())
            && run_two.contains(classifier_cache::text_key("query-1").as_str()),
        "the full rewrite holds BOTH rows: [{run_two}]"
    );
    match std::fs::read_to_string(backup.as_path()) {
        Err(reason) => {
            panic!(
                "the previous version should be in {}: {reason}",
                backup.display()
            );
        }
        Ok(held) => {
            assert!(
                held == run_one,
                "`.bak` is the exact previous version, byte for byte"
            );
        }
    }
    // RUN 3: nothing missed, NOTHING written — the file and its `.bak` are
    // exactly what run two left behind.
    let third = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let reread = match Classifier::with_encoder_cached(
        third.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the third classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    match reread
        .score_batch(
            cache_query_texts().as_slice(),
            &mut |_done: usize, _total: usize| {},
        )
        .len()
    {
        2 => {}
        other => {
            panic!("two texts, two answers: {other}");
        }
    }
    assert!(
        third.batch_texts().is_empty(),
        "run three encoded NOTHING: {:?}",
        third.batch_texts()
    );
    match reread.persist_cache() {
        Err(reason) => {
            panic!("a clean cache persists as a no-op: {reason}");
        }
        Ok(()) => {}
    }
    assert!(
        read_sidecar(scratch.as_path()) == run_two,
        "a clean run rewrites NOTHING"
    );
    match std::fs::read_to_string(backup.as_path()) {
        Err(_) => {
            panic!("the no-op left the file alone, so its `.bak` is still there")
        }
        Ok(held) => {
            assert!(
                held == run_one,
                "the no-op touched neither the file nor its backup"
            );
        }
    }
    remove_scratch(scratch);
}

#[test]
fn an_unlistable_model_id_scores_on_and_writes_no_sidecar() {
    // D24's unknown id, seen from the cache: no registry entry means no
    // identity to stamp a sidecar with, so the CACHE is off — and the
    // scoring stays exactly the scoring it always was.
    let tree = fixture_tree();
    let scratch = scratch_dir("unlistable_id_no_sidecar");
    let stub = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let classifier = match Classifier::with_encoder_cached(
        stub.to_owned(),
        &tree,
        scratch.as_path(),
        "some/in-registry-but-never-listed",
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("an unlistable id still loads: {reason}");
        }
        Ok(held) => held,
    };
    let answers = classifier.score_batch(
        cache_query_texts().as_slice(),
        &mut |_done: usize, _total: usize| {},
    );
    for (index, answer) in answers.iter().enumerate() {
        match answer {
            None => {
                panic!("the scoring of an unlistable model id works at [{index}]");
            }
            Some((path, _)) => {
                assert!(
                    *path == cache_query_paths()[index],
                    "the unlistable id scores the aimed node: [{path}]"
                );
            }
        }
    }
    match classifier.persist_cache() {
        Err(reason) => {
            panic!("a cacheless persist is a no-op, not a complaint: {reason}");
        }
        Ok(()) => {}
    }
    let path = classifier_cache::cache_path(scratch.as_path());
    assert!(
        !path.exists(),
        "no sidecar without an identity to stamp: {} exists",
        path.display()
    );
    assert!(
        !scratch.join("state").exists(),
        "a cacheless persist creates no state/ directory either"
    );
    remove_scratch(scratch);
}

#[test]
fn a_refused_chunk_leaves_no_poisoned_entry_behind() {
    // The T2 review's carry-over, seen from the sidecar: the encoder
    // refusing a WHOLE batch answers `None` at every position (the T2
    // voice), and NOTHING of that chunk is remembered — a persistently
    // failing text is a permanent MISS the next run re-encodes (and can
    // warn about), never a permanently Unknown row with a poisoned entry.
    let tree = fixture_tree();
    let scratch = scratch_dir("refused_chunk_leaves_no_entry");
    let failing = std::sync::Arc::new(StubEncoder::new_failing(aimed_table()));
    let classifier = match Classifier::with_encoder_cached(
        failing.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("the refusing-batch classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let answers = classifier.score_batch(
        cache_query_texts().as_slice(),
        &mut |_done: usize, _total: usize| {},
    );
    assert!(
        failing.batch_sizes() == vec![2],
        "the two misses still reached the batch: {:?}",
        failing.batch_texts()
    );
    assert!(
        answers.iter().all(|one| one.is_none()),
        "the refused chunk answers `None` at every position, exactly as T2 pinned"
    );
    match classifier.persist_cache() {
        Err(reason) => {
            panic!("nothing was encoded, so persisting is a no-op: {reason}");
        }
        Ok(()) => {}
    }
    let path = classifier_cache::cache_path(scratch.as_path());
    assert!(
        !path.exists(),
        "a refused chunk writes no sidecar: {} exists",
        path.display()
    );
    remove_scratch(scratch);
}

#[test]
fn a_sidecar_that_cannot_be_written_is_a_plain_text_complaint() {
    // The failure the analysis warns about (brief test (g), the classifier
    // half): a sidecar path the atomic write refuses is the Err TEXT, never
    // a panic and never a refused scoring — the rows the command already
    // answered stay answered.
    let tree = fixture_tree();
    let scratch = scratch_dir("sidecar_that_cannot_be_written");
    let state = scratch.join("state");
    match std::fs::create_dir_all(&state) {
        Err(reason) => {
            panic!("the scratch state dir should exist: {reason}");
        }
        Ok(()) => {}
    }
    // The sidecar path is a DIRECTORY: no rename can replace it.
    let path = classifier_cache::cache_path(scratch.as_path());
    match std::fs::create_dir_all(&path) {
        Err(reason) => {
            panic!("the state/classifier-cache.csv dir should exist: {reason}",);
        }
        Ok(()) => {}
    }
    let stub = std::sync::Arc::new(StubEncoder::new(aimed_table()));
    let classifier = match Classifier::with_encoder_cached(
        stub.to_owned(),
        &tree,
        scratch.as_path(),
        crate::technical::model_registry::DEFAULT_MODEL_ID,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            panic!("an unreadable sidecar is the empty cache, not a load failure: {reason}");
        }
        Ok(held) => held,
    };
    match classifier
        .score_batch(
            cache_query_texts().as_slice(),
            &mut |_done: usize, _total: usize| {},
        )
        .len()
    {
        2 => {}
        other => {
            panic!("the scoring is untouched by the broken sidecar: {other}");
        }
    }
    match classifier.persist_cache() {
        Ok(()) => {
            remove_scratch(scratch);
            panic!("the write of a directory is refused, not silent");
        }
        Err(reason) => {
            assert!(
                reason.contains("classifier-cache.csv"),
                "the complaint names the sidecar path: [{reason}]"
            );
        }
    }
    remove_scratch(scratch);
}

/// The texts of the ignored latency test: German and English bank-line
/// descriptions of the kind the store holds, NONE of them a rule pattern.
#[cfg(test)]
fn fixture_texts() -> Vec<String> {
    return vec![
        "REWE MARKT 12 BERLIN".to_string(),
        "TAXI AIRPORT NIGHT".to_string(),
        "AMAZON MARKETPLACE DIGITAL".to_string(),
        "PAYMENT TO TOBIAS".to_string(),
        "SUPERMARKT EKZ MITTE".to_string(),
        "BACKEREI FRANZ MUELLER".to_string(),
        "TAXIFAHRT VOM FLUGHAFEN".to_string(),
        "BUCHHANDLUNG THONIX MUELHEIM".to_string(),
        "NETFLIX.COM MONTHLY".to_string(),
        "STEAM PURCHASE SALE".to_string(),
        "GEZAEHKONTO GEBUEHHAREFEN".to_string(),
        "SPREEKONTO VERSANDKOSTEN".to_string(),
        "S-BAHN MONATSKARTE".to_string(),
        "WEEKLY GROCERIES CORNER SHOP".to_string(),
        "CAFETERIA LUNCH MENU".to_string(),
        "ZAHLEN SPMIETE WOHNLING".to_string(),
        "STROM RECHNUNG JAHR".to_string(),
        "HANDY VERTRAG MONATLICH".to_string(),
        "GESELLSCHAFT VERSICHERUNG BEITRAG".to_string(),
        "GESCHENK SPIELZEUG HANDLUNG".to_string(),
    ];
}

/// This module's production route against the REAL default model: the
/// ignored run of T5's brief (D26's verification hook). IGNORED on purpose
/// (the workspace gate never loads a model); run it manually with
/// `cargo test --workspace -- --ignored`. It fetches the pinned cache
/// through [`super::model_store::ensure_model```] (the T4 route, warm cache
/// after the FIRST run), loads the encoder, embeds the fixture tree, then
/// scores ~20 German and English bank-description texts, printing the
/// per-text latency and the top match.
#[test]
#[ignore]
fn measures_multilingual_model_on_fixture_text() {
    let scratch = scratch_dir("measures_multilingual_model_on_fixture_text");
    let spec = match crate::technical::model_registry::lookup(
        crate::technical::model_registry::DEFAULT_MODEL_ID,
    ) {
        None => {
            panic!("the default model id resolves in the registry");
        }
        Some(entry) => entry,
    };
    match model_store::ensure_model(&scratch, spec, &mut |text| eprintln!("{text}")) {
        Err(reason) => {
            remove_scratch(scratch);
            panic!("the real cache could not be ensured: {reason}");
        }
        Ok(()) => {}
    }
    let tree = match category::from_csv(crate::technical::analyse_categories::STARTER_CATEGORIES) {
        Err(reason) => {
            panic!("the starter tree of D31 builds: {reason:?}");
        }
        Ok(held) => held,
    };
    let loaded_at = std::time::Instant::now();
    let classifier = match Classifier::load(
        &scratch,
        spec.id,
        &tree,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            remove_scratch(scratch);
            panic!("the REAL classifier refused to load: {reason}");
        }
        Ok(held) => held,
    };
    println!(
        "model load + tree embedding ({} nodes): {:?}",
        tree_node_count(&tree),
        loaded_at.elapsed()
    );
    let mut failures = 0;
    for text in fixture_texts().into_iter() {
        let one_at = std::time::Instant::now();
        match classifier.score(&text) {
            None => {
                failures += 1;
                println!("no score for [{text}]");
            }
            Some((path, score)) => {
                println!(
                    "latency {:>11?}  top [{path}] at {score:.4}  for [{text}]",
                    one_at.elapsed()
                );
            }
        }
    }
    remove_scratch(scratch);
    assert!(
        failures == 0,
        "the real model scored every one of the {} texts",
        fixture_texts().len()
    );
}

/// The cache's OWN production route against the REAL default model: the
/// ignored run the issue-#20 plan names as the manual-observable ("the
/// second `Classifier::load` prints zero encoding latency for cached
/// texts"). IGNORED on purpose (the workspace gate never loads a model);
/// run it manually with
/// `cargo test -p core -- --ignored the_persisted_sidecar_answers_the_second_real_model_load`.
/// It ensures the pinned cache, loads the REAL classifier, encodes the
/// fixture texts in ONE batch (the 32-minute pass of issue #20, printed),
/// persists the sidecar, and loads AGAIN: the second load dots the STORED
/// vectors and prints a latency that is not a number a human confuses with
/// an encoding pass. The equality pin is decision 16's safe half: the
/// `Display`/`FromStr` round trip restores the VERY vectors the first batch
/// produced, so the scores agree exactly.
#[test]
#[ignore]
fn the_persisted_sidecar_answers_the_second_real_model_load() {
    let scratch = scratch_dir("the_persisted_sidecar_answers_the_second_real_model_load");
    let spec = match crate::technical::model_registry::lookup(
        crate::technical::model_registry::DEFAULT_MODEL_ID,
    ) {
        None => {
            panic!("the default model id resolves in the registry");
        }
        Some(entry) => entry,
    };
    match model_store::ensure_model(&scratch, spec, &mut |text| eprintln!("{text}")) {
        Err(reason) => {
            remove_scratch(scratch);
            panic!("the real cache could not be ensured: {reason}");
        }
        Ok(()) => {}
    }
    let tree = match category::from_csv(crate::technical::analyse_categories::STARTER_CATEGORIES) {
        Err(reason) => {
            panic!("the starter tree of D31 builds: {reason:?}");
        }
        Ok(held) => held,
    };
    let texts = fixture_texts();
    let first = match Classifier::load(
        &scratch,
        spec.id,
        &tree,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            remove_scratch(scratch);
            panic!("the REAL classifier refused to load: {reason}");
        }
        Ok(held) => held,
    };
    let encoded_at = std::time::Instant::now();
    let first_answers = first.score_batch(texts.as_slice(), &mut |_done: usize, _total: usize| {});
    let encoded = encoded_at.elapsed();
    println!(
        "REAL encoding pass over {} texts, tree of {} nodes: {encoded:?}",
        texts.len(),
        tree_node_count(&tree)
    );
    match first.persist_cache() {
        Err(reason) => {
            remove_scratch(scratch);
            panic!("the real sidecar should be written: {reason}");
        }
        Ok(()) => {}
    }
    let path = classifier_cache::cache_path(scratch.as_path());
    let sidecar = match std::fs::read_to_string(&path) {
        Err(reason) => {
            remove_scratch(scratch);
            panic!(
                "the real sidecar [{}] should be readable: {reason}",
                path.display()
            );
        }
        Ok(held) => held,
    };
    let stamp = match classifier_cache::identity(spec.id) {
        None => {
            remove_scratch(scratch);
            panic!("the default model id is stamped");
        }
        Some(held) => held,
    };
    assert!(
        sidecar.contains(format!("# identity: {stamp}").as_str()),
        "the sidecar carries the model's own stamp: [{stamp}]"
    );
    // THE second load: the encoding pass is the FIRST load's, the second one
    // prints the dot-product pass alone — the line the plan reads as
    // "seconds, not 32 minutes".
    let loaded_at = std::time::Instant::now();
    let second = match Classifier::load(
        &scratch,
        spec.id,
        &tree,
        &mut |_done: usize, _total: usize| {},
    ) {
        Err(reason) => {
            remove_scratch(scratch);
            panic!("the REAL classifier refused to load the second time: {reason}");
        }
        Ok(held) => held,
    };
    let reloaded = loaded_at.elapsed();
    let dotted_at = std::time::Instant::now();
    let second_answers =
        second.score_batch(texts.as_slice(), &mut |_done: usize, _total: usize| {});
    let dotted = dotted_at.elapsed();
    println!(
        "second load {reloaded:?} (the tree of {} nodes aside), then {} cached \
         dots in {dotted:?} — ZERO encoding",
        tree_node_count(&tree),
        texts.len()
    );
    remove_scratch(scratch);
    assert!(
        second_answers == first_answers,
        "the restored vectors are the very bytes the first batch encoded"
    );
}

/// Every node of `tree`, counted for the load line of the ignored test.
#[cfg(test)]
fn tree_node_count(tree: &category::Tree) -> usize {
    return every_path(tree).len();
}
