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
use std::sync::Arc;

use crate::domain::category;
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
    fn score_batch(&self, texts: &[String]) -> Vec<Option<(String, f64)>> {
        return texts.iter().map(|one| self.score(one)).collect();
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
/// before its children).
pub struct Classifier {
    /// The encoder kept for the SCORE-TIME side: the tree embeddings are
    /// computed once at load, the scored text once per read.
    encoder: Arc<dyn EncoderLike>,
    embeddings: Vec<(String, Vec<f32>)>,
}

impl Classifier {
    /// Load the REAL classifier for the model cache of `model_id` below
    /// `data_dir` (`models/<id>`, [`super::model_store::model_dir`]) and the
    /// category tree `tree`: the encoder first (a model that cannot be read
    /// fails the whole load, warn-and-continue upstream), then the embedding
    /// of every tree node, ONCE.
    pub fn load(
        data_dir: &Path,
        model_id: &str,
        tree: &category::Tree,
    ) -> Result<Classifier, String> {
        let encoder = SentenceEncoder::load(&model_store::model_dir(data_dir, model_id))?;
        return Classifier::with_encoder(Arc::new(encoder), tree);
    }

    /// The load on the ENCODER SEAM: every tree node encoded exactly once,
    /// in the walk order of [`every_path`]. An encoder that refuses a node
    /// fails the whole load — a classifier scoring against a PARTIAL tree is
    /// a silent mis-scoring, and the caller's warn-and-continue handles one
    /// error text just as it handles the encoder's own.
    pub fn with_encoder(
        encoder: Arc<dyn EncoderLike>,
        tree: &category::Tree,
    ) -> Result<Classifier, String> {
        let mut embeddings = Vec::<(String, Vec<f32>)>::new();
        for path in every_path(tree) {
            let text = path.split(":").collect::<Vec<&str>>().join(" ");
            match encoder.encode_text(&text) {
                Err(reason) => {
                    return Err(format!(
                        "the category [{path}] could not be embedded: {reason}"
                    ));
                }
                Ok(vector) => {
                    embeddings.push((path, vector));
                }
            }
        }
        return Ok(Classifier {
            encoder: encoder,
            embeddings: embeddings,
        });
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
    fn score_batch(&self, texts: &[String]) -> Vec<Option<(String, f64)>> {
        let mut answers = vec![None; texts.len()];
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
        for chunk in wanted.chunks(SCORE_BATCH_CHUNK) {
            let faces: Vec<&str> = chunk.iter().map(|(_, text)| *text).collect();
            match self.encoder.encode_batch(faces.as_slice()) {
                Err(_) => {
                    // The whole chunk keeps its `None` — a chunk the
                    // encoder refuses is the very refusal `score` answers
                    // `None` for, one text at a time.
                    continue;
                }
                Ok(vectors) => {
                    for (one, vector) in chunk.iter().zip(vectors.into_iter()) {
                        answers[one.0] = self.best(&vector);
                    }
                }
            }
        }
        return answers;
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
    let stub_classifier = match Classifier::with_encoder(stub.clone(), &tree) {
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
    let aimed_classifier = match Classifier::with_encoder(aimed.clone(), &tree) {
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
        let one_classifier = match Classifier::with_encoder(one_encoder, &tree) {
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
    let classifier = match Classifier::with_encoder(stub.clone(), &empty) {
        Err(reason) => {
            panic!("the empty classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    assert!(classifier.score("REWE MARKT 12").is_none());
    // A tree WITH nodes, but a blank query.
    let fixture = fixture_tree();
    let loaded = match Classifier::with_encoder(stub.clone(), &fixture) {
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
    match Classifier::load(&scratch, "some/in-registry-but-never-cached", &tree) {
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
    let classifier = match Classifier::with_encoder(stub.clone(), &tree) {
        Err(reason) => {
            panic!("the stub classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let texts: Vec<String> = (0..100).map(|number| format!("query-{number}")).collect();
    let answers = classifier.score_batch(texts.as_slice());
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
    let boundary = match Classifier::with_encoder(boundary_stub.clone(), &tree) {
        Err(reason) => {
            panic!("the boundary stub classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let sixty_four: Vec<String> = (0..64).map(|number| format!("query-{number}")).collect();
    boundary.score_batch(sixty_four.as_slice());
    assert!(
        boundary_stub.batch_sizes() == vec![64],
        "sixty-four texts are ONE encoder call: {:?}",
        boundary_stub.batch_sizes()
    );
    // A DUPLICATE text is encoded TWICE — no dedup before T3.
    let duplicate_stub = std::sync::Arc::new(StubEncoder::new(table.clone()));
    let duplicate = match Classifier::with_encoder(duplicate_stub.clone(), &tree) {
        Err(reason) => {
            panic!("the duplicate stub classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let twice = vec!["query-0".to_string(), "query-0".to_string()];
    let answers = duplicate.score_batch(twice.as_slice());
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
    let classifier = match Classifier::with_encoder(stub.clone(), &tree) {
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
    let answers = classifier.score_batch(texts.as_slice());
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
    let failing_classifier = match Classifier::with_encoder(failing.clone(), &tree) {
        Err(reason) => {
            panic!("the refusing-batch classifier should load: {reason}");
        }
        Ok(held) => held,
    };
    let answers = failing_classifier.score_batch(texts.as_slice());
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
    let classifier = match Classifier::load(&scratch, spec.id, &tree) {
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

/// Every node of `tree`, counted for the load line of the ignored test.
#[cfg(test)]
fn tree_node_count(tree: &category::Tree) -> usize {
    return every_path(tree).len();
}
