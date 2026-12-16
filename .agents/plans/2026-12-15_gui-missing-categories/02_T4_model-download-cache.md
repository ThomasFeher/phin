---
type: plan-task
title: Model registry, auto-download, sha256-verified cache in models/
id: T4
---
Plan: [02_plan.md](./02_plan.md)
# T4 - Model registry, download, cache in models/

**Depends on:** T3 (reads `ClassifierConfig`), T1 (`models/` spec exists in data-files.md)
**Provisional until:** -
**Size:** ~350 production LOC + ~200 test LOC, 4-5 files — the one dependency-heavy task; kept cohesive because registry+download+cache are one deliverable.
**Why:** D24/D29 — "downloaded automatically in case it is not already there", hash-pinned, into the data dir. Nothing else (T5) can run the model without this.
**Current state (verified):**
- Zero HTTP/TLS crates in the workspace (Cargo.lock greps empty); `sha2 = 0.11.1` already in `core/Cargo.toml` (used by `mail_annotate::annotation_id`).
- `fs_atomic::write_atomic_bytes:214` is the only atomic binary writer (temp+rename, `.bak` on non-empty previous, dirs auto-created).
- Pipe mode stdout is the protocol stream — any progress MUST go to stderr via the `report_stderr` pattern (`core/src/main.rs:311`); daemon startup already warns on stderr and continues.
- Startup call sites: daemon `core/src/main.rs` around `:311`/`:357`, pipe around `:439-466`.
**Already done / do not redo:** atomic write/backup machinery — reuse, don't re-implement; `ConfigIssue`/`ClassifierConfig` from T3; do not add config keys.
**Files:**
- Create: `core/src/technical/model_registry.rs`, `core/src/technical/model_store.rs`
- Modify: `core/Cargo.toml` (add `ureq` — `cargo add ureq`, current major; TLS via ureq default features), `core/src/technical/mod.rs` (module registration), `core/src/main.rs` (startup hook in BOTH daemon and pipe paths)
- Modify: `doc/architecture/data-files.md` — only if the T1 `models/` section needs the concrete default-id wording; otherwise leave.
- Read first: `core/src/technical/fs_atomic.rs` (full), `transport_cfg.rs` classifier resolver from T3, `core/src/main.rs:289-330` + `:439-466`.

**Interfaces:**
- Produces:
  - `model_registry.rs`:
    - `pub struct ModelFileSpec { pub name: &'static str, pub url: &'static str, pub sha256: &'static str }`
    - `pub struct ModelSpec { pub id: &'static str, pub files: &'static [ModelFileSpec] }`
    - `pub const MODELS: &[ModelSpec]` — exactly one entry: id `sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2`, base `https://huggingface.co/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2/resolve/main/<file>`, files `config.json`, `tokenizer.json`, `model.safetensors` each with a sha256 digest. **The three digests must be obtained at implementation time by downloading once and running `sha256sum` — never guessed; record them in the commit message (UNVERIFIED until then).**
    - `pub fn lookup(id: &str) -> Option<&'static ModelSpec>`
  - `model_store.rs`:
    - `pub enum ModelError { NotInRegistry(String), Downloaded(String), ChecksumMismatched { name: String, expected: String, got: String }, Unreadable(String) }` (Display impl)
    - `pub fn model_dir(data_dir: &Path, id: &str) -> PathBuf` = `data_dir.join("models").join(id)` (id used verbatim as nested path)
    - `pub fn ensure_model(data_dir: &Path, spec: &ModelSpec, on_progress: &mut dyn FnMut(&str)) -> Result<(), ModelError>` — production fetcher (ureq).
    - `pub fn ensure_model_with(data_dir: &Path, spec: &ModelSpec, on_progress: &mut dyn FnMut(&str), fetch: &dyn Fn(&str) -> Result<Box<dyn std::io::Read + Send>, String>) -> Result<(), ModelError>` — the seam used by tests.
    - `pub fn local_path(data_dir: &Path, spec: &ModelSpec, name: &str) -> PathBuf`
    - `pub fn sha256_hex(path: &Path) -> Result<String, ModelError>` (sha2 crate)
- Consumes: `ClassifierConfig` (T3), `fs_atomic::write_atomic_bytes`, `sha2`.

**Implementation brief:**
1. ureq settings: connect timeout 10 s, read timeout 60 s, `follow_location(true)`; one GET per file; size not capped except by disk.
2. `ensure_model_with`: for each file — if `local_path` exists AND `sha256_hex` matches → skip (no download). Else fetch(url) → read into Vec with a running sha2 hasher → mismatch → `ChecksumMismatched` (leave existing file UNTOUCHED, never partial) → on match `fs_atomic::write_atomic_bytes(&local_path, &bytes)` (progress line per file BEFORE fetch: `"downloading classifier model file {name}…"`; after verify: `"classifier model file {name} verified (sha256)"`).
3. Startup hook in both paths (daemon + pipe): when `ClassifierConfig.model = Some(id)`: `lookup` → `None` → `report_stderr("unknown classifier model id: {id} — classification stays off")` and continue; `Some(spec)` → `ensure_model` with `on_progress` = `report_stderr`; `Err(e)` → `report_stderr("classifier model download failed: {e} — classification stays off for this session")` and continue. NO other thread, no per-command re-download.
4. Never write progress to stdout in pipe mode (protocol) — stderr only.
**Pinned decisions:** D24 (registry pinning, start-time download, failure ⇒ warn+off), D29, D17 (None model ⇒ do nothing).
**Edge cases / failure modes:** corrupt cached file (sha mismatch on existing) → re-download overwrites atomically (`.bak` appears beside — acceptable for machine state, document in models/ spec if not already); network down → `Downloaded(String)` error, session rules-only; two startups racing (daemon lock already serializes — note the lock exists only in daemon mode; pipe sessions are per-invocation; write_atomic makes races last-writer-wins on a byte-identical file — harmless); digest files must be lowercase hex.
**Tests / acceptance criteria (unit tests in model_store.rs):**
- `ensure_model_with` + injectable fetcher:
  - `absent_files_download_then_verify`: fetcher returns known bytes with matching digests computed in-test → Ok, files exist, dir contains exactly the three files.
  - `corrupt_cache_is_repaired`: pre-write wrong bytes → fetcher returns good bytes → Ok, content replaced.
  - `checksum_mismatch_reports_expected_and_got_and_keeps_old_bytes`: fetcher returns wrong bytes → `ChecksumMismatched`, old file bytes unchanged.
  - `second_ensure_is_noop`: second call performs no fetch (fetcher panics on call).
- `lookup_unknown_id_returns_none` in model_registry.rs.
- `#[ignore] downloads_and_verifies_the_default_model`: production path against the real registry (documented: run `cargo test --workspace -- --ignored` manually once per machine).
**Success check:** `cargo test --workspace` green (ignored network test NOT part of the gate); `cargo fmt --all -- --check` clean; `cargo tree -p core` lists ureq + no C toolchain requirement beyond existing.
**Review focus:** never write partial bytes; sha of EXACT downloaded bytes; stderr-only progress; digest correctness (fetched, not copied from docs); both daemon AND pipe paths hook; failure ⇒ continue.
**Out of scope:** inference (T5), `add-category` (T6), config UI.
**References:** `transport_cfg.rs` classifier resolver (T3); `fs_atomic.rs:214`; `core/src/main.rs:311,357,439-466`; `data-files.md` models/ section (T1).
