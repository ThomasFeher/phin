//! The built-in, hash-pinned decision-model registry (issue #16, D24/D29).
//!
//! A configured `classifier.model` names a registry id, and the registry is
//! the ONLY place a model can come from: no arbitrary URL, no discovery. Every
//! file of every entry carries a pinned sha256 digest, so the download of
//! [`crate::technical::model_store`] can verify the EXACT bytes it got before
//! they are written into the cache, and an id the registry does not list is a
//! warning that turns the classifier off, never a fetch of something else.
//!
//! The three digests below were produced by downloading the three files once
//! from the `https://huggingface.co/<id>/resolve/main/<file>` URLs and running
//! `sha256sum` on them (implementation-time fact, not a copy from docs); an
//! existing cache entry whose digest does not match is repaired by
//! re-download, which is what makes a corrupt cache recoverable.

/// The registry id of the only entry: the default decision model of D16/D23
/// (a sentence-embedding encoder), pinned by T1's `models/` section of
/// `doc/architecture/data-files.md`.
pub const DEFAULT_MODEL_ID: &str = "sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2";

/// The base URL the three registry URLs below sit on — the shape of
/// `resolve/main/<file>` a browser opens for the model card. Every spelled-out
/// URL of [`DEFAULT_MODEL_FILES`] begins with this base; the test
/// [`the_registry_entries_are_the_default_model_alone`] checks it, hence the
/// `cfg(test)` (the URLs themselves are spelled out in production, the base
/// only names them for the check).
#[cfg(test)]
const MODEL_URL_BASE: &str = "https://huggingface.co/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2/resolve/main/";

/// One file of a registry entry: the file name inside the cache directory,
/// the URL it comes from, and the lowercase hex sha256 the downloaded bytes
/// MUST have. The digest is part of the pin (D24): a byte that differs from
/// it means the file is not this model, and the download is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelFileSpec {
    /// The file name of this file inside the model's cache directory.
    pub name: &'static str,
    /// The URL this file is fetched from.
    pub url: &'static str,
    /// The lowercase hex sha256 of the exact bytes behind `url`.
    pub sha256: &'static str,
}

/// One entry of the registry: a model id and the files the cache of that id
/// holds, exactly (T1's `models/` section: `config.json`, `tokenizer.json`,
/// `model.safetensors`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelSpec {
    /// The registry id, used VERBATIM as the directory name below `models/`
    /// (it nests on the `/` — that is the point of an id with a slash).
    pub id: &'static str,
    /// The files of this model, in the order they are fetched and verified.
    pub files: &'static [ModelFileSpec],
}

/// The files of the default model: the URL of each file is the `resolve/main`
/// row of the model on Hugging Face spelled out (a `&'static str` cannot be
/// concatenated in a `const`), and the digest is the pinned sha256 of the
/// exact bytes behind that URL — produced at implementation time by
/// `sha256sum` on a downloaded copy, NOT copied from any document.
const DEFAULT_MODEL_FILES: [ModelFileSpec; 3] = [
    ModelFileSpec {
        name: "config.json",
        url: "https://huggingface.co/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2/resolve/main/config.json",
        sha256: "6300193cb75e01cf80c96decef7187dfb33094d97cc1490b7ead6ff134476e4e",
    },
    ModelFileSpec {
        name: "tokenizer.json",
        url: "https://huggingface.co/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2/resolve/main/tokenizer.json",
        sha256: "2c3387be76557bd40970cec13153b3bbf80407865484b209e655e5e4729076b8",
    },
    ModelFileSpec {
        name: "model.safetensors",
        url: "https://huggingface.co/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2/resolve/main/model.safetensors",
        sha256: "eaa086f0ffee582aeb45b36e34cdd1fe2d6de2bef61f8a559a1bbc9bd955917b",
    },
];

/// The whole registry, pinned: exactly the default model of D16/D23 today,
/// and an entry is immutable data of the binary — nothing is fetched that is
/// not listed here.
pub const MODELS: &[ModelSpec] = &[ModelSpec {
    id: DEFAULT_MODEL_ID,
    files: &DEFAULT_MODEL_FILES,
}];

/// The entry of `id`, or [`None`] when the registry does not list it — which
/// is the ONLY resolution of a configured id (D24: an unknown id is a warning
/// and the classifier stays off, never a different URL).
pub fn lookup(id: &str) -> Option<&'static ModelSpec> {
    let mut index: usize = 0;
    while index < MODELS.len() {
        if MODELS[index].id == id {
            return Some(&MODELS[index]);
        }
        index += 1;
    }
    return None;
}

#[test]
fn lookup_unknown_id_returns_none() {
    // An id the registry does not list resolves to NOTHING: not a guess, not
    // the closest entry, not the default one. The empty id and the near-miss
    // of the pinned id are misses too.
    assert!(lookup("some/other-model").is_none());
    assert!(lookup("").is_none());
    assert!(lookup("sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2-x").is_none());
    // The pinned id itself DOES resolve — the entry the miss must not be
    // confused with.
    match lookup(DEFAULT_MODEL_ID) {
        None => {
            panic!("the pinned default model id resolves in the registry");
        }
        Some(entry) => {
            assert!(entry.id == DEFAULT_MODEL_ID);
        }
    }
}

#[test]
fn the_registry_entries_are_the_default_model_alone() {
    // Exactly one entry, exactly its T1 files, every digest lowercase hex.
    assert!(MODELS.len() == 1);
    match MODELS.first() {
        None => {
            panic!("the registry has at least the default model");
        }
        Some(entry) => {
            assert!(entry.id == DEFAULT_MODEL_ID);
            let mut names: Vec<&str> = Vec::new();
            for file in entry.files {
                names.push(file.name);
                let digest = file.sha256;
                assert!(
                    digest.len() == 64
                        && digest.chars().all(|c| c.is_ascii_digit()
                            || (c.is_ascii_alphabetic() && c.is_ascii_lowercase())),
                    "the digest of [{}] is 64 lowercase hex characters: [{digest}]",
                    file.name
                );
                assert!(!file.url.is_empty() && file.url.starts_with(MODEL_URL_BASE));
            }
            assert!(names == ["config.json", "tokenizer.json", "model.safetensors"]);
        }
    }
}
