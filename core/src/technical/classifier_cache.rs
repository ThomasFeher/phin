//! The persisted embedding cache of the decision model (issue #20, plan
//! 2026-12-21, decisions 1/3/4/5/10/15): the sidecar
//! `state/classifier-cache.csv` of `doc/architecture/data-files.md`.
//!
//! WHAT TRAVELS (decision 1, variant A): the expensive artifact is the
//! SENTENCE EMBEDDING of an already-encoded transaction text, NOT the final
//! category. The category stays derived on every read (the doctrine of
//! `architecture.md`, "Classification is Derived, never Stored"), so a
//! threshold change, a tree edit or a rule edit costs ZERO re-encoding: the
//! cached vectors are simply dotted again against the current tree. No tree
//! identity appears anywhere in any key (decision 11 — none is invented).
//!
//! THE FILE (its own doctrine, pinned here because nothing else reads it):
//!
//! ```text
//! # columns: text_key;dim;embedding
//! # identity: <20hex>
//! <20hex>;384;-0.0117293 0.03884172 0.02948371
//! ```
//!
//! * `text_key` is the first 20 lowercase hex of the SHA-256 of the TRIMMED
//!   scoring text (decision 15) — the very text
//!   [`crate::technical::view::read_view_with`] builds, so a `#2`
//!   occurrence of identical text shares one entry, and so does the same
//!   text under a different transaction id.
//! * `dim` is the width of the vector, and the numbers are the `f32` values
//!   rendered by Rust's `Display` (shortest round-trip) and read back by
//!   `FromStr` — a restored vector is the bit-identical vector.
//! * `# identity:` stamps the MODEL, not the store: [`identity`] is the
//!   first 20 hex of the SHA-256 over the registry id and the digest of
//!   EVERY file of the registry entry. A changed stamp means a different
//!   model and the WHOLE file is ignored and rewritten (decision 4); the
//!   width check below is the second, redundant guard.
//! * Machine state, regenerable, exactly like `state/markers.csv` and
//!   `models/`: an unparseable row is skipped and counted, never fatal, and
//!   a missing (or unreadable) file is the empty cache (decision 5).
//!
//! Text in, text out: NOTHING here opens a file. Opening the sidecar and
//! the atomic full rewrite of decision 10 belong to
//! [`crate::technical::category_classifier`] (which goes through
//! [`crate::technical::fs_atomic`], the single owner of atomicity), and
//! [`cache_path`] only names the path.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::technical::csv::parse_record;
use crate::technical::csv::render_record;
use crate::technical::id::first_chars;
use crate::technical::id::sha256_hex;
use crate::technical::model_registry;
use crate::technical::transport_cfg::STATE_DIR_NAME;

/// The file name of the sidecar, below `state/` (decision 3).
pub const CACHE_FILE_NAME: &str = "classifier-cache.csv";

/// The hex prefix length of BOTH hashes: the model-identity stamp and the
/// text key (decision 15's 80 bits, collision-safe at store scale).
const HEX_CHARS: usize = 20;

/// The column count of one cache row: `text_key;dim;embedding`.
const COLUMN_COUNT: usize = 3;

/// The comment prefix of the identity stamp line.
const IDENTITY_PREFIX: &str = "# identity:";

/// Where the sidecar of the store below `dir` lives: `state/classifier-cache.csv`.
pub fn cache_path(dir: &Path) -> PathBuf {
    return dir.join(STATE_DIR_NAME).join(CACHE_FILE_NAME);
}

/// The model-identity stamp of `model_id`: the first 20 lowercase hex of the
/// SHA-256 over `model_id + ";" + ` the digest of EVERY file of its registry
/// entry, `;`-joined (decision 4). [`None`] when the registry does not list
/// the id (D24's unknown-id case): the caller then runs WITHOUT a cache —
/// the identity of an unlistable model cannot be stamped, and scoring stays
/// exactly what it was.
pub fn identity(model_id: &str) -> Option<String> {
    let entry = match model_registry::lookup(model_id) {
        None => {
            return None;
        }
        Some(found) => found,
    };
    let mut payload = model_id.to_string();
    payload.push_str(";");
    let mut digests = Vec::<String>::new();
    for file in entry.files.iter() {
        digests.push(file.sha256.to_string());
    }
    let mut joined = String::new();
    for index in 0..digests.len() {
        if index > 0 {
            joined.push_str(";");
        }
        joined.push_str(digests[index].as_str());
    }
    payload.push_str(joined.as_str());
    return Some(first_chars(&sha256_hex(payload.as_str()), HEX_CHARS));
}

/// The key of one scoring text: the first 20 lowercase hex of the SHA-256 of
/// the TRIMMED text (decision 15). The trim is part of the key so a caller
/// that forgot to trim the text it scores still lands on the entry the
/// (already trimmed) view built.
pub fn text_key(text: &str) -> String {
    return first_chars(&sha256_hex(text.trim()), HEX_CHARS);
}

/// The parsed sidecar: the entries of a file whose stamp matched the
/// expected identity, plus the dirty flag decision 10 asks for (a full
/// rewrite happens only after a command that actually missed).
pub struct Cache {
    /// The stamp the entries were read against — the stamp [`render`] writes
    /// back out. The EMPTY string is the stamp of a cache that is DISABLED
    /// (an id the registry does not list).
    identity: String,
    /// `text_key -> embedding`, in the order of the walk the file is
    /// rendered in ([`render`] sorts, so the file is stable).
    entries: HashMap<String, Vec<f32>>,
    /// Whether an entry arrived since the last read or write: the ONLY
    /// reason a command rewrites the file (decision 10).
    dirty: bool,
    /// The rows the parse skipped (decision 5): counted, never fatal.
    skipped: usize,
}

impl Cache {
    /// The cache that holds NOTHING, stamped with `identity`: the shape of a
    /// missing file, of a mismatched stamp (decision 4, "the whole file is
    /// ignored"), of an unreadable file — and of the cache-free classifier a
    /// test constructor builds (stamp `""`).
    pub fn empty(identity: &str) -> Cache {
        return Cache {
            identity: identity.to_string(),
            entries: HashMap::new(),
            dirty: false,
            skipped: 0,
        };
    }

    /// Read the whole text of a sidecar, expecting the stamp `identity`.
    ///
    /// Comments and blank lines are skipped; the `# identity:` line is the
    /// wholesale guard of decision 4 — a stamp that differs from `identity`
    /// (or a file WITHOUT a stamp, which nothing here ever wrote) ignores
    /// the file and answers [`Cache::empty`]. Every other row is decoded by
    /// the shared CSV codec and validated: 3 columns, a 20-hex lowercase
    /// key, a `dim` that equals the number of `f32` values in the embedding.
    /// A row that fails ANY of that is skipped and counted, never an abort,
    /// never a panic (decision 5).
    pub fn parse(text: &str, identity: &str) -> Cache {
        let mut cache = Cache::empty(identity);
        // The stamp line must be SEEN (and match) before a single entry of
        // the file counts: an unstamped file is a file nothing here wrote.
        let mut stamped = false;
        for line in text.split('\n') {
            let line = if line.ends_with('\r') {
                line[..line.len() - 1].to_string()
            } else {
                line.to_string()
            };
            if line.trim().len() == 0 {
                continue;
            }
            if line.starts_with("#") {
                match line.strip_prefix(IDENTITY_PREFIX) {
                    None => {
                        continue;
                    }
                    Some(stamp) => {
                        if stamp.trim() != cache.identity.as_str() {
                            // Decision 4, the wholesale invalidation: a
                            // different model (or a hand-edited stamp) makes
                            // EVERY entry of this file meaningless.
                            return Cache::empty(cache.identity.as_str());
                        }
                        stamped = true;
                        continue;
                    }
                }
            }
            let fields = match parse_record(line.as_str()) {
                Err(_) => {
                    cache.skipped += 1;
                    continue;
                }
                Ok(held) => held,
            };
            if fields.len() != COLUMN_COUNT {
                cache.skipped += 1;
                continue;
            }
            if !is_hex_key(fields[0].as_str()) {
                cache.skipped += 1;
                continue;
            }
            let dim = match fields[1].parse::<usize>() {
                Err(_) => {
                    cache.skipped += 1;
                    continue;
                }
                Ok(held) => held,
            };
            if dim == 0 {
                cache.skipped += 1;
                continue;
            }
            let mut vector = Vec::<f32>::new();
            let mut broken = false;
            for column in fields[2].split_whitespace() {
                match column.parse::<f32>() {
                    Err(_) => {
                        broken = true;
                        break;
                    }
                    Ok(value) => {
                        vector.push(value);
                    }
                }
            }
            // The width the row CLAIMS and the width it ACTUALLY holds must
            // agree: a truncated or padded row is a corrupt row. (The width
            // the current TREE asks for is guarded by the classifier — see
            // the miss path of [`crate::technical::category_classifier`].)
            if broken || vector.len() != dim {
                cache.skipped += 1;
                continue;
            }
            cache.entries.insert(fields[0].to_string(), vector);
        }
        if !stamped {
            // The file carried rows but NO stamp to trust them with.
            return Cache::empty(cache.identity.as_str());
        }
        return cache;
    }

    /// The file the parse read, byte for byte: the two comment lines, then
    /// one row per entry IN KEY ORDER (deterministic, so a
    /// render→parse→render round trip is byte-identical). Floats go through
    /// Rust's `Display` — the shortest text that reads back as the very
    /// same `f32`.
    pub fn render(&self) -> String {
        let mut text = String::new();
        text.push_str("# columns: text_key;dim;embedding\n");
        text.push_str(IDENTITY_PREFIX);
        text.push_str(" ");
        text.push_str(self.identity.as_str());
        text.push_str("\n");
        let mut keys = Vec::<&String>::new();
        for key in self.entries.keys() {
            keys.push(key);
        }
        keys.sort();
        for key in keys.into_iter() {
            let vector = match self.entries.get(key) {
                None => continue,
                Some(held) => held,
            };
            let mut numbers = Vec::<String>::new();
            for value in vector.iter() {
                numbers.push(format!("{}", value));
            }
            let fields = vec![key.to_string(), vector.len().to_string(), numbers.join(" ")];
            match render_record(&fields) {
                Err(_) => {
                    // Unreachable by construction: a hex key, a decimal
                    // width and space-separated numbers carry no `;`, no
                    // `"` and no line break. A row that COULD not be
                    // rendered is a row this module never produced.
                    continue;
                }
                Ok(record) => {
                    text.push_str(record.as_str());
                    text.push_str("\n");
                }
            }
        }
        return text;
    }

    /// The cached embedding of `key`, [`None`] when the sidecar holds none.
    pub fn get(&self, key: &str) -> Option<&Vec<f32>> {
        return self.entries.get(key);
    }

    /// Remember one freshly encoded vector under `key` and mark the cache
    /// dirty: the miss of this command is what the next command must not
    /// re-encode (decision 10).
    pub fn insert(&mut self, key: String, vector: Vec<f32>) {
        self.entries.insert(key, vector);
        self.dirty = true;
    }

    /// Whether the sidecar must be rewritten after this command (decision 10).
    pub fn is_dirty(&self) -> bool {
        return self.dirty;
    }

    /// The sidecar IS on disk: the flag a full rewrite answers (decision 10,
    /// "reset dirty on success").
    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    /// How many entries the cache holds — the number the tests pin.
    pub fn entry_count(&self) -> usize {
        return self.entries.len();
    }

    /// How many rows the parse refused to trust (decision 5's counted skip).
    pub fn skipped_rows(&self) -> usize {
        return self.skipped;
    }

    /// The stamp this cache reads and writes with.
    pub fn identity_stamp(&self) -> &str {
        return self.identity.as_str();
    }
}

/// Whether `text` is exactly [`HEX_CHARS`] LOWERCASE hex characters — the
/// key shape [`text_key`] produces. An UPPERCASE key is a corrupt row: the
/// key is a digest, not a thing a hand editor should be able to get away
/// with typing.
fn is_hex_key(text: &str) -> bool {
    if text.len() != HEX_CHARS {
        return false;
    }
    for character in text.chars() {
        if !character.is_ascii_digit() && !('a'..='f').contains(&character) {
            return false;
        }
    }
    return true;
}

// ============================================================================
// Tests: text in, text out — a file the cache never opens. The wiring to
// the CLASSIFIER (load, score, persist) is the tests of `category_classifier`.
// ============================================================================

/// The identity stamp of the DEFAULT model, recomputed the way [`identity`]
/// computes it: the test pins that ALL THREE registry digests and the id
/// itself are in the hash (a bumped model file invalidates the cache).
#[test]
fn the_identity_stamp_covers_the_id_and_every_registry_digest() {
    let entry = match model_registry::lookup(model_registry::DEFAULT_MODEL_ID) {
        None => {
            panic!("the default model id resolves in the registry");
        }
        Some(found) => found,
    };
    let stamp = match identity(model_registry::DEFAULT_MODEL_ID) {
        None => {
            panic!("a listed id has an identity stamp");
        }
        Some(held) => held,
    };
    // The shape: exactly the 20 hex characters of decision 4/15.
    assert!(
        stamp.len() == HEX_CHARS && is_hex_key(stamp.as_str()),
        "the stamp is 20 lowercase hex: [{stamp}]"
    );
    // The recomputation: id + `;` + the three digests `;`-joined.
    let digests: Vec<String> = entry
        .files
        .iter()
        .map(|file| file.sha256.to_string())
        .collect();
    let expected = format!("{};{}", entry.id, digests.join(";").as_str());
    assert!(
        stamp == first_chars(&sha256_hex(expected.as_str()), HEX_CHARS),
        "the stamp is sha256 over [id;digest;digest;digest] taken 20 hex"
    );
    // EVERY digest is in the hash: tampering with any ONE of them — or with
    // the id alone — moves the stamp (the review focus: a bumped model file
    // must invalidate the whole cache).
    assert!(
        stamp != first_chars(&sha256_hex(entry.id), HEX_CHARS),
        "the stamp is not the id's own digest: the registry digests are in it"
    );
    for index in 0..digests.len() {
        let mut tampered = digests.to_vec();
        tampered[index] = "0".repeat(HEX_CHARS);
        let tampered_stamp = first_chars(
            sha256_hex(format!("{};{}", entry.id, tampered.join(";").as_str()).as_str()).as_str(),
            HEX_CHARS,
        );
        assert!(
            stamp != tampered_stamp,
            "tampering with file [{index}] of the registry moves the stamp"
        );
    }
    // An id the registry does not list has NO stamp (its cache is disabled,
    // scoring is untouched).
    assert!(identity("some/other-model").is_none());
    assert!(identity("").is_none());
}

#[test]
fn the_text_key_is_the_trimmed_digests_short_prefix() {
    // Decision 15: the first 20 lowercase hex of the SHA-256 of the TRIMMED
    // text — so the padding a sloppy caller may carry lands on the SAME key,
    // and two different texts do not.
    let key = text_key("REWE MARKT 12 BERLIN");
    assert!(
        key.len() == HEX_CHARS && is_hex_key(key.as_str()),
        "the key is 20 lowercase hex: [{key}]"
    );
    assert!(
        key == first_chars(&sha256_hex("REWE MARKT 12 BERLIN"), HEX_CHARS),
        "the key is the digest of the text taken 20 hex"
    );
    assert!(
        text_key("  REWE MARKT 12 BERLIN   ") == key,
        "the trim is part of the key"
    );
    assert!(
        text_key("REWE MARKT 12 BERLIN") != text_key("REWE MARKT 12 BERLIN."),
        "one more character is another key"
    );
    // The pinned empty string's digest, taken short: the key of the empty
    // text exists (and the classifier never asks for it).
    assert!(
        text_key("") == first_chars(&sha256_hex(""), HEX_CHARS),
        "the empty text has a key of its own"
    );
}

#[test]
fn the_cache_path_sits_below_state() {
    // Decision 3: `state/classifier-cache.csv`, the machine-state home of
    // `data-files.md` (the `state/` segment is the SAME name the lock file
    // and the markers live under).
    let path = cache_path(std::path::Path::new("/srv/phin-store"));
    assert!(
        path == std::path::PathBuf::from("/srv/phin-store")
            .join("state")
            .join(CACHE_FILE_NAME),
        "the sidecar is state/classifier-cache.csv: {}",
        path.display()
    );
    assert!(CACHE_FILE_NAME == "classifier-cache.csv");
}

#[test]
fn a_round_trip_renders_the_very_bytes_it_read() {
    // The file shape the module doc pins, read back and written out again
    // BYTE FOR BYTE (and not by luck: the render sorts, so the file stays
    // stable across persists).
    let stamp = match identity(model_registry::DEFAULT_MODEL_ID) {
        None => {
            panic!("the default model id resolves in the registry");
        }
        Some(held) => held,
    };
    let first = text_key("REWE MARKT 12 BERLIN");
    let second = text_key("S-BAHN MONATSKARTE");
    let mut text = String::new();
    text.push_str("# columns: text_key;dim;embedding\n");
    text.push_str(format!("# identity: {stamp}\n").as_str());
    // A `Display`-rendered negative, a tiny value, a zero and a plain one:
    // every one of them reads back as the exact same `f32`.
    text.push_str(
        format!(
            "{first};4;{} {} {} {}\n",
            -0.0117293f32, 0.03884172f32, 0.0f32, 1.0f32
        )
        .as_str(),
    );
    text.push_str(format!("{second};2;{} {}\n", 0.5f32, -0.25f32).as_str());
    let cache = Cache::parse(text.as_str(), stamp.as_str());
    assert!(cache.entry_count() == 2, "both rows are entries");
    assert!(cache.skipped_rows() == 0, "no row was skipped");
    assert!(!cache.is_dirty(), "a read file is not dirty");
    let held = match cache.get(first.as_str()) {
        None => {
            panic!("the first row is in the cache");
        }
        Some(vector) => vector,
    };
    assert!(
        held == &vec![-0.0117293f32, 0.03884172f32, 0.0f32, 1.0f32],
        "the floats round-trip exactly: {held:?}"
    );
    let rendered = cache.render();
    let again = Cache::parse(rendered.as_str(), stamp.as_str());
    assert!(
        again.render() == rendered,
        "render→parse→render is byte-identical:\n[{rendered}]\nversus\n[{}]",
        again.render()
    );
    // The rendered header carries the stamp and the columns.
    assert!(
        rendered.starts_with("# columns: text_key;dim;embedding\n# identity: "),
        "the preamble is rendered: [{rendered}]"
    );
}

#[test]
fn a_mismatched_identity_stamp_ignores_the_whole_file() {
    // Decision 4: the stamp is the ONLY thing a model swap moves, and the
    // answer is the EMPTY cache — not one entry, not a partial read.
    let stamp = match identity(model_registry::DEFAULT_MODEL_ID) {
        None => {
            panic!("the default model id resolves in the registry");
        }
        Some(held) => held,
    };
    let other = text_key("REWE MARKT 12 BERLIN");
    let text = format!(
        "# columns: text_key;dim;embedding\n# identity: {}\n{};2;{} {}\n",
        "f".repeat(HEX_CHARS),
        other,
        0.5f32,
        -0.25f32
    );
    let cache = Cache::parse(text.as_str(), stamp.as_str());
    assert!(
        cache.entry_count() == 0,
        "a foreign stamp empties the cache, not one entry survives"
    );
    assert!(
        cache.identity_stamp() == stamp.as_str(),
        "the empty cache is stamped with the EXPECTED identity: [{}]",
        cache.identity_stamp()
    );
    assert!(!cache.is_dirty(), "an ignored file is not dirty either");
    // A file WITHOUT a stamp is a file nothing here wrote: same answer.
    let stamped = Cache::parse(
        format!("{};2;{} {}\n", other, 0.5f32, -0.25f32).as_str(),
        stamp.as_str(),
    );
    assert!(
        stamped.entry_count() == 0,
        "an unstamped file buys an empty cache"
    );
    // The matching stamp, on the other hand, keeps the entry.
    let kept = Cache::parse(
        format!(
            "# identity: {}\n{};2;{} {}\n",
            stamp, other, 0.5f32, -0.25f32
        )
        .as_str(),
        stamp.as_str(),
    );
    assert!(kept.entry_count() == 1, "the right stamp keeps the row");
}

#[test]
fn a_corrupt_row_is_skipped_and_counted_never_fatal() {
    // Decision 5: one bad row never aborts the read and never empties the
    // file — every VALID row of the same file survives.
    let stamp = match identity(model_registry::DEFAULT_MODEL_ID) {
        None => {
            panic!("the default model id resolves in the registry");
        }
        Some(held) => held,
    };
    let good = text_key("REWE MARKT 12 BERLIN");
    let other = text_key("S-BAHN MONATSKARTE");
    let text = format!(
        "# columns: text_key;dim;embedding\n\
         # identity: {stamp}\n\
         {good};2;{float} {tail}\n\
         ;;;\n\
         {other};2;{float} {tail}\n\
         {other};3;{float} {tail}\n\
         0123456789ABCDEFABCD;2;{float} {tail}\n\
         {good};4;{float} {tail}\n\
         {good};2;{float} nonsense\n\
         {good};1;{float} {tail}\n\
         zzzzzzzzzzzzzzzzzzzz;2;{float} {tail}\n\
         \n\
         # a note a user typed\n",
        float = 0.5f32,
        tail = -0.25f32,
    );
    let cache = Cache::parse(text.as_str(), stamp.as_str());
    // The KEYS of the two good rows, and nothing else.
    assert!(
        cache.entry_count() == 2,
        "exactly the two good rows are entries: {}",
        cache.entry_count()
    );
    assert!(
        cache.get(good.as_str()).is_some(),
        "the first good row is there"
    );
    assert!(
        cache.get(other.as_str()).is_some(),
        "the second good row is there"
    );
    assert!(
        cache.get("0123456789ABCDEFABCD").is_none(),
        "an UPPERCASE 20-hex key is not a key: the digest is lowercase"
    );
    // SEVEN rows were skipped and counted, and the file still read: the
    // `;;;` (wrong column count — the codec's own answer), the row whose
    // `dim` claims three, the UPPERCASE key, the row whose `dim` claims
    // four, the row whose second float is a word, the row whose `dim`
    // claims one, and the row whose key is not hex at all.
    assert!(
        cache.skipped_rows() == 7,
        "the bad rows are counted, not fatal: {}",
        cache.skipped_rows()
    );
}

#[test]
fn an_insert_dirty_the_cache_and_saving_clears_it() {
    // Decision 10's flag: the write happens only after a command that
    // actually missed.
    let cache = Cache::empty("abc");
    assert!(!cache.is_dirty(), "an empty cache is not dirty");
    let mut cache = Cache::empty("abc");
    cache.insert(text_key("REWE"), vec![0.5f32, -0.25f32]);
    assert!(cache.is_dirty(), "a miss makes the cache dirty");
    assert!(cache.entry_count() == 1, "the miss became an entry");
    cache.mark_saved();
    assert!(!cache.is_dirty(), "the atomic write cleared the flag");
    // An overwrite of the SAME key is still a change worth rewriting for.
    cache.insert(text_key("REWE"), vec![1.0f32]);
    assert!(
        cache.is_dirty() && cache.entry_count() == 1,
        "one key, one entry, dirty again"
    );
    // The stamp of the cache survives its entries.
    assert!(cache.identity_stamp() == "abc");
}
