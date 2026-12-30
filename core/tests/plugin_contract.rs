// ============================================================================
// Plan item 7.1 — THE SHARED PLUGIN CONTRACT HARNESS.
//
// This file is the ONE contract harness of decision D4: it drives an example
// plugin through the core's OWN host code (`ExecImporter`, `import_file`,
// `plugin_proc::start`), never through a re-implementation of the wire. The
// example under test is `plugins/importer-rust`, the shipped Rust plugin of
// plan item 7.1, TOGETHER WITH `plugins/importer-python`, the shipped Python
// plugin of plan item 7.2: the five `contract_legs` below are THE SAME five legs
// for every example, and plan item 7.3 (the analysis example) joins them —
// hence the exported-looking (module-private) names `contract_legs`,
// `plugin_bin`, `sample_copy`, `host_argv`, `expected_statements`: the later
// tasks call THESE.
//
// WHY THE HOST CODE AND NOT A SPAWNED SESSION: the plugin framing is plain
// JSON-Lines over the child's three pipes (`plugin-protocol.md`), and the
// core already owns the bounded pump, the timeout, the stderr capture and the
// id computation. Asserting through `import_file` pins all of that at once:
// the plugin's `source` basename is what the core's content-hash id is built
// from, `accepted_by` carries the `kind` the plugin reported, and a plugin
// that answers an `error` line surfaces as the typed `ImportError::Failed`.
//
// THE SAMPLE IS COPIED, NEVER EDITED IN PLACE: `testdata/` is read-only
// (`plan.md:20-21`) and the example's own `plugins/importer-rust/sample/`
// holds the same bytes the harness asserts on, so the copy under the scratch
// dir is what a plugin is asked to read — and the copy keeps the file's NAME,
// because `source` (and therefore every expected id) is the basename.
//
// Scratch dirs live under the MODULE-PRIVATE parent
// `test-scratch-plugin-contract` (no shared parent, so no test's cleanup can
// delete another module's tree), AND below the PER-PROCESS segment `p<pid>`
// under that parent (GitHub issue #11, the pattern of
// `core/src/technical/fs_atomic.rs`): two concurrent `cargo test --workspace`
// runs share even the module-private parent, so the process id is what no
// other run can name or remove. EVERY wait is BOUNDED — the plugin
// conversation carries its own window, and the legs finish every child they
// start — and `cleanup` runs on EVERY path, so no plugin child outlives its
// test and no scratch dir is left behind.
// ============================================================================

use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;

use core::domain::category;
use core::domain::result::Cell;
use core::domain::result::Kind;
use core::domain::result::Table;
use core::domain::transaction;
use core::domain::transaction::Transaction;
use core::technical::analyse_categories;
use core::technical::analysis_host;
use core::technical::id;
use core::technical::importer_host;
use core::technical::importer_host::ImportError;
use core::technical::importer_host::ProbeKind;
use core::technical::plugin_proc;
use core::technical::plugin_proc::LineRead;
use core::technical::render;
use core::technical::view;

/// The MODULE-PRIVATE scratch parent of this suite, below the package
/// directory; every test owns a directory named for itself, and the PROCESS
/// segment below it keeps two concurrent runs of the suite apart (GitHub
/// issue #11).
const SCRATCH_PARENT: &str = "test-scratch-plugin-contract";

/// The example plugin's identity AS CONFIGURED: the plugin's own `name` slot
/// is logging only, the CORE's identity is the configured name the harness
/// hands to `ExecImporter`.
const PLUGIN_NAME: &str = "importer-rust";

/// The identity of the PYTHON example of plan item 7.2, configured the same
/// way. Its own `name` slot on the wire is its business; the core's identity
/// for it is this string, which is what `accepted_by` and the typed failure
/// name.
const PYTHON_PLUGIN_NAME: &str = "importer-python";

/// The one dialect the example plugin recognizes, pinned by the task.
const KIND: &str = "simple-csv";

/// The directory of the shipped Rust example of plan item 7.1 — the anchor
/// [`repo_file`] walks up to, and the directory holding its `sample/`.
const RUST_EXAMPLE_DIR: &str = "plugins/importer-rust";

/// The directory of the shipped Python example of plan item 7.2, which is
/// NEVER a Cargo package (decision D2) and so is resolved through
/// [`repo_file`], never through [`plugin_bin`].
const PYTHON_EXAMPLE_DIR: &str = "plugins/importer-python";

/// The sample file name each example ships below its OWN `sample/` directory,
/// byte-identically (decision D6 — the duplication is intentional, every
/// example directory must stay self-contained copy-paste material, decision
/// D3). It is the plugin's documented sample and the harness' expected-
/// transaction set (`expected_statements`) at the same time, and the copy keeps
/// the name because `source` — and therefore every expected id — is the
/// BASENAME of the file the plugin read.
const SAMPLE_NAME: &str = "statement.csv";

/// The scratch MACHINERY of this module — its OWN copy, like every other
/// module's, so no module's test setup depends on another module's file: a
/// DEAD-PID SWEEP of the scratch parent plus a creation that is ROBUST and,
/// if it cannot be made robust, FAILS LOUD. Both exist because of the flake
/// the cycle-2 review reproduced under genuinely concurrent
/// `cargo test --workspace` runs of GitHub issue #11.

/// How many times [`create_scratch_dir`] tries to build its directory, and
/// how many milliseconds it waits between two attempts. The retry SHAPE is
/// the one `transport_cfg.rs`'s `scratch_dir` proved against the parent-level
/// race of the review of plan item 3.6b; the VERIFICATION of the leaf after
/// every attempt and the fail-loud at the end are what the cycle-2 review of
/// GitHub issue #11 added. FIVE attempts BOUND the loop so a genuine failure
/// cannot spin, and the sleep sits ONLY between two attempts.
const SCRATCH_CREATE_ATTEMPTS: u64 = 5;

/// Milliseconds [`create_scratch_dir`] waits before it retries.
const SCRATCH_CREATE_SLEEP_MS: u64 = 20;

/// The scratch root of THIS test process: `test-scratch-plugin-contract/p<pid>`.
fn scratch_root() -> PathBuf {
    return PathBuf::from(SCRATCH_PARENT).join(format!("p{}", std::process::id()));
}

/// Sweep this module's scratch PARENT down to the `p<pid>` segments of
/// processes that are GONE (GitHub issue #11, cycle-2 review). A run that
/// crashed or was killed never runs its own cleanup, so its whole segment
/// stays below the parent forever and the hygiene gate (`find . -name
/// 'test-scratch*'` reads EMPTY) remains broken until someone deletes the
/// residue by hand. The sweep therefore runs at the entry of EVERY creation
/// of this module. It removes NOTHING but an entry whose WHOLE name is
/// `p<digits>` whose `/proc/<pid>` entry is gone — read IMMEDIATELY before
/// the removal, so the segment of a LIVE process (another concurrent
/// `cargo test` run of this workspace, or this very process's own segment) is
/// never reachable. If `/proc` cannot be read at all, liveness cannot be told
/// and the sweep does NOTHING rather than guess.
fn sweep_dead_scratch_segments() {
    match std::fs::metadata("/proc") {
        Err(_) => return,
        Ok(_) => {}
    }
    let siblings: Vec<PathBuf> = match std::fs::read_dir(PathBuf::from(SCRATCH_PARENT)) {
        Err(_) => return,
        Ok(entries) => {
            let mut paths = Vec::<PathBuf>::new();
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
        // ONLY the whole name `p<digits>` is a candidate: a stray file or the
        // name of an older layout in this parent is left exactly where it is.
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
        // `/proc/<pid>` read again IMMEDIATELY before the removal: only a pid
        // with NO entry ANY MORE counts as dead. The window in which the
        // kernel hands that exact pid NUMBER to a new process between this
        // check and the removal cannot be closed from user space and is
        // inherited by any pid-based sweep on Linux — which is exactly why
        // this sweep is a HYGIENE mechanism (reclaiming crash residue) and
        // NEVER something a test's correctness depends on.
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

/// Create `dir` TOGETHER WITH every missing segment above it, VERIFY the leaf
/// after every attempt, retry BOUNDED, and FAIL LOUD if it never appears — the
/// fix of the reproduced cycle-2 flake of GitHub issue #11. A SIBLING test's
/// cleanup does an EMPTY-CHECK-then-remove of the TRANSIENTLY EMPTY `p<pid>`
/// root (and then of the parent) while this test sits INSIDE `create_dir_all`,
/// so the segment under our feet vanishes mid-call and the child creation dies
/// with ENOENT. The swallowed `Err(_) => {}` of the creation helper turned that
/// into the failure the reviewer saw: the test RAN WITH NO DIRECTORY AT ALL and
/// failed its own read-back. `create_dir_all` RECREATES the missing segments,
/// so ONE MORE ATTEMPT succeeds; at most [`SCRATCH_CREATE_ATTEMPTS`] attempts
/// BOUND the loop, [`SCRATCH_CREATE_SLEEP_MS`] milliseconds separate them, the
/// leaf is CHECKED after every attempt, and a leaf still missing at the end
/// PANICS naming the directory — so no test of this module can run against a
/// scratch directory that is not there.
fn create_scratch_dir(dir: &Path) {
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
        std::thread::sleep(std::time::Duration::from_millis(SCRATCH_CREATE_SLEEP_MS));
        tries += 1;
    }
    panic!(
        "cannot create the scratch directory of a plugin contract test after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
        dir.display()
    );
}

/// A scratch directory below this process's root, removed first if a failed run
/// left it behind, and ABSOLUTE (canonicalized) because the plugin child reads
/// the statement path through its OWN process.
fn scratch(name: &str) -> PathBuf {
    let dir = scratch_root().join(name);
    match std::fs::remove_dir_all(&dir) {
        Err(_reason) => {}
        Ok(_) => {}
    }
    create_scratch_dir(&dir);
    match std::fs::canonicalize(&dir) {
        Err(reason) => {
            panic!(
                "cannot make the scratch directory of a plugin contract test absolute [{}]: {reason}",
                dir.display()
            );
        }
        Ok(held) => {
            return held;
        }
    }
}

/// Remove a scratch directory, then this process's segment and the parent once
/// the last test of this suite is done (best effort: a sibling test still
/// running keeps the directory non-empty, so the removal is simply refused).
fn cleanup(dir: &Path) {
    match std::fs::remove_dir_all(dir) {
        Err(_reason) => {}
        Ok(_) => {}
    }
    match std::fs::remove_dir(scratch_root()) {
        Err(_reason) => {}
        Ok(_) => {}
    }
    match std::fs::remove_dir(PathBuf::from(SCRATCH_PARENT)) {
        Err(_reason) => {}
        Ok(_) => {}
    }
}

/// The scratch directory a scratch FILE lives in, taken back for [`cleanup`].
fn cleanup_of(file: &Path) {
    match file.parent() {
        None => {}
        Some(dir) => {
            cleanup(dir);
        }
    }
}

/// The FILE of this checkout below [`repo_file`]'s anchor: walk up from the
/// package directory (an integration test's working directory) until a
/// directory containing `plugins/importer-rust` is found, then join the
/// requested sub-path — the pattern of `core/tests/import_lifecycle.rs`'s
/// `fixture_dir()`, which walks up for `testdata`.
fn repo_file(subpath: &str) -> PathBuf {
    let start = match std::env::current_dir() {
        Err(reason) => {
            panic!("cannot read the current directory: {reason}");
        }
        Ok(held) => held,
    };
    let anchor = match start.to_str() {
        None => {
            panic!(
                "the current directory path is not a string: {}",
                start.display()
            );
        }
        Some(given) => given.to_string(),
    };
    let mut dir = start;
    loop {
        if dir.join(RUST_EXAMPLE_DIR).is_dir() {
            return dir.join(subpath);
        }
        match dir.parent() {
            None => {
                panic!("no plugins/importer-rust directory above {anchor}: {subpath}");
            }
            Some(parent) => {
                dir = parent.to_path_buf();
            }
        }
    }
}

/// The example plugin's EXECUTABLE of this build (decision D5):
/// `CARGO_BIN_EXE_<name>` when this package's build set it, else the SIBLING of
/// the directory of this test's own executable — `<dir of current_exe>/../name`,
/// the location a workspace-wide `cargo test`/`cargo build` builds the binary
/// at. A missing file names its absolute path and the sentence that fixes it.
fn plugin_bin(name: &str) -> PathBuf {
    // The environment seam is set only for a package's OWN bin targets, and
    // `core` builds none of the example plugins — so for this suite the
    // sibling fallback below is the normal path. A toolchain that does set the
    // variable is honoured through the very same rule.
    let named: Option<&'static str> = match name {
        PLUGIN_NAME => option_env!("CARGO_BIN_EXE_importer-rust"),
        _ => None,
    };
    match named {
        Some(held) => {
            return PathBuf::from(held);
        }
        None => {}
    }
    let own = match std::env::current_exe() {
        Err(reason) => {
            panic!("cannot read the executable of this test: {reason}");
        }
        Ok(held) => held,
    };
    let held = match own.parent() {
        None => {
            panic!("the test executable has no directory: {}", own.display());
        }
        Some(parent) => parent.to_path_buf(),
    };
    let here = match std::fs::canonicalize(&held) {
        Err(reason) => {
            panic!(
                "cannot read the directory of the test executable [{}]: {reason}",
                held.display()
            );
        }
        Ok(parent) => parent,
    };
    // THE sibling rule of D5, tried at EVERY ancestor of the test executable's
    // own directory rather than only one level up: this cargo places a
    // package's INTEGRATION-TEST executables below `build/<pkg>/<hash>/out/`
    // (a `cargo test -p <pkg> --test <name>` runs them there, verified against
    // the existing suites — `target/debug/build/core/<hash>/out/import_lifecycle
    //-<hash>`), not beside the `deps/` executables the rule was written
    // against. Walking up the executable's OWN ancestors keeps the rule exactly
    // the sibling rule and assumes NOTHING about `target/debug`; the FIRST
    // ancestor checked is the one D5 names.
    let first = match here.parent() {
        None => {
            panic!("the test executable's directory has no parent: {here:?}");
        }
        Some(parent) => parent.join(name),
    };
    let mut head = here.as_path();
    loop {
        let parent = match head.parent() {
            None => {
                break;
            }
            Some(given) => given,
        };
        let candidate = parent.join(name);
        if candidate.is_file() {
            return candidate;
        }
        head = parent;
    }
    panic!(
        "missing plugin binary {}; run cargo test --workspace",
        first.display()
    );
}

/// The example's sample statement `<example_dir>/sample/<expected_name>`,
/// copied into the scratch directory `sub` UNDER ITS OWN NAME and returned as
/// an absolute path. The name is kept because the plugin's `source` — and
/// therefore every expected transaction id — is the BASENAME of the file it
/// read. `example_dir` is the directory of the example UNDER TEST
/// ([`example_dir_of`]), so a leg never reads another example's sample.
fn sample_copy(sub: &str, example_dir: &str, expected_name: &str) -> PathBuf {
    let dir = scratch(sub);
    let source = repo_file(&format!("{example_dir}/sample/{expected_name}"));
    let target = dir.join(expected_name);
    match std::fs::copy(&source, &target) {
        Err(reason) => {
            panic!(
                "cannot copy the example sample [{}] into [{}]: {reason}",
                source.display(),
                target.display()
            );
        }
        Ok(_bytes) => {}
    }
    return target;
}

/// The sample copy of `sub` (see [`sample_copy`]) with one malformed data row
/// appended: the pinned `not-enough-fields` line becomes the 6th line of the
/// file (every example's sample is the marker, the header, and three data
/// rows — byte-identically, decision D6).
fn sample_copy_with_bad_row(sub: &str, example_dir: &str, expected_name: &str) -> PathBuf {
    let target = sample_copy(sub, example_dir, expected_name);
    let bad = "not-enough-fields\n";
    let appended = match std::fs::OpenOptions::new().append(true).open(&target) {
        Err(reason) => {
            panic!(
                "cannot open the sample copy [{}] to append to: {reason}",
                target.display()
            );
        }
        Ok(mut held) => match std::io::Write::write_all(&mut held, bad.as_bytes()) {
            Err(reason) => {
                panic!(
                    "cannot append to the sample copy [{}]: {reason}",
                    target.display()
                );
            }
            Ok(_) => true,
        },
    };
    if !appended {
        panic!("the malformed row never landed in [{}]", target.display());
    }
    return target;
}

/// The ONE-plugin host of the contract: the argv and identity of the plugin
/// under test, wired exactly as a run wires a configured plugin — the DEFAULT
/// window of `importer_host` (there is deliberately no plugin timeout
/// configuration key in this plan).
fn host_argv(argv: &[String], name: &str) -> importer_host::Host {
    return importer_host::Host {
        importers: vec![Box::new(importer_host::ExecImporter::new(
            argv.to_vec(),
            name.to_string(),
            importer_host::DEFAULT_PLUGIN_TIMEOUT_SECS,
        ))],
    };
}

/// The three transactions the sample statement MUST produce, in file order and
/// with the CORE's own content-hash ids: the ids come from
/// `id::base_id(date, amount, currency, description, counterparty, source)`
/// with `source` the sample's BASENAME.
fn expected_statements() -> Vec<Transaction> {
    let rows: [(&str, i64, &str, &str); 3] = [
        ("2024-03-01", -2500, "ALDI MITTE 12", "ALDI MITTE"),
        ("2024-03-05", -1990, "TAXI AIRPORT NIGHT", "NIGHT CAB"),
        ("2024-03-07", 15000, "CLIENT PAYMENT 90210", "ACME LTD"),
    ];
    let mut built: Vec<Transaction> = Vec::new();
    for (date, amount, description, counterparty) in rows {
        let source = "statement.csv";
        let currency = "EUR";
        let id = id::base_id(date, amount, currency, description, counterparty, source);
        match transaction::from_stored(
            &id,
            date,
            amount,
            currency,
            description,
            counterparty,
            source,
        ) {
            Err(reason) => {
                panic!("the pinned sample row is not a valid record: {reason:?}");
            }
            Ok(held) => {
                built.push(held);
            }
        }
    }
    return built;
}

/// The one request line of the core's `probe`/`extract` framing,
/// `{"v":1,"cmd":...,"file":...,"kind":...}`, hand-built exactly as
/// `importer_host::plugin_request_line` builds it (`serde_json` writes the
/// object keys in lexicographic order).
fn request_line(cmd: &str, path: &Path, kind: &str) -> String {
    let request = serde_json::json! {
        {
            "v": 1,
            "cmd": cmd,
            "file": path.to_string_lossy().to_string(),
            "kind": kind,
        }
    };
    match serde_json::to_string(&request) {
        Err(reason) => {
            panic!("cannot build the plugin request line of cmd [{cmd}]: {reason}");
        }
        Ok(text) => {
            return text;
        }
    }
}

/// The decoded answer line of a plugin, panic-ing with the leg's own wording
/// when the line is not the JSON object `plugin-protocol.md` requires.
fn answer_of(leg: &str, line: &str) -> serde_json::Value {
    match serde_json::from_str::<serde_json::Value>(line) {
        Err(reason) => {
            panic!(
                "contract leg `{leg}`: the plugin answered a line that is not one JSON object [{line}]: {reason}"
            );
        }
        Ok(held) => {
            return held;
        }
    }
}

// ---------------------------------------------------------------------------
// THE FIVE LEGS of the shared contract, one function each so the individual
// tests of the example below and the single entry point `contract_legs` (the
// one plan items 7.2 and 7.3 reuse) run THE SAME assertions.
// ---------------------------------------------------------------------------

/// Leg 1: the plugin PROBES its own format and names the pinned dialect. The
/// `tag` names the scratch directory, so a leg a single test runs and the same
/// leg `contract_legs` runs in a SECOND test do not share one scratch dir.
fn leg_probe_supports(argv: &[String], name: &str, tag: &str) {
    let sample = sample_copy(
        &format!("{tag}-leg-probe-supports"),
        example_dir_of(name),
        SAMPLE_NAME,
    );
    let host = host_argv(argv, name);
    let answer = host.importers[0].probe(&sample);
    cleanup_of(&sample);
    assert!(
        answer == ProbeKind::Dialect(KIND.to_string()),
        "the example plugin probes its own format as the pinned dialect: {answer:?}"
    );
}

/// Leg 2: the plugin DECLINES another format — and `probe` never fails, even on
/// a file it cannot recognize at all.
fn leg_probe_declines(argv: &[String], name: &str, tag: &str) {
    let dir = scratch(&format!("{tag}-leg-probe-declines"));
    let other = dir.join("not-a-statement.txt");
    match std::fs::write(&other, "hello\n".as_bytes()) {
        Err(reason) => {
            panic!("cannot write [{}]: {reason}", other.display());
        }
        Ok(_) => {}
    }
    let host = host_argv(argv, name);
    let answer = host.importers[0].probe(&other);
    cleanup(&dir);
    assert!(
        answer == ProbeKind::Unsupported,
        "a file whose first line is not the magic marker declines: {answer:?}"
    );
}

/// Leg 3: the whole host run — `import_file` — merges the probe's `kind` into
/// `accepted_by` and decodes the sample's rows into the pinned transaction set,
/// with the core's ids, and NOTHING failed or warned.
fn leg_extract(argv: &[String], name: &str, tag: &str) {
    let sample = sample_copy(
        &format!("{tag}-leg-extract"),
        example_dir_of(name),
        SAMPLE_NAME,
    );
    let host = host_argv(argv, name);
    let outcome = importer_host::import_file(&host, &sample);
    cleanup_of(&sample);
    assert!(
        outcome.accepted_by == vec![(name.to_string(), KIND.to_string())],
        "the probe's dialect lands in `accepted_by` verbatim: {:?}",
        outcome.accepted_by
    );
    assert!(
        outcome.transactions == expected_statements(),
        "the sample's rows decode to the pinned transaction set (which pins the core-computed ids too): {:?}",
        outcome.transactions
    );
    assert!(
        outcome.warnings.is_empty(),
        "a well-formed statement produces no warning: {:?}",
        outcome.warnings
    );
    assert!(
        outcome.failed.is_empty(),
        "the example plugin does not fail on its own sample: {:?}",
        outcome.failed
    );
}

/// Leg 4: a malformed data row is the plugin's OWN `bad-row` answer, which the
/// host reports as the typed `Failed` NAMING the configured plugin — and it is
/// reported, not turned into a partial transaction set.
fn leg_bad_row(argv: &[String], name: &str, tag: &str) {
    let sample = sample_copy_with_bad_row(
        &format!("{tag}-leg-bad-row"),
        example_dir_of(name),
        SAMPLE_NAME,
    );
    let host = host_argv(argv, name);
    let importers = &host.importers;
    // The probe establishes the child the extract then speaks to (planning
    // decision 15: ONE child per file-run). A malformed row still probes as the
    // pinned dialect: the magic line is what the probe reads.
    let probed = importers[0].probe(&sample);
    assert!(
        probed == ProbeKind::Dialect(KIND.to_string()),
        "the plugin supports a file whose first line is the magic marker, whatever its rows do: {probed:?}"
    );
    match importers[0].extract_transactions(&sample) {
        Ok(got) => {
            cleanup_of(&sample);
            panic!(
                "a malformed row is a failure, not a partial extraction: {} transaction(s), {} warning(s)",
                got.transactions.len(),
                got.warnings.len()
            );
        }
        Err(reason) => {
            cleanup_of(&sample);
            match &reason {
                ImportError::Failed(text) => {
                    assert!(
                        text.contains("plugin ") && text.contains(name),
                        "the typed failure NAMES the configured plugin as `plugin-protocol.md` requires: {text}"
                    );
                }
                other => {
                    panic!("a malformed row is the typed `Failed` of the host, not {other:?}");
                }
            }
        }
    }
}

/// Leg 5: an unknown `cmd` is ANSWERED and SURVIVED (`plugin-protocol.md`,
/// "Versioning"), and the child ends on `finish` — never an unread stdout,
/// never a leftover child.
fn leg_unknown_command(argv: &[String], name: &str, tag: &str) {
    let sample = sample_copy(
        &format!("{tag}-leg-unknown-command"),
        example_dir_of(name),
        SAMPLE_NAME,
    );
    let mut process = match plugin_proc::start(argv, name, 20) {
        Err(reason) => {
            cleanup_of(&sample);
            panic!("cannot start the example plugin [{argv:?}]: {reason:?}");
        }
        Ok(held) => held,
    };
    match process.send("{\"v\":1,\"cmd\":\"frob\"}") {
        Err(reason) => {
            let _ = process.finish();
            cleanup_of(&sample);
            panic!("contract leg unknown-command: the request pipe failed: {reason:?}");
        }
        Ok(_) => {}
    }
    let first = match process.read_line() {
        LineRead::Text(line) => line,
        other => {
            let _ = process.finish();
            cleanup_of(&sample);
            panic!(
                "contract leg unknown-command: the first read was {other:?}, expected a Text line"
            );
        }
    };
    let refused = answer_of("unknown-command", &first);
    assert!(
        refused.get("event").and_then(serde_json::Value::as_str) == Some("error"),
        "an unknown cmd is answered with an error line: {first}"
    );
    assert!(
        refused.get("code").and_then(serde_json::Value::as_str) == Some("unknown-command"),
        "the error line carries the pinned `unknown-command` code: {first}"
    );

    // THE SURVIVAL: the very same child answers the NEXT request.
    match process.send(&request_line("probe", &sample, "bank-statement")) {
        Err(reason) => {
            let _ = process.finish();
            cleanup_of(&sample);
            panic!("contract leg unknown-command: the probe request pipe failed: {reason:?}");
        }
        Ok(_) => {}
    }
    let second = match process.read_line() {
        LineRead::Text(line) => line,
        other => {
            let _ = process.finish();
            cleanup_of(&sample);
            panic!(
                "contract leg unknown-command: the plugin did not survive an unknown cmd, its probe read was {other:?}"
            );
        }
    };
    let probed = answer_of("unknown-command", &second);
    assert!(
        probed.get("event").and_then(serde_json::Value::as_str) == Some("probe"),
        "the plugin kept running and answers a probe after an unknown cmd: {second}"
    );
    // ONE exit path of every child: `finish` kills and reaps, and the bounded
    // reaper joins the reader thread (issue #3).
    let _ = process.finish();
    cleanup_of(&sample);
}

/// The example directory whose `sample/` the legs of a plugin IDENTITY read.
/// Every example ships its OWN byte-identical sample (decisions D3 and D6), so
/// the legs of the Python example copy the PYTHON example's sample and never
/// the Rust example's — and the harness' assertions STAY the same, because the
/// two samples are the same bytes and produce the same expected transactions.
fn example_dir_of(name: &str) -> &'static str {
    match name {
        PLUGIN_NAME => RUST_EXAMPLE_DIR,
        PYTHON_PLUGIN_NAME => PYTHON_EXAMPLE_DIR,
        other => {
            panic!(
                "no sample directory is pinned for the plugin identity [{other}]; an example the legs run on needs an entry here"
            );
        }
    }
}

/// The per-CALL sequence [`contract_legs`] numbers its scratch tags with. THE
/// identity of the plugin is NOT enough: cargo runs the tests of one test
/// binary in threads of ONE process below ONE `p<pid>` scratch root, and plan
/// item 7.2 runs the SAME identity through the contract twice — the
/// `python3 <script>` style and the shebang style — so the two runs would
/// otherwise share every leg directory and REMOVE each other's sample copy
/// mid-run (the scratch-tag mechanism of [`leg_probe_supports`] exists for
/// exactly this). One fetch-add per contract run makes the tags unique.
static CONTRACT_SEQ: AtomicU32 = AtomicU32::new(0);

/// THE shared entry point of the contract (decision D4): the FIVE legs of the
/// importer contract, in order, each on the given argv and identity. Plan items
/// 7.2 (the Python example) and 7.3 (the analysis example) run THIS function.
fn contract_legs(argv: &[String], name: &str) {
    let tag = format!(
        "{name}-contract-{}",
        CONTRACT_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    leg_probe_supports(argv, name, &tag);
    leg_probe_declines(argv, name, &tag);
    leg_extract(argv, name, &tag);
    leg_bad_row(argv, name, &tag);
    leg_unknown_command(argv, name, &tag);
}

/// The argv of the shipped Rust example: ONE element, the resolved executable
/// (there is no `PATH`/`which` search and no argument in this plan).
fn example_argv() -> Vec<String> {
    return vec![plugin_bin(PLUGIN_NAME).to_string_lossy().to_string()];
}

/// The argv of the shipped PYTHON example run through the interpreter: the
/// invocation style the example documents ALONGSIDE the shebang, and the one
/// that works even without the executable bit. The direct-execution style —
/// the script as the only argv element, which is what a CONFIGURED plugin gets
/// — is leg-for-leg-tested by `the_python_importer_example_is_directly_executable`.
fn python_example_argv() -> Vec<String> {
    let script = repo_file(&format!("{PYTHON_EXAMPLE_DIR}/importer.py"));
    return vec!["python3".to_string(), script.to_string_lossy().to_string()];
}

// ---------------------------------------------------------------------------
// THE NINE TESTS of plan item 7.1.
// ---------------------------------------------------------------------------

/// 1: `probe` on the example's own sample names the pinned dialect, through the
/// host's own `Importer::probe` of the configured plugin.
#[test]
fn the_rust_importer_example_probes_its_own_format() {
    leg_probe_supports(&example_argv(), PLUGIN_NAME, "probe-own-format");
}

/// 2: `probe` on a file of another format declines — and NEVER fails.
#[test]
fn the_rust_importer_example_declines_another_format() {
    leg_probe_declines(&example_argv(), PLUGIN_NAME, "declines-other-format");
}

/// 3: `import_file` on the sample: accepted by the pinned dialect, the pinned
/// transaction set, nothing warned, nothing failed.
#[test]
fn the_rust_importer_example_extracts_the_expected_transactions() {
    leg_extract(&example_argv(), PLUGIN_NAME, "extracts-expected");
}

/// 4: the ids are the CORE's content hash, never anything the plugin sent:
/// every returned id re-derives to `id::base_id(...)` of its own stored fields,
/// the sample's BASENAME in the source slot.
#[test]
fn the_rust_importer_example_ids_are_the_core_hash_not_the_plugins() {
    let sample = sample_copy("ids-are-the-core-hash", RUST_EXAMPLE_DIR, SAMPLE_NAME);
    let host = host_argv(&example_argv(), PLUGIN_NAME);
    let outcome = importer_host::import_file(&host, &sample);
    cleanup_of(&sample);
    assert!(
        outcome.failed.is_empty(),
        "the example plugin does not fail on its own sample: {:?}",
        outcome.failed
    );
    assert!(
        outcome.transactions.len() == 3,
        "the sample prints three rows: {:?}",
        outcome.transactions
    );
    for tx in outcome.transactions.iter() {
        let recomputed = id::base_id(
            &tx.date,
            tx.money.amount,
            &tx.money.currency,
            &tx.description,
            &tx.counterparty,
            "statement.csv",
        );
        assert!(
            id::base_id_of_id(&tx.id) == recomputed,
            "the id [{}] of [{tx:?}] is the core's content hash of the record: {recomputed}",
            tx.id
        );
        assert!(
            tx.id.len() == 10,
            "a core-computed id is the pinned 10 hex characters: {}",
            tx.id
        );
    }
}

/// 5: an unknown `cmd` is answered with the pinned error line AND SURVIVED: the
/// same child answers the probe that follows it.
#[test]
fn the_rust_importer_example_answers_an_unknown_command_and_survives() {
    leg_unknown_command(&example_argv(), PLUGIN_NAME, "unknown-command");
}

/// 6: a malformed data row is the typed `Failed` naming the configured plugin —
/// the core re-wraps the plugin's own `bad-row` line, so only the naming half is
/// asserted here.
#[test]
fn the_rust_importer_example_refuses_a_malformed_statement_row() {
    leg_bad_row(&example_argv(), PLUGIN_NAME, "malformed-row");
}

/// 7: the example is a plugin the CONFIGURATION discovers: an absolute
/// `plugins` entry in the scratch data dir's `phin.toml` yields exactly one
/// importer, no config issue, and that importer probes the sample.
#[test]
fn the_rust_importer_example_is_found_by_config_discovery() {
    let dir = scratch("config-discovery");
    let sample = sample_copy("config-discovery-sample", RUST_EXAMPLE_DIR, SAMPLE_NAME);
    let binary = plugin_bin(PLUGIN_NAME).to_string_lossy().to_string();
    let config = format!("plugins = [\"{binary}\"]\n");
    match std::fs::write(dir.join("phin.toml"), config.as_bytes()) {
        Err(reason) => {
            cleanup(&dir);
            cleanup_of(&sample);
            panic!("cannot write the scratch phin.toml: {reason}");
        }
        Ok(_) => {}
    }
    let (importers, issues) = importer_host::exec_importers(&dir);
    assert!(
        issues.is_empty(),
        "an existing, executable, absolute entry is clean: {issues:?}"
    );
    let counted = importers.len();
    if counted != 1 {
        cleanup(&dir);
        cleanup_of(&sample);
        panic!("exactly one importer for one configured entry, not {counted}");
    }
    let answer = importers[0].probe(&sample);
    cleanup(&dir);
    cleanup_of(&sample);
    assert!(
        answer == ProbeKind::Dialect(KIND.to_string()),
        "the DISCOVERED importer — argv and identity wired by the host — probes the sample: {answer:?}"
    );
}

/// 8: the example is a WORKSPACE-MEMBER binary: `cargo build --workspace`
/// produces it and the exec-bit requirement of `plugin-protocol.md` is met.
/// (`PermissionsExt` is a unix-only item; the workspace gate runs on unix.)
/// The binary comes from the sibling rule of decision D5, so this test only
/// passes once the workspace gate — `cargo build --workspace` or
/// `cargo test --workspace` — has actually BUILT the example; a target dir
/// without it panics naming the absolute path and that very sentence.
#[test]
#[cfg(unix)]
fn the_rust_importer_example_is_a_workspace_member_binary() {
    use std::os::unix::fs::PermissionsExt;
    let binary = plugin_bin(PLUGIN_NAME);
    let mode = match std::fs::metadata(&binary) {
        Err(reason) => {
            panic!(
                "the example binary is not there [{}]: {reason}",
                binary.display()
            );
        }
        Ok(held) => held.permissions().mode(),
    };
    assert!(
        mode & 0o111 != 0,
        "a plugin must be executable (`plugin-protocol.md`), mode is {:#o}: {}",
        mode,
        binary.display()
    );
}

/// 9: the ONE shared entry point runs all five legs against the shipped Rust
/// example — the entry point plan items 7.2 and 7.3 reuse.
#[test]
fn the_rust_importer_contract_runs_through_the_shared_legs() {
    contract_legs(&example_argv(), PLUGIN_NAME);
}

// ---------------------------------------------------------------------------
// THE TWO TESTS of plan item 7.2: the Python example of the SAME contract, on
// the SAME five legs and the byte-identical sample of its own (decision D6).
// ---------------------------------------------------------------------------

/// 10: the Python example passes the importer contract — the FIVE legs on the
/// `python3 <script>` invocation style, which is all a non-executable script
/// could run through. Leg 1 is the probe (`ProbeKind::Dialect("simple-csv")`),
/// leg 3 the whole `import_file` run (`accepted_by` the pinned identity and
/// dialect, `transactions` the pinned set with the core's own ids, nothing
/// warned, nothing failed), leg 5 the answered-and-survived unknown `cmd`, and
/// leg 4 the malformed row. Every leg reads the PYTHON example's own sample
/// copy ([`example_dir_of`]).
#[test]
fn the_python_importer_example_passes_the_importer_contract() {
    contract_legs(&python_example_argv(), PYTHON_PLUGIN_NAME);
}

/// 11: the Python example is DIRECTLY executable, the way a configured plugin
/// is: the shebang is its first line, the file carries the executable bit
/// `transport_cfg::plugin_program_issue` insists on, and the script ALONE is
/// the only argv element — never `python3 <script>`, because the core would
/// refuse the plugin (`PluginNotExecutable`) and this leg must not paper over
/// a missing exec bit.
#[test]
#[cfg(unix)]
fn the_python_importer_example_is_directly_executable() {
    use std::os::unix::fs::PermissionsExt;
    let script = repo_file(&format!("{PYTHON_EXAMPLE_DIR}/importer.py"));
    let bytes = match std::fs::read(&script) {
        Err(reason) => {
            panic!(
                "the python example plugin is not there [{}]: {reason}",
                script.display()
            );
        }
        Ok(held) => held,
    };
    let first_line = match std::str::from_utf8(&bytes) {
        Err(reason) => {
            panic!(
                "the python example plugin is not UTF-8 [{}]: {reason}",
                script.display()
            );
        }
        Ok(text) => text.lines().next().unwrap_or("").to_string(),
    };
    assert!(
        first_line == "#!/usr/bin/env python3",
        "the shebang of a plugin the core execs is its first line, not [{first_line}]",
    );
    let mode = match std::fs::metadata(&script) {
        Err(reason) => {
            panic!(
                "cannot read the mode of the python example [{}]: {reason}",
                script.display()
            );
        }
        Ok(held) => held.permissions().mode(),
    };
    assert!(
        mode & 0o111 != 0,
        "a plugin must be executable (`plugin-protocol.md`, `PluginNotExecutable`), mode is {:#o}: {}",
        mode,
        script.display()
    );
    // THE SAME FIVE LEGS, through the shebang: the script itself is argv[0] and
    // nothing else. A missing exec bit fails the leg above and the leg below
    // alike; nothing here ever hands the interpreter to the core.
    let direct: Vec<String> = vec![script.to_string_lossy().to_string()];
    contract_legs(&direct, PYTHON_PLUGIN_NAME);
}

// ---------------------------------------------------------------------------
// THE SIX TESTS of plan item 7.3: the shipped RUST ANALYSIS EXAMPLE of
// `plugins/analysis-rust`, run through the core's OWN analysis host
// (`run_plugin_analyses`, `analysis_plugins_from_config`, `plugin_proc::start`)
// exactly as a configured `analysis_plugins` entry is run.
//
// THE STORE IS HARNESS-OWNED, NOT `testdata/`: decision D3 keeps `testdata/`
// read-only AND the fixture expectations of the importer suites (11 files
// walked, 14 added) pinned, and the analysis example has no sample file to
// copy — the plugin is HANDED the dataset by the host. So the dataset comes
// from [`tests_store`], five rows and one category root and NOTHING else, and
// the expected table below is the arithmetic of exactly those five rows.
// ---------------------------------------------------------------------------

/// The identity of the shipped Rust EXAMPLE ANALYSIS PLUGIN of plan item 7.3:
/// the plugin's own name, which for an ANALYSIS plugin is also the CORE's
/// identity for it, since the configured `phin.toml` path is what
/// `analysis_plugins_from_config` names a plugin by and the harness names the
/// configured binary.
const ANALYSIS_PLUGIN_NAME: &str = "analysis-rust";

/// The one analysis name the example implements (decision D7) and the only name
/// the harness therefore asks it for.
const ANALYSIS_NAME: &str = "expense-count";

/// The `transactions.csv` of the HARNESS-OWNED store: the two `#` preamble
/// lines of `testdata/transactions.csv` verbatim (the codec skips `#` lines, and
/// keeping them is what makes the file look like a real store to a reader),
/// then exactly five stored rows.
///
/// The five rows are the WHOLE dataset the plugin is handed, so the expected
/// table below is their arithmetic and nothing else: three expenses in 2024-01
/// / 2024-02 / 2025-01 plus one more expense in 2024-01, and the `+1500` row,
/// which is INCOME and must never be counted. The ids are the harness' own, not
/// content hashes — the analysis host sends NO `id` to a plugin at all, so no
/// test of this section reads one.
const TEST_TRANSACTIONS: &str = "# Phin transactions -- append-only facts, never edited in place.\n\
    # columns: id;date;amount;currency;description;counterparty;source\n\
    aaaaaaaaaa;2024-01-05;-100;EUR;ALDI ONE;ALDI;fixture.csv\n\
    bbbbbbbbbb;2024-01-20;-250;EUR;LIDL TWO;LIDL;fixture.csv\n\
    cccccccccc;2024-02-01;-700;EUR;REWE THREE;REWE;fixture.csv\n\
    dddddddddd;2024-02-11;1500;EUR;CLIENT PAYMENT;ACME;fixture.csv\n\
    eeeeeeeeee;2025-01-03;-40;EUR;CAFETARIA CUP;CANTEEN;fixture.csv\n";

/// The `categories.csv` of the HARNESS-OWNED store: the two `#` preamble lines
/// of `testdata/categories.csv` verbatim, then one root row. A root is encoded
/// EXACTLY as `testdata/categories.csv` encodes an empty parent — the parent
/// slot before the `;` is empty, so `;food` and never `food;` or `"food"` — and
/// one root is the smallest tree `category::from_csv` accepts. The rules and the
/// tree are IRRELEVANT to `expense-count` (the plugin counts dates and amounts,
/// not categories), and every row of this store classifies as `unknown`; that is
/// the pin of the "tolerate an unclassifiable row" rule.
const TEST_CATEGORIES: &str = "# Phin categories -- tree of parent:child names, order is preserved.\n\
    # columns: parent;name\n\
    ;food\n";

/// Write the HARNESS-OWNED store into the scratch directory `dir`: the five rows
/// of [`TEST_TRANSACTIONS`] and the one root category of [`TEST_CATEGORIES`],
/// nothing more. A store the harness OWNS (never a `testdata/` copy) so that a
/// fixture regenerated one day cannot silently change what the expected table
/// means.
fn tests_store(dir: &std::path::Path) {
    for (file, text) in [
        ("transactions.csv", TEST_TRANSACTIONS),
        ("categories.csv", TEST_CATEGORIES),
    ] {
        match std::fs::write(dir.join(file), text.as_bytes()) {
            Err(reason) => {
                panic!(
                    "cannot write the harness-owned [{}] below [{}]: {reason}",
                    file,
                    dir.display()
                );
            }
            Ok(_) => {}
        }
    }
}

/// The configured analysis plugin of plan item 7.3, wired exactly as
/// `analysis_plugins_from_config` wires a discovered entry: ONE argv element,
/// the resolved binary of the sibling rule of decision D5, the plugin's own name
/// as the core's identity for it, and the DEFAULT window (there is no plugin
/// timeout configuration key in this plan).
///
/// The binary comes from the sibling rule of decision D5, so this helper only
/// resolves once the workspace gate — `cargo build --workspace` or
/// `cargo test --workspace` — has actually BUILT the example; a target dir
/// without it panics naming the absolute path and that very sentence.
fn analysis_plugin() -> analysis_host::AnalysisPlugin {
    return analysis_host::AnalysisPlugin {
        argv: vec![
            plugin_bin(ANALYSIS_PLUGIN_NAME)
                .to_string_lossy()
                .to_string(),
        ],
        name: ANALYSIS_PLUGIN_NAME.to_string(),
        timeout_secs: analysis_host::DEFAULT_ANALYSIS_TIMEOUT_SECS,
    };
}

/// The harness-owned store of [`tests_store`] as the two values the analysis
/// host hands a plugin: the merge-on-read view and the category tree. The
/// scratch directory is returned for [`cleanup`], which the CALLING test owes on
/// every path.
fn analysis_store(tag: &str) -> (PathBuf, view::View, category::Tree) {
    let dir = scratch(tag);
    tests_store(&dir);
    let store = view::read_view(&dir);
    let (tree, complaints) = analyse_categories::category_tree_at(&dir);
    assert!(
        complaints.is_empty(),
        "the harness-owned categories.csv below [{}] is a valid tree: {complaints:?}",
        dir.display()
    );
    assert!(
        store.entries.len() == 5,
        "the harness-owned store holds exactly five rows: {} (the read is clean, so no line can have been dropped)",
        store.entries.len()
    );
    assert!(
        store.corrupt_lines == 0,
        "the harness-owned store reads without one corrupt line: {:?}",
        store.corrupt_lines
    );
    return (dir, store, tree);
}

/// Ask the example plugin for the ONE name it implements, at the given year:
/// the tables and the warnings of the whole run.
fn ask_analysis(
    store: &view::View,
    tree: &category::Tree,
    year: Option<i64>,
) -> (Vec<Table>, Vec<String>) {
    return analysis_host::run_plugin_analyses(
        &[analysis_plugin()],
        &[ANALYSIS_NAME.to_string()],
        &store.entries,
        tree,
        year,
    );
}

/// 1: the example plugin's table IS the expected table — through the core's own
/// host, over the harness-owned store of [`tests_store`]: one table, the pinned
/// name, the pinned columns and typed kinds, and the pinned rows. The `+1500`
/// income row is excluded, the counts cover the years 2024 AND 2025, and the
/// months ascend by their `YYYY-MM` string.
#[test]
fn the_rust_analysis_example_produces_the_expected_table() {
    let (dir, store, tree) = analysis_store("analysis-expected-table");
    let (tables, warnings) = ask_analysis(&store, &tree, None);
    cleanup(&dir);
    assert!(
        warnings.is_empty(),
        "a clean run warns nothing: {warnings:?}"
    );
    assert!(
        tables.len() == 1,
        "one requested name yields exactly one table: {}",
        tables.len()
    );
    assert!(
        tables[0].name == "expense count",
        "the unfiltered table is named for the whole dataset: {:?}",
        tables[0].name
    );
    let names: Vec<String> = tables[0]
        .columns
        .iter()
        .map(|column| column.name.to_string())
        .collect();
    assert!(
        names == vec!["month".to_string(), "count".to_string()],
        "the pinned columns: {names:?}"
    );
    let kinds: Vec<Kind> = tables[0].columns.iter().map(|column| column.kind).collect();
    assert!(
        kinds == vec![Kind::Text, Kind::Count],
        "the month column is TEXT, never a date, and the count column a count: {kinds:?}"
    );
    assert!(
        tables[0].rows
            == vec![
                vec![Cell::Text("2024-01".to_string()), Cell::Count(2)],
                vec![Cell::Text("2024-02".to_string()), Cell::Count(1)],
                vec![Cell::Text("2025-01".to_string()), Cell::Count(1)],
            ],
        "the pinned rows over the five stored rows: {:?}",
        tables[0].rows
    );
}

/// 2: the `year` argument narrows the dataset and names the table. `Some(2024)`
/// drops the 2025 row entirely — and the table is named `expense count 2024`,
/// the same shape the built-in `cash flow 2024` names its year.
#[test]
fn the_rust_analysis_example_honours_the_year_argument() {
    let (dir, store, tree) = analysis_store("analysis-honours-year");
    let (tables, warnings) = ask_analysis(&store, &tree, Some(2024));
    cleanup(&dir);
    assert!(
        warnings.is_empty(),
        "a clean run warns nothing: {warnings:?}"
    );
    assert!(
        tables.len() == 1,
        "one requested name yields exactly one table: {}",
        tables.len()
    );
    assert!(
        tables[0].name == "expense count 2024",
        "the year-narrowed table carries the year in its name: {:?}",
        tables[0].name
    );
    assert!(
        tables[0].rows
            == vec![
                vec![Cell::Text("2024-01".to_string()), Cell::Count(2)],
                vec![Cell::Text("2024-02".to_string()), Cell::Count(1)],
            ],
        "the 2025 row is outside the year filter: {:?}",
        tables[0].rows
    );
}

/// 3: a name the example does not implement is the SILENT decline the protocol
/// pins: `end` and no table, so the host hands back NO table and NO warning (a
/// plugin fielding a name it does not know is not a failure, and the run keeps
/// every other plugin and built-in analysis).
#[test]
fn the_rust_analysis_example_declines_an_unknown_analysis_name() {
    let (dir, store, tree) = analysis_store("analysis-declines-name");
    let (tables, warnings) = analysis_host::run_plugin_analyses(
        &[analysis_plugin()],
        &["no-such-analysis".to_string()],
        &store.entries,
        &tree,
        None,
    );
    cleanup(&dir);
    assert!(
        tables.is_empty(),
        "a name the plugin does not implement hands back no table: {}",
        tables.len()
    );
    assert!(
        warnings.is_empty(),
        "and no warning either — a decline is not a failure: {warnings:?}"
    );
}

/// 4: the plugin's table renders through the 5.6 renderer EXACTLY like a
/// built-in table does: the header, the delimiter and three data rows, five
/// pipe-lines in all, and the document heading carries the table's OWN name.
/// The substring assertions are the point of plan item 7.3: the plugin's output
/// is shape-identical to the built-ins', not merely equal in a table value.
#[test]
fn the_rust_analysis_example_renders_through_the_markdown_renderer() {
    let (dir, store, tree) = analysis_store("analysis-renders-markdown");
    let (tables, warnings) = ask_analysis(&store, &tree, None);
    cleanup(&dir);
    assert!(
        warnings.is_empty(),
        "a clean run warns nothing: {warnings:?}"
    );
    assert!(tables.len() == 1, "one table: {}", tables.len());
    let table = &tables[0];
    let page = render::markdown(table);
    for pinned in [
        "| month | count |",
        "| 2024-01 | 2 |",
        "| 2024-02 | 1 |",
        "| 2025-01 | 1 |",
    ] {
        assert!(
            page.contains(pinned),
            "the renderer prints the pinned line [{pinned}] of the table: {page}"
        );
    }
    assert!(
        page.lines().filter(|line| line.starts_with('|')).count() == 5,
        "header, delimiter and three rows, not {page:?}"
    );
    let document = render::markdown_document("Phin report all years", &[table]);
    assert!(
        document.contains("# Phin report all years"),
        "the document title is the level-1 heading: {document}"
    );
    assert!(
        document.contains("## expense count"),
        "the table's OWN name is the level-2 heading: {document}"
    );
}

/// 5: the example is an analysis plugin the CONFIGURATION discovers: an absolute
/// `analysis_plugins` entry naming the built binary in the scratch data dir's
/// `phin.toml` yields exactly one plugin with exactly ONE argv element and no
/// [`crate::technical::transport_cfg::ConfigIssue`].
///
/// The binary comes from the sibling rule of decision D5, so this test only
/// passes once the workspace gate — `cargo build --workspace` or
/// `cargo test --workspace` — has actually BUILT the example.
#[test]
fn the_rust_analysis_example_is_found_by_analysis_plugin_config() {
    let dir = scratch("analysis-config-discovery");
    let binary = plugin_bin(ANALYSIS_PLUGIN_NAME)
        .to_string_lossy()
        .to_string();
    let config = format!("analysis_plugins = [\"{binary}\"]\n");
    match std::fs::write(dir.join("phin.toml"), config.as_bytes()) {
        Err(reason) => {
            cleanup(&dir);
            panic!("cannot write the scratch phin.toml: {reason}");
        }
        Ok(_) => {}
    }
    let (plugins, issues) = analysis_host::analysis_plugins_from_config(&dir);
    cleanup(&dir);
    assert!(
        issues.is_empty(),
        "an existing, executable, absolute entry is clean: {issues:?}"
    );
    assert!(
        plugins.len() == 1,
        "exactly one analysis plugin for one configured entry: {}",
        plugins.len()
    );
    assert!(
        plugins[0].argv.len() == 1,
        "ONE argv element, the executable and nothing else: {:?}",
        plugins[0].argv
    );
}

/// 6: an unknown `cmd` is answered with the pinned error line AND SURVIVED — the
/// SAME child answers the `analyse` request that follows it with its table and
/// the terminator. This is the loop proof of the analysis example: a plugin that
/// exited after its first answer would leave this second request hanging until
/// the 60 s window closes.
///
/// The binary comes from the sibling rule of decision D5, so this test only
/// passes once the workspace gate — `cargo build --workspace` or
/// `cargo test --workspace` — has actually BUILT the example.
#[test]
fn the_rust_analysis_example_answers_an_unknown_command_and_survives() {
    let (dir, store, tree) = analysis_store("analysis-unknown-command");
    let argv: Vec<String> = vec![
        plugin_bin(ANALYSIS_PLUGIN_NAME)
            .to_string_lossy()
            .to_string(),
    ];
    let mut process = match plugin_proc::start(&argv, ANALYSIS_PLUGIN_NAME, 20) {
        Err(reason) => {
            cleanup(&dir);
            panic!("cannot start the example analysis plugin [{argv:?}]: {reason:?}");
        }
        Ok(held) => held,
    };
    match process.send("{\"v\":1,\"cmd\":\"frob\"}") {
        Err(reason) => {
            let _ = process.finish();
            cleanup(&dir);
            panic!("the request pipe of the analysis plugin failed: {reason:?}");
        }
        Ok(_) => {}
    }
    let first = match process.read_line() {
        LineRead::Text(line) => line,
        other => {
            let _ = process.finish();
            cleanup(&dir);
            panic!("the first read was {other:?}, expected a Text line");
        }
    };
    let refused = answer_of("analysis-unknown-command", &first);
    assert!(
        refused.get("event").and_then(serde_json::Value::as_str) == Some("error"),
        "an unknown cmd is answered with an error line: {first}"
    );
    assert!(
        refused.get("code").and_then(serde_json::Value::as_str) == Some("unknown-command"),
        "the error line carries the pinned `unknown-command` code: {first}"
    );

    // THE SURVIVAL: the very same child answers the NEXT request, and answers it
    // with the two-line answer pair of the protocol.
    match process.send(&analysis_host::analyse_request_line(
        ANALYSIS_NAME,
        &store.entries,
        &tree,
        None,
    )) {
        Err(reason) => {
            let _ = process.finish();
            cleanup(&dir);
            panic!("the analyse request pipe of the analysis plugin failed: {reason:?}");
        }
        Ok(_) => {}
    }
    let table_line = match process.read_line() {
        LineRead::Text(line) => line,
        other => {
            let _ = process.finish();
            cleanup(&dir);
            panic!(
                "the analysis plugin did not survive an unknown cmd, its analyse read was {other:?}"
            );
        }
    };
    let table = answer_of("analysis-unknown-command", &table_line);
    assert!(
        table.get("event").and_then(serde_json::Value::as_str) == Some("table"),
        "the same child prints a table after an unknown cmd: {table_line}"
    );
    assert!(
        table.get("name").and_then(serde_json::Value::as_str) == Some("expense count"),
        "the table of the SAME child is the pinned one: {table_line}"
    );
    let last = match process.read_line() {
        LineRead::Text(line) => line,
        other => {
            let _ = process.finish();
            cleanup(&dir);
            panic!("the table line was not followed by the terminator, the read was {other:?}");
        }
    };
    let ended = answer_of("analysis-unknown-command", &last);
    assert!(
        ended.get("event").and_then(serde_json::Value::as_str) == Some("end"),
        "the table is followed by the `end` terminator: {last}"
    );
    // ONE exit path of every child: `finish` kills and reaps, and the bounded
    // reaper joins the reader thread (issue #3).
    let _ = process.finish();
    cleanup(&dir);
}

/// 7: the LISTING verb of issue #14: the example plugin answers the
/// `analyses` request with exactly the ONE name it implements, and the
/// core's lister hands that name back with ZERO warnings — no store is
/// needed because listing never touches the dataset. The declaration is
/// listing-only: the dispatch legs 1–3 above prove that the `analyse`
/// path still routes exactly as decision 22 has it.
#[test]
fn the_rust_analysis_example_declares_its_analysis_name() {
    let (names, warnings) = analysis_host::list_plugin_analyses(&[analysis_plugin()]);
    assert!(
        warnings.is_empty(),
        "a clean declaration warns nothing: {warnings:?}"
    );
    assert_eq!(
        names,
        vec![ANALYSIS_NAME.to_string()],
        "the example declares exactly the one name it implements"
    );
}

// ---------------------------------------------------------------------------
// THE TWO TESTS of plan item 7.6 (task T4): the annotation event on the plugin
// wire, seen THROUGH THE HARNESS. The annotation-emitting plugin here is the
// test-only `fixtures/fake_importer.py` in its `annotation` mode, reached the
// way a CONFIGURED plugin is reached — as the one argv element of a shell
// wrapper — because the shipped examples are transaction-only and the shipped
// fake fixture already documents the accepted event shape.
// ---------------------------------------------------------------------------

/// Write the `#!/bin/sh` wrapper of the fake importer's `annotation` mode below
/// its own scratch directory and return its ABSOLUTE path ([`scratch`]
/// canonicalizes): the entry `phin.toml` would carry, and the proof of the
/// one-argv-element rule of `importer_host::exec_importer_for` — a plugin
/// taking arguments is a wrapper, never an argv list.
fn fake_annotation_wrapper(tag: &str) -> PathBuf {
    let dir = scratch(&format!("{tag}-wrapper"));
    let wrapper = dir.join("wrapper.sh");
    let script = repo_file("core/tests/fixtures/fake_importer.py");
    let text = format!(
        "#!/bin/sh\nexec python3 \"{}\" annotation \"$@\"\n",
        script.to_string_lossy()
    );
    match std::fs::write(&wrapper, text.as_bytes()) {
        Err(reason) => {
            cleanup(&dir);
            panic!(
                "cannot write the wrapper of the fake importer [{}]: {reason}",
                wrapper.display()
            );
        }
        Ok(_) => {}
    }
    // The exec bit `transport_cfg::plugin_program_issue` insists a plugin
    // carries (unix; other targets stay existence-only).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)) {
            Err(reason) => {
                cleanup(&dir);
                panic!("cannot make the wrapper executable: {reason}");
            }
            Ok(_) => {}
        }
    }
    return wrapper;
}

/// 1: the harness reports a plugin's annotation. `import_file` on the wrapper
/// hands back the `annotation` event of the fake importer as ONE PENDING
/// annotation — EMPTY `ref`, the confidence FORCED to the pending 0.4 whatever
/// the 0.9 on the wire said, `source` reduced to the file name, id the mail
/// formula the core recomputes — and no transaction at all (R002).
#[test]
fn the_contract_harness_reports_plugin_annotations() {
    let wrapper = fake_annotation_wrapper("annotation-harness");
    let dir = scratch("annotation-harness-input");
    let input = dir.join("note.txt");
    match std::fs::write(&input, "the plugin claims every file\n".as_bytes()) {
        Err(reason) => {
            cleanup_of(&wrapper);
            cleanup(&dir);
            panic!(
                "cannot write the scratch input [{}]: {reason}",
                input.display()
            );
        }
        Ok(_) => {}
    }
    let host = host_argv(
        &[wrapper.to_string_lossy().to_string()],
        "fake-annotation-wrapper",
    );
    let outcome = importer_host::import_file(&host, &input);
    cleanup(&dir);
    cleanup_of(&wrapper);
    assert!(
        outcome.failed.is_empty(),
        "an accepted annotation event is no failure: {:?}",
        outcome.failed
    );
    assert!(
        outcome.accepted_by.len() == 1,
        "the wrapper claimed the file once: {:?}",
        outcome.accepted_by
    );
    assert!(
        outcome.transactions.is_empty(),
        "an annotation-emitting plugin adds NO transaction (R002): {:?}",
        outcome.transactions
    );
    assert!(
        outcome.annotations.len() == 1,
        "the one `annotation` event lands as exactly one record: {:?}",
        outcome.annotations
    );
    let built = match outcome.annotations.first() {
        None => {
            panic!("the annotation vector holds nothing");
        }
        Some(held) => held,
    };
    // Verbatim out of the `annotation` mode of `fixtures/fake_importer.py`.
    let text = "PayPal payment to a fake counterparty";
    let items: Vec<String> = vec!["1x book, 1x ebook".to_string()];
    let source = "mail_paypal.mbox";
    assert!(
        built.text == text.to_string(),
        "the `text` is decoded verbatim: {built:?}"
    );
    assert!(
        built.items == items,
        "the `items` array is decoded verbatim: {built:?}"
    );
    assert!(
        built.source == source.to_string(),
        "`source` is the FILE NAME the plugin sent: {built:?}"
    );
    assert!(
        built.r#ref.is_empty(),
        "a plugin annotation lands with an EMPTY ref: {built:?}"
    );
    assert!(
        built.confidence == core::technical::link::CONF_PENDING,
        "the confidence is FORCED to the pending {}, never the 0.9 of the wire: {}",
        core::technical::link::CONF_PENDING,
        built.confidence
    );
    assert!(
        built.id == core::technical::mail_annotate::annotation_id(source, text, &items),
        "the id is the mail formula, recomputed by the core: {built:?}"
    );
}

/// 2: the shipped example importers are transaction-only — the annotation
/// channel of `FileOutcome` stays EMPTY for BOTH of them, so what a plugin
/// example ever changes is the transaction store and nothing else.
#[test]
fn the_example_importers_emit_no_annotations() {
    let cases: [(&str, Vec<String>, &str); 2] = [
        (PLUGIN_NAME, example_argv(), RUST_EXAMPLE_DIR),
        (
            PYTHON_PLUGIN_NAME,
            python_example_argv(),
            PYTHON_EXAMPLE_DIR,
        ),
    ];
    for (name, argv, example_dir) in cases {
        let sample = sample_copy(&format!("no-annotations-{name}"), example_dir, SAMPLE_NAME);
        let host = host_argv(&argv, name);
        let outcome = importer_host::import_file(&host, &sample);
        cleanup_of(&sample);
        assert!(
            outcome.failed.is_empty(),
            "the example plugin [{name}] does not fail on its own sample: {:?}",
            outcome.failed
        );
        assert!(
            outcome.transactions.len() == 3,
            "the example [{name}] prints three rows: {:?}",
            outcome.transactions
        );
        assert!(
            outcome.annotations.is_empty(),
            "the shipped examples emit transactions, never annotations: {:?}",
            outcome.annotations
        );
    }
}
