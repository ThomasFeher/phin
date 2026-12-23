//! The download-and-cache machine of the decision model (issue #16, D24/D29).
//!
//! T1's `models/` section of `doc/architecture/data-files.md` fixes the shape
//! of the cache: `<data dir>/models/<registry-id>` holds EXACTLY the files of
//! the registry entry, written atomically (`fs_atomic`) and sha256-verified
//! against the pinned digest of [`crate::technical::model_registry`] before a
//! single byte lands. This module is only the CACHE and the FETCHER — the
//! inference that reads these files is T5, and nothing here ever interprets a
//! byte.
//!
//! The two fetchers are the point of the split: [`ensure_model`] is the
//! production one (ureq over HTTPS, the only HTTP in the workspace), and
//! [`ensure_model_with`] takes the fetch as a parameter so every interesting
//! behaviour — skip-when-verified, repair-when-corrupt, refuse-when-mismatched
//! — is unit-tested WITHOUT a network. The verification rule is the same in
//! both: the sha256 is computed over the EXACT bytes the fetch handed, a
//! mismatch leaves the old file byte-for-byte untouched, and a match goes
//! through [`crate::technical::fs_atomic::write_atomic_bytes`] (temporary file
//! plus rename, the previous version kept as `.bak` — machine state,
//! regenerable, never facts, exactly as `models/` of `data-files.md` says).

use crate::technical::model_registry::ModelSpec;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Why the model cache is not ready, carrying the plain text the caller
/// renders to stderr (pipe-mode stdout is the protocol stream — everything
/// here goes to stderr or into a return value, never into the protocol).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelError {
    /// The configured id is not in the registry: the classifier stays off
    /// (D24), and the id is carried so the warning can name it.
    NotInRegistry(String),
    /// The fetch itself could not happen (no network, a refused connection,
    /// a non-2xx answer, a read that broke): the session runs on rules and
    /// overrides only.
    Downloaded(String),
    /// The downloaded bytes are NOT the pinned bytes: both digests are
    /// carried, and the file that was there before was left untouched.
    ChecksumMismatched {
        /// The file name whose bytes failed.
        name: String,
        /// The pinned digest the registry demands.
        expected: String,
        /// The digest the fetched bytes actually have.
        got: String,
    },
    /// A cached file could not be read to be checked (it is not a regular
    /// file, it vanished between the check and the read, …).
    Unreadable(String),
}

impl std::fmt::Display for ModelError {
    fn fmt(&self, format: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            ModelError::NotInRegistry(id) => {
                write!(
                    format,
                    "the classifier model id [{id}] is not in the built-in registry"
                )
            }
            ModelError::Downloaded(text) => {
                write!(
                    format,
                    "the classifier model could not be downloaded: {text}"
                )
            }
            ModelError::ChecksumMismatched {
                name,
                expected,
                got,
            } => {
                write!(
                    format,
                    "the classifier model file [{name}] failed its sha256 check: expected [{expected}], the bytes downloaded have [{got}]"
                )
            }
            ModelError::Unreadable(text) => {
                write!(
                    format,
                    "the cached classifier model could not be read: {text}"
                )
            }
        }
    }
}

/// The cache directory of one registry id: `models/<id>` below the data dir,
/// with the id used VERBATIM — the `/` of the id nests the directory, exactly
/// as T1's `models/` row of `data-files.md` names it.
pub fn model_dir(data_dir: &Path, id: &str) -> PathBuf {
    return data_dir.join("models").join(id.to_string());
}

/// The cached path of one file of one entry.
pub fn local_path(data_dir: &Path, spec: &ModelSpec, name: &str) -> PathBuf {
    return model_dir(data_dir, spec.id).join(name.to_string());
}

/// The lowercase hex sha256 of the bytes of `path`, or [`ModelError::Unreadable`]
/// when they cannot be read.
pub fn sha256_hex(path: &Path) -> Result<String, ModelError> {
    use sha2::Digest;
    let bytes = match std::fs::read(path) {
        Err(reason) => {
            let shown = format!("{}", path.display());
            return Err(ModelError::Unreadable(format!("{shown}: {reason}")));
        }
        Ok(bytes) => bytes,
    };
    return Ok(hex_of(&sha2::Sha256::digest(bytes)));
}

/// The lowercase hex of a digest.
fn hex_of(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    for byte in bytes {
        match write!(text, "{byte:02x}") {
            Err(_) => {}
            Ok(_) => {}
        }
    }
    return text;
}

/// The production fetcher: one HTTPS GET, ureq with a 10 s connect timeout
/// and a 60 s per-read timeout (T4's brief), redirect following ON (ureq's
/// own default of at most ten hops, the `follow_location(true)` of the
/// brief). A non-2xx answer is an error (ureq's `http_status_as_error`
/// default), and the body is handed on as a reader so the caller can hash
/// while streaming — the 470 MB of the default model never sit in memory
/// twice.
///
/// The `Option<u64>` in front of the reader is the response's
/// `Content-Length` when the server offers one (ureq reports `None` for a
/// gzip-encoded or chunked body): the byte progress of issue #21 (D3-A)
/// counts against it, and its absence is the spec-sanctioned fallback —
/// milestone lines only, no byte counters.
///
/// `pub(crate)` beyond this module because `protocol::analysis_work` routes
/// the SESSION's own download through [`ensure_model_with`] to stream byte
/// events live; the production verb of this module stays [`ensure_model`].
pub(crate) fn ureq_fetch(url: &str) -> Result<(Option<u64>, Box<dyn Read + Send>), String> {
    let config = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .build();
    let agent: ureq::Agent = config.into();
    match agent.get(url).call() {
        Err(reason) => {
            return Err(format!("{reason}"));
        }
        Ok(response) => {
            let (_parts, body) = response.into_parts();
            // `content_length` BEFORE the reader is taken: the same answer,
            // now with the promised size (when the server carried one).
            let length = body.content_length();
            return Ok((length, Box::new(body.into_reader())));
        }
    }
}

/// What one download reports as it happens (issue #21, D3-A/D14-A): a
/// per-file MILESTONE line (the text shape [`ensure_model`] keeps for its
/// text-only callers) and the THROTTLED byte counters of a file whose size
/// the server promised. `done`/`total` of a `Bytes` event are cumulative and
/// monotonic per file, the final one carrying `done == total` exactly; no
/// `Bytes` event is ever emitted when the fetch carried no `Content-Length`
/// (the milestone lines are then the whole report, the fallback the brief
/// sanctions).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadEvent {
    /// One milestone text: the line BEFORE a file's fetch and the line
    /// AFTER its verification.
    Milestone(String),
    /// Cumulative bytes of one file against the size its fetch promised.
    Bytes {
        /// The file being downloaded, the registry's own name.
        file: String,
        /// Bytes read so far, cumulative over this one file's fetch.
        done: u64,
        /// The size promised (never below `done`; it equals `done` when the
        /// server sent more than it promised).
        total: u64,
    },
}

/// Ensure the cache holds every file of `spec`, fetching what is missing:
/// the production ureq route of [`ensure_model_with`], kept text-only for
/// callers that can only show a line (the milestone variant; the byte
/// variant of this route has no text-only caller that can act on it — the
/// session's live streaming goes through `ensure_model_with` directly,
/// `protocol::analysis_work`).
pub fn ensure_model(
    data_dir: &Path,
    spec: &ModelSpec,
    on_progress: &mut dyn FnMut(&str),
) -> Result<(), ModelError> {
    let mut milestone_only = |event: DownloadEvent| match event {
        DownloadEvent::Milestone(text) => on_progress(&text),
        DownloadEvent::Bytes { .. } => {}
    };
    return ensure_model_with(data_dir, spec, &mut milestone_only, &ureq_fetch);
}

/// Progress is a [`DownloadEvent::Milestone`] line per fetched file, BEFORE
/// the fetch and after the verification; a skipped, already-verified file
/// says nothing. While a fetch runs, a THROTTLED stream of
/// [`DownloadEvent::Bytes`] events rides the same callback whenever the
/// server promised a `Content-Length` (issue #21, D14-A: at most one event
/// per 1% of the promised bytes, plus the final `done == total` event);
/// a fetch that promised NO size emits milestone lines alone.
pub fn ensure_model_with(
    data_dir: &Path,
    spec: &ModelSpec,
    on_progress: &mut dyn FnMut(DownloadEvent),
    fetch: &dyn Fn(&str) -> Result<(Option<u64>, Box<dyn Read + Send>), String>,
) -> Result<(), ModelError> {
    for file in spec.files {
        let path = local_path(data_dir, spec, file.name);
        // A cached file that already IS the pinned bytes is done: no fetch,
        // no write, no progress line.
        match sha256_hex(&path) {
            Ok(got) => {
                if got == file.sha256 {
                    continue;
                }
            }
            Err(_) => {}
        }
        on_progress(DownloadEvent::Milestone(format!(
            "downloading classifier model file {}…",
            file.name
        )));
        let bytes = match fetch(file.url) {
            Err(reason) => {
                return Err(ModelError::Downloaded(reason));
            }
            Ok((content_length, mut reader)) => {
                // Read AND hash in the same pass: the sha256 is computed over
                // the exact bytes the fetch handed, never over a re-read of a
                // file that could have changed underneath.
                let mut hasher = <sha2::Sha256 as sha2::Digest>::new();
                let mut bytes = Vec::<u8>::new();
                let mut buffer = [0u8; 8 * 1024];
                // The byte accounting of issue #21 (D14-A): one event per
                // crossed 1% of the promised size, NEVER one per read. A
                // fetch that promised no size counts nothing at all — the
                // milestone lines are its whole report (the fallback the
                // brief sanctions; no `Bytes` event can promise a total the
                // server never promised).
                let step: u64 = match content_length {
                    Some(promised) => {
                        let hundredth = promised / 100;
                        if hundredth < 1 { 1 } else { hundredth }
                    }
                    None => 0,
                };
                let mut done: u64 = 0;
                // The `done` of the LAST `Bytes` event emitted (never
                // re-issued); `0` before the first.
                let mut emitted: u64 = 0;
                let mut next_at: u64 = step;
                loop {
                    match reader.read(&mut buffer) {
                        Err(reason) => {
                            if reason.kind() == std::io::ErrorKind::Interrupted {
                                continue;
                            }
                            let text = format!("{reason}");
                            return Err(ModelError::Downloaded(text));
                        }
                        Ok(0) => {
                            break;
                        }
                        Ok(got) => {
                            sha2::Digest::update(&mut hasher, &buffer[..got]);
                            bytes.extend_from_slice(&buffer[..got]);
                            match content_length {
                                None => {}
                                Some(promised) => {
                                    done += got as u64;
                                    // A server that sends MORE than it
                                    // promised is shown a total that never
                                    // undercounts: the `total` of one event
                                    // is at least its own `done`.
                                    if done > emitted && (done >= next_at || done >= promised) {
                                        emitted = done;
                                        next_at = done + step;
                                        let shown = if promised > done { promised } else { done };
                                        on_progress(DownloadEvent::Bytes {
                                            file: file.name.to_string(),
                                            done,
                                            total: shown,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
                // The FINAL event, exactly `done == total`, when the reads
                // ended short of the last throttle point: the math above can
                // never skip it, and a fetch that already crossed the last
                // point does not repeat it.
                match content_length {
                    None => {}
                    Some(promised) => {
                        if done > emitted {
                            let shown = if promised > done { promised } else { done };
                            on_progress(DownloadEvent::Bytes {
                                file: file.name.to_string(),
                                done,
                                total: shown,
                            });
                        }
                    }
                }
                let got = hex_of(&sha2::Digest::finalize(hasher));
                if got != file.sha256 {
                    return Err(ModelError::ChecksumMismatched {
                        name: file.name.to_string(),
                        expected: file.sha256.to_string(),
                        got,
                    });
                }
                bytes
            }
        };
        match crate::technical::fs_atomic::write_atomic_bytes(&path, &bytes) {
            Err(reason) => {
                let text = format!("{reason:?}");
                return Err(ModelError::Downloaded(text));
            }
            Ok(_) => {}
        }
        on_progress(DownloadEvent::Milestone(format!(
            "classifier model file {} verified (sha256)",
            file.name
        )));
    }
    return Ok(());
}

#[cfg(test)]
const SCRATCH_PARENT: &str = "test-scratch-model-store";

/// The scratch root of one test process: `p<pid>` below the parent — the
/// segment that makes two concurrent `cargo test` runs of this workspace
/// (GitHub issue #11) unable to collide on one directory. The machinery
/// below is this module's OWN copy, as every technical module carries.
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

/// How many tries [`create_scratch_dir`] gets, the bounded retry of the
/// GitHub-issue-#11 shape shared by the other technical modules.
#[cfg(test)]
const SCRATCH_CREATE_ATTEMPTS: u64 = 5;

/// Create `dir` with every missing segment above it, bounded-retrying and
/// verifying the leaf after EVERY attempt: a sibling test's cleanup can drop
/// the transiently EMPTY root mid-call, the retry recreates it, and a leaf
/// still missing at the end panics rather than letting a test run without its
/// directory.
#[cfg(test)]
fn create_scratch_dir(dir: &std::path::Path) {
    sweep_dead_scratch_segments();
    let mut tries: u64 = 0;
    while tries < SCRATCH_CREATE_ATTEMPTS {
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
        "cannot create the scratch directory of a model-store test after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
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

/// The same path [`scratch_dir`] gave, WITHOUT creating it — for the removal
/// at the end of a test, so no test can reach another test's tree.
#[cfg(test)]
fn scratch_below_root(name: &str) -> std::path::PathBuf {
    return scratch_root().join(name);
}

/// Remove `dir` and everything below it, ignoring failures, then this
/// module's own root and parent once the last test of this process is done
/// (still in use while siblings run, so the removal is then simply refused).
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
    // Deepest first: a directory can only be removed once it is empty.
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

/// The in-memory stand-ins of the three registry files: known bytes, so the
/// digest of a fetch is KNOWN without a network.
#[cfg(test)]
const GOOD_BYTES: [(&str, &[u8]); 3] = [
    ("config.json", b"{\"fake\":\"config\"}" as &[u8]),
    (
        "tokenizer.json",
        b"{\"fake\":\"tokenizer\",\"bytes\":[0,1,2]}" as &[u8],
    ),
    ("model.safetensors", b"FAKE-SAFETENSOR-BYTES" as &[u8]),
];

/// The lowercase hex sha256 of these bytes — the digest an in-test entry
/// pins, computed IN-TEST (never the registry's pinned digest, which belongs
/// to bytes this test does not have).
#[cfg(test)]
fn good_sha(bytes: &[u8]) -> String {
    use sha2::Digest;
    return hex_of(&sha2::Sha256::digest(bytes));
}

/// One test entry: the same three file NAMES as the real registry, digests
/// computed in-test from [`GOOD_BYTES`]. The entry LEAKS, because the spec
/// type names `&'static` data and a handful of tiny leaks per test process is
/// the cheap way to build one at runtime.
#[cfg(test)]
fn test_spec() -> ModelSpec {
    let mut files = Vec::<crate::technical::model_registry::ModelFileSpec>::new();
    for (name, bytes) in GOOD_BYTES.iter() {
        let digest = good_sha(bytes);
        files.push(crate::technical::model_registry::ModelFileSpec {
            name: name.to_string().leak(),
            url: format!("https://invalid.invalid/{name}").leak(),
            sha256: digest.leak(),
        });
    }
    return ModelSpec {
        id: "test-model-store/model",
        files: files.leak(),
    };
}

/// A fetcher answering every known url with its known bytes and the length
/// of those bytes (the seam shape of [`ensure_model_with`], issue #21),
/// RECORDING every url it was asked for.
#[cfg(test)]
fn good_fetcher() -> (
    std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    impl Fn(&str) -> Result<(Option<u64>, Box<dyn Read + Send>), String>,
) {
    use std::cell::RefCell;
    use std::rc::Rc;
    let asked = Rc::new(RefCell::new(Vec::<String>::new()));
    let asked_for_fetcher = asked.clone();
    let by_url: std::collections::HashMap<String, Vec<u8>> = GOOD_BYTES
        .iter()
        .map(|(name, bytes)| (format!("https://invalid.invalid/{name}"), bytes.to_vec()))
        .collect();
    let fetcher = move |url: &str| -> Result<(Option<u64>, Box<dyn Read + Send>), String> {
        asked_for_fetcher.borrow_mut().push(url.to_string());
        match by_url.get(url) {
            None => {
                return Err(format!("the test fetcher knows nothing about [{url}]"));
            }
            Some(bytes) => {
                let length = bytes.len() as u64;
                return Ok((Some(length), Box::new(std::io::Cursor::new(bytes.clone()))));
            }
        }
    };
    return (asked, fetcher);
}

/// A reader handing out at most `chunk` bytes per `read` — the fake of a
/// network body arriving in small pieces, where a Cursor hands EVERYTHING
/// in one read and could never show a read loop iterating.
#[cfg(test)]
struct ChunkReader {
    bytes: Vec<u8>,
    position: usize,
    chunk: usize,
}

#[cfg(test)]
impl Read for ChunkReader {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        if self.position >= self.bytes.len() {
            return Ok(0);
        }
        let remaining = self.bytes.len() - self.position;
        let take = std::cmp::min(std::cmp::min(into.len(), remaining), self.chunk);
        into[..take].copy_from_slice(&self.bytes[self.position..self.position + take]);
        self.position += take;
        return Ok(take);
    }
}

/// One test entry with exactly ONE file of `bytes`, the digest computed
/// in-test — for the byte-progress tests, whose file must be bigger than
/// the tiny stand-ins of [`GOOD_BYTES`] without a 470 MB fixture.
#[cfg(test)]
fn one_file_spec(name: &str, bytes: &[u8]) -> ModelSpec {
    let digest = good_sha(bytes);
    let files = vec![crate::technical::model_registry::ModelFileSpec {
        name: name.to_string().leak(),
        url: format!("https://invalid.invalid/{name}").leak(),
        sha256: digest.leak(),
    }];
    return ModelSpec {
        id: "test-model-store/one-file",
        files: files.leak(),
    };
}

/// The names of the files directly below `dir`, sorted (for the "exactly the
/// three files" pin — no temporary sibling, no `.bak` without a previous).
#[cfg(test)]
fn names_below(dir: &std::path::Path) -> Vec<String> {
    let mut names = Vec::<String>::new();
    match std::fs::read_dir(dir) {
        Err(_) => {
            return names;
        }
        Ok(entries) => {
            for entry in entries {
                match entry {
                    Err(_) => {}
                    Ok(one) => match one.path().file_name() {
                        None => {}
                        Some(given) => names.push(given.to_string_lossy().to_string()),
                    },
                }
            }
        }
    }
    names.sort();
    return names;
}

#[test]
fn absent_files_download_then_verify() {
    // NOTHING cached: all three files come down, land with their known
    // bytes, and the directory holds EXACTLY the three — no temporary
    // sibling, no `.bak` (no previous version existed to keep).
    let spec = test_spec();
    let scratch = scratch_dir("absent_files_download_then_verify");
    let (asked, fetcher) = good_fetcher();
    let mut progress = Vec::<String>::new();
    let mut byte_events = Vec::<(String, u64, u64)>::new();
    let outcome = ensure_model_with(
        &scratch,
        &spec,
        &mut |event| match event {
            DownloadEvent::Milestone(text) => progress.push(text.to_string()),
            DownloadEvent::Bytes { file, done, total } => {
                byte_events.push((file.to_string(), done, total))
            }
        },
        &fetcher,
    );
    match outcome {
        Err(reason) => {
            remove_scratch(scratch_below_root("absent_files_download_then_verify"));
            panic!("the download of all three files should work: {reason}");
        }
        Ok(()) => {}
    }
    assert!(asked.borrow().len() == 3, "every file was fetched once");
    for (name, bytes) in GOOD_BYTES.iter() {
        let path = local_path(&scratch, &spec, name);
        match std::fs::read(&path) {
            Err(_) => {
                remove_scratch(scratch_below_root("absent_files_download_then_verify"));
                panic!("the file [{name}] should exist");
            }
            Ok(got) => {
                assert!(
                    got == bytes.to_vec(),
                    "the file [{name}] holds the fetched bytes"
                );
            }
        }
    }
    assert!(
        names_below(&model_dir(&scratch, spec.id))
            == ["config.json", "model.safetensors", "tokenizer.json"],
        "the cache directory holds exactly the three files"
    );
    // The progress lines are the ones the brief names: BEFORE the fetch and
    // AFTER the verification.
    assert!(
        progress.contains(&"downloading classifier model file config.json…".to_string()),
        "a fetch is announced before it starts: {progress:?}"
    );
    assert!(
        progress.contains(&"classifier model file config.json verified (sha256)".to_string()),
        "a fetch is announced after its sha256 matched: {progress:?}"
    );
    // The seam promised a `Content-Length` for every file, so every fetched
    // file ends its fetch with exactly one final byte event, `done == total`
    // (the tiny test files fit inside ONE 1% step, so that final event is
    // their only one).
    for (name, bytes) in GOOD_BYTES.iter() {
        let finals: Vec<&(String, u64, u64)> = byte_events
            .iter()
            .filter(|(file, done, total)| file == name && done == total)
            .collect();
        assert!(
            finals.len() == 1,
            "exactly one final byte event for [{name}]: {byte_events:?}"
        );
        assert!(
            finals[0].1 == bytes.len() as u64 && finals[0].2 == bytes.len() as u64,
            "the final byte event of [{name}] ends at exactly its byte count: {byte_events:?}"
        );
    }
    remove_scratch(scratch_below_root("absent_files_download_then_verify"));
}

#[test]
fn corrupt_cache_is_repaired() {
    // The repair edge of the brief: a cached file holding the WRONG bytes
    // (corrupt) is re-fetched and replaced atomically; the corrupt bytes
    // appear beside the target as `.bak`, which `models/` of `data-files.md`
    // accepts as machine state.
    let spec = test_spec();
    let scratch = scratch_dir("corrupt_cache_is_repaired");
    match std::fs::create_dir_all(model_dir(&scratch, spec.id)) {
        Err(_) => {
            remove_scratch(scratch_below_root("corrupt_cache_is_repaired"));
            panic!("cannot create the cache directory");
        }
        Ok(_) => {}
    }
    let target = local_path(&scratch, &spec, "config.json");
    let corrupt = b"this is not the pinned config.json at all".to_vec();
    match std::fs::write(&target, &corrupt) {
        Err(_) => {
            remove_scratch(scratch_below_root("corrupt_cache_is_repaired"));
            panic!("cannot write the corrupt cached file");
        }
        Ok(_) => {}
    }
    // The other two files ARE the pinned bytes already: only the corrupt one
    // may be re-fetched.
    for (name, bytes) in GOOD_BYTES.iter() {
        if *name == "config.json" {
            continue;
        }
        match std::fs::write(local_path(&scratch, &spec, name), bytes) {
            Err(_) => {
                remove_scratch(scratch_below_root("corrupt_cache_is_repaired"));
                panic!("cannot write the good cached file [{name}]");
            }
            Ok(_) => {}
        }
    }
    let (asked, fetcher) = good_fetcher();
    match ensure_model_with(&scratch, &spec, &mut |_| {}, &fetcher) {
        Err(reason) => {
            remove_scratch(scratch_below_root("corrupt_cache_is_repaired"));
            panic!("the corrupt cache should be repaired: {reason}");
        }
        Ok(()) => {}
    }
    assert!(
        asked.borrow().len() == 1,
        "only the corrupt file is re-fetched"
    );
    match std::fs::read(&target) {
        Err(_) => {
            remove_scratch(scratch_below_root("corrupt_cache_is_repaired"));
            panic!("the repaired target must exist");
        }
        Ok(got) => {
            assert!(
                got == GOOD_BYTES[0].1.to_vec(),
                "the target holds the good bytes now"
            );
        }
    }
    let bak = std::path::PathBuf::from(format!("{}.bak", target.to_string_lossy()));
    match std::fs::read(&bak) {
        Err(_) => {
            remove_scratch(scratch_below_root("corrupt_cache_is_repaired"));
            panic!("the corrupt bytes the repair replaced appear as .bak");
        }
        Ok(old) => {
            assert!(old == corrupt);
        }
    }
    remove_scratch(scratch_below_root("corrupt_cache_is_repaired"));
}

#[test]
fn checksum_mismatch_reports_expected_and_got_and_keeps_old_bytes() {
    // A fetch whose bytes are NOT the pinned ones is refused with BOTH
    // digests, the old file stays EXACTLY as it was, and the loop stops at
    // the first failure — no other file is fetched after it.
    let spec = test_spec();
    let scratch = scratch_dir("checksum_mismatch");
    match std::fs::create_dir_all(model_dir(&scratch, spec.id)) {
        Err(_) => {
            remove_scratch(scratch_below_root("checksum_mismatch"));
            panic!("cannot create the cache directory");
        }
        Ok(_) => {}
    }
    let target = local_path(&scratch, &spec, "config.json");
    let old = b"old cached bytes that must survive".to_vec();
    match std::fs::write(&target, &old) {
        Err(_) => {
            remove_scratch(scratch_below_root("checksum_mismatch"));
            panic!("cannot write the old cached file");
        }
        Ok(_) => {}
    }
    let wrong = b"definitely not the pinned bytes".to_vec();
    let wrong_sha = good_sha(&wrong);
    let asked = std::rc::Rc::new(std::cell::RefCell::new(0usize));
    let asked_for_fetcher = asked.clone();
    let fetcher = move |_url: &str| -> Result<(Option<u64>, Box<dyn Read + Send>), String> {
        *asked_for_fetcher.borrow_mut() += 1;
        let length = wrong.len() as u64;
        return Ok((Some(length), Box::new(std::io::Cursor::new(wrong.clone()))));
    };
    match ensure_model_with(&scratch, &spec, &mut |_| {}, &fetcher) {
        Ok(()) => {
            remove_scratch(scratch_below_root("checksum_mismatch"));
            panic!("a mismatched fetch must be refused");
        }
        Err(reason) => match reason {
            ModelError::ChecksumMismatched {
                name,
                expected,
                got,
            } => {
                assert!(name == "config.json");
                assert!(
                    expected == good_sha(GOOD_BYTES[0].1),
                    "expected is the pinned digest"
                );
                assert!(got == wrong_sha, "got is the digest of the fetched bytes");
            }
            other => {
                remove_scratch(scratch_below_root("checksum_mismatch"));
                panic!("the refusal must be a checksum mismatch, not [{other}]");
            }
        },
    }
    assert!(
        *asked.borrow() == 1,
        "the loop stops at the first mismatched file"
    );
    match std::fs::read(&target) {
        Err(_) => {
            remove_scratch(scratch_below_root("checksum_mismatch"));
            panic!("the old file must survive the refused fetch");
        }
        Ok(kept) => {
            assert!(kept == old, "the old bytes are EXACTLY what they were");
        }
    }
    remove_scratch(scratch_below_root("checksum_mismatch"));
}

#[test]
fn byte_events_are_throttled_and_end_at_exactly_total() {
    // The acceptance of issue #21 (D14-A): a fetch that promises 8192 bytes
    // and arrives in 4 KiB pieces reports CUMULATIVE byte counters, never
    // one event per read, with the final event at EXACTLY the promised
    // total — and the verify milestone still lands exactly once.
    let bytes: Vec<u8> = (0..8192usize).map(|one| (one % 251) as u8).collect();
    let spec = one_file_spec("model.safetensors", &bytes);
    let scratch = scratch_dir("byte_events_throttled");
    let promised = bytes.len() as u64;
    let held = bytes.to_vec();
    let fetcher = move |_url: &str| -> Result<(Option<u64>, Box<dyn Read + Send>), String> {
        return Ok((
            Some(promised),
            Box::new(ChunkReader {
                bytes: held.to_vec(),
                position: 0,
                chunk: 4 * 1024,
            }),
        ));
    };
    let mut milestones = Vec::<String>::new();
    let mut byte_events = Vec::<(u64, u64)>::new();
    match ensure_model_with(
        &scratch,
        &spec,
        &mut |event| match event {
            DownloadEvent::Milestone(text) => milestones.push(text),
            DownloadEvent::Bytes { file, done, total } => {
                assert!(file == "model.safetensors", "the event names its file");
                byte_events.push((done, total));
            }
        },
        &fetcher,
    ) {
        Err(reason) => {
            remove_scratch(scratch_below_root("byte_events_throttled"));
            panic!("the throttled download should succeed: {reason}");
        }
        Ok(()) => {}
    }
    // Throttled AT SOURCE: two 4 KiB reads of an 8 KiB file may never blow
    // up into one event per read — at most one event per crossing 1% step
    // plus the final one (here: at most a handfull, never 8192/4096+… per
    // byte counts).
    assert!(
        byte_events.len() <= 8,
        "throttled to well below one event per read: {byte_events:?}"
    );
    // Cumulative, monotonic, never past the promised total, ending EXACTLY
    // at the promised total.
    let mut last_done: u64 = 0;
    for (done, total) in byte_events.iter() {
        assert!(
            *total == promised,
            "the promised total never moves: {byte_events:?}"
        );
        assert!(
            *done > last_done,
            "cumulative and strictly increasing: {byte_events:?}"
        );
        assert!(
            *done <= *total,
            "never past the promised total: {byte_events:?}"
        );
        last_done = *done;
    }
    assert!(
        byte_events[byte_events.len() - 1].0 == promised,
        "the last byte event ends at exactly total: {byte_events:?}"
    );
    assert!(
        byte_events
            .iter()
            .filter(|(done, _total)| *done == promised)
            .count()
            == 1,
        "the final done == total event lands exactly once: {byte_events:?}"
    );
    // The milestones: the fetch line and the VERIFY line, each exactly once.
    assert!(
        milestones
            .iter()
            .filter(|text| text.starts_with("downloading classifier model file"))
            .count()
            == 1,
        "one start milestone: {milestones:?}"
    );
    assert!(
        milestones
            .iter()
            .filter(|text| text.contains("verified (sha256)"))
            .count()
            == 1,
        "the verify milestone is reported once: {milestones:?}"
    );
    remove_scratch(scratch_below_root("byte_events_throttled"));
}

#[test]
fn a_fetch_without_content_length_reports_milestones_only() {
    // The fallback the brief sanctions (and the gzip/chunked edge): a fetch
    // that promises NO size emits no byte counters at all — the milestone
    // lines are the whole report, and the download still verifies.
    let bytes: Vec<u8> = b"bytes-without-a-promised-length".to_vec();
    let spec = one_file_spec("tokenizer.json", &bytes);
    let scratch = scratch_dir("no_content_length");
    let held = bytes.to_vec();
    let fetcher = move |_url: &str| -> Result<(Option<u64>, Box<dyn Read + Send>), String> {
        return Ok((None, Box::new(std::io::Cursor::new(held.to_vec()))));
    };
    let mut milestones = Vec::<String>::new();
    let mut byte_events = 0usize;
    match ensure_model_with(
        &scratch,
        &spec,
        &mut |event| match event {
            DownloadEvent::Milestone(text) => milestones.push(text),
            DownloadEvent::Bytes { .. } => byte_events += 1,
        },
        &fetcher,
    ) {
        Err(reason) => {
            remove_scratch(scratch_below_root("no_content_length"));
            panic!("the sizeless download should succeed: {reason}");
        }
        Ok(()) => {}
    }
    assert!(
        byte_events == 0,
        "no byte counters without a promised total"
    );
    assert!(
        milestones.len() == 2
            && milestones[0].starts_with("downloading classifier model file")
            && milestones[1].contains("verified (sha256)"),
        "milestones only, exactly the two of the old shape: {milestones:?}"
    );
    remove_scratch(scratch_below_root("no_content_length"));
}

#[test]
fn second_ensure_is_noop() {
    // A warm cache downloads NOTHING a second time: the fetcher of the
    // second call panics the test if it is asked once.
    let spec = test_spec();
    let scratch = scratch_dir("second_ensure_is_noop");
    let (_asked, fetcher) = good_fetcher();
    match ensure_model_with(&scratch, &spec, &mut |_| {}, &fetcher) {
        Err(reason) => {
            remove_scratch(scratch_below_root("second_ensure_is_noop"));
            panic!("the first ensure should work: {reason}");
        }
        Ok(()) => {}
    }
    let panicking = |_url: &str| -> Result<(Option<u64>, Box<dyn Read + Send>), String> {
        panic!("a warm cache performs no fetch");
    };
    match ensure_model_with(&scratch, &spec, &mut |_| {}, &panicking) {
        Err(reason) => {
            remove_scratch(scratch_below_root("second_ensure_is_noop"));
            panic!("the second ensure should be a no-op: {reason}");
        }
        Ok(()) => {}
    }
    remove_scratch(scratch_below_root("second_ensure_is_noop"));
}

/// This module's production route against the REAL registry, fetching the
/// real ~470 MB default model into the cache. IGNORED on purpose (T4's
/// brief): the workspace gate never touches the network. Run it manually
/// ONCE PER MACHINE with `cargo test --workspace -- --ignored`.
#[test]
#[ignore]
fn downloads_and_verifies_the_default_model() {
    let spec = match crate::technical::model_registry::lookup(
        crate::technical::model_registry::DEFAULT_MODEL_ID,
    ) {
        None => {
            panic!("the default model id resolves in the registry");
        }
        Some(entry) => entry,
    };
    let scratch = scratch_dir("downloads_and_verifies_the_default_model");
    let mut progress = Vec::<String>::new();
    match ensure_model(&scratch, spec, &mut |text| progress.push(text.to_string())) {
        Err(reason) => {
            remove_scratch(scratch_below_root(
                "downloads_and_verifies_the_default_model",
            ));
            panic!("the real download of the default model failed: {reason}");
        }
        Ok(()) => {}
    }
    assert!(
        progress.len() >= 6,
        "three fetches, two progress lines each"
    );
    for file in spec.files {
        match sha256_hex(&local_path(&scratch, spec, file.name)) {
            Err(reason) => {
                remove_scratch(scratch_below_root(
                    "downloads_and_verifies_the_default_model",
                ));
                panic!("the cached [{}] cannot be checked: {reason}", file.name);
            }
            Ok(got) => {
                assert!(
                    got == file.sha256,
                    "the cached [{}] is the pinned bytes",
                    file.name
                );
            }
        }
    }
    // The cache is warm: the second run downloads nothing, on the seam so no
    // ureq request can sneak past the pin.
    let panicking = |_url: &str| -> Result<(Option<u64>, Box<dyn Read + Send>), String> {
        panic!("the second run of the real cache downloads nothing");
    };
    match ensure_model_with(&scratch, spec, &mut |_| {}, &panicking) {
        Err(reason) => {
            remove_scratch(scratch_below_root(
                "downloads_and_verifies_the_default_model",
            ));
            panic!("the second run should be a no-op: {reason}");
        }
        Ok(()) => {}
    }
    remove_scratch(scratch_below_root(
        "downloads_and_verifies_the_default_model",
    ));
}
