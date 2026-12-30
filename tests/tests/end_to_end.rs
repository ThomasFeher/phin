// ============================================================================
// Plan item 7.4 — THE WHOLE CLI JOURNEY ON THE FIXTURES, END TO END.
//
// This file is the ONE journey test of decision D9: ONE scripted user journey
// (`import` → correct one category → confirm one pending link → analyze →
// report → run the whole thing a second time) through the `cli` executable and
// the `core` daemon it spawns, on the READ-ONLY `testdata/` fixtures. Every
// individual leg of this journey has its own lifecycle test already
// (`core/tests/{import,set_category,annotation,transport}_lifecycle.rs`,
// `cli/tests/cli_lifecycle.rs`); what THIS file pins is the SEQUENCE — the
// plan's Definition-of-Done line "requirements 001-005 demonstrable through the
// CLI alone, on fixtures" — and above all the second run, which no single-leg
// test can see: the same commands over the same data directory leave the store
// BYTE-IDENTICAL.
//
// WHY THE ASSERTIONS ARE STORE AND LIBRARY ASSERTIONS (decision D10): the CLI
// is asserted on only for what it RENDERS — the `key=value` result lines and the
// presence of the rendered table header. The MEANING of the journey (which
// category the store means, what the analysis table says, which annotation is
// pending, what bytes the store files hold) is read through the store's own
// text-in/text-out readers and the library's own analysis entry points
// (`view::read_view`, `analyse_categories::income_expense_by_category`,
// `store_sidefiles`, `store_transactions::read`). A category is NEVER stored per
// transaction, and the correction proves that the analysis table is DERIVED from
// the merge-on-read view: it appends `overrides.csv` plus one learned rule in
// `rules/90-learned.txt` and touches NOT ONE BYTE of `transactions.csv`, which
// step (d) asserts as a byte comparison too.
//
// WHY THE CLI'S STREAMS GO TO FILES (never pipes): the interface SPAWNS a daemon
// that OUTLIVES it and the transport's spawner hands that child INHERITED stdio,
// so a pipe the client writes stays open after the client is gone and a pipe
// reader waits for the daemon to leave — the flaw `cli/tests/cli_lifecycle.rs`
// records; a FILE the client's own descriptor was created into is no longer held
// once the client exits.
//
// THE SCRATCH DATA DIRECTORY IS the daemon's data directory, below the
// MODULE-PRIVATE parent `test-scratch-end-to-end` inside this package dir and
// below the PER-PROCESS segment `p<pid>` (GitHub issue #11: two concurrent
// `cargo test --workspace` runs share even the module-private parent). The
// hygiene gate `find . -name 'test-scratch*'` must read EMPTY afterwards, which
// is why the teardown below runs on EVERY path — including the path where the
// scenario panicked inside a harness helper, which [`catch_unwind`] converts
// into an ordinary complaint so the `shutdown` verb (never a kill) and the
// `cleanup` always happen. Paths are canonicalized because the daemon child
// resolves the `--data-dir` and the import path through its OWN process.
//
// `testdata/` IS THE IMPORT SOURCE AND IS NEVER WRITTEN (`plan.md:20-21`, its
// own README): the scratch dir is where the daemon writes; the fixture store
// (`transactions.csv` plus `categories.csv`, the two-name list of
// `core/tests/set_category_lifecycle.rs::copy_store`) is COPIED in, so the
// journey starts on a store that already holds facts AND a category tree whose
// `food:supermarket` node is the correction's pinned target.
//
// THE NUMBERS THIS FIXTURE SETUP PRODUCES are NOT the numbers of the same import
// into an EMPTY data directory that `cli/tests/cli_lifecycle.rs` pins: copying
// the fixture store in first changes the auto-link outcome, so the brief's step
// (6a) rule applies — the numbers are RE-DERIVED from the store this setup
// produces, and every re-derivation is spelled out at the assertion it belongs
// to. `added=29` (task T14's GLS fixture and task T16's letter-spaced GLS
// fixture included) and `annotations >= 10`
// transfer unchanged; `linked` is 8 here
// rather than 1 (seven mail facts now hold their seeded twin in
// `transactions.csv` as their single candidate), and GitHub issue #9's January
// receipt has TWO candidates (its seeded row AND the imported bank row of the
// same content), which is what makes it the ONE PENDING annotation steps (c)
// and (f) confirm.
// ============================================================================

use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use core::domain::annotation::Annotation;
use core::domain::category;
use core::domain::category::Tree;
use core::domain::classify::Classification;
use core::domain::classify::Override;
use core::domain::result;
use core::technical::analyse_categories;
use core::technical::link;
use core::technical::store_sidefiles;
use core::technical::store_transactions;
use core::technical::transport_cfg;
use core::technical::view;
use proto::handshake::parse_lock;

/// The MODULE-PRIVATE scratch parent of this suite, below the package
/// directory; every test owns a directory named for itself, and the PROCESS
/// segment below it keeps two concurrent runs of the suite apart (GitHub
/// issue #11).
const SCRATCH_PARENT: &str = "test-scratch-end-to-end";

/// How many times [`create_scratch_dir`] tries to build its directory, and how
/// many milliseconds sit between two attempts — the retry SHAPE
/// `transport_cfg`'s `scratch_dir` proved against the parent-level race, with
/// the bounded retry and the fail-loud the cycle-2 review of GitHub issue #11
/// added.
const SCRATCH_CREATE_ATTEMPTS: u64 = 5;

/// Milliseconds [`create_scratch_dir`] waits before it retries.
const SCRATCH_CREATE_SLEEP_MS: u64 = 20;

/// The correction's target category, PINNED by the task. Step (b) asserts it IS
/// a node of the tree `categories.csv` builds, so the literal never names a node
/// the fixture does not define.
const TARGET_CATEGORY: &str = "food:supermarket";

/// The ONE file the core appends learned rules to (`data-files.md`): written by
/// the correction, and byte-snapshot-checked by the no-op run.
const LEARNED_RULES_FILE: &str = "90-learned.txt";

/// How many times the teardown poll asks whether the daemon is gone, and how
/// many milliseconds sit between two looks: BOUNDED, so a leaked daemon is
/// reported rather than waited for forever.
const DAEMON_POLL_ATTEMPTS: u64 = 100;

/// Milliseconds [`shutdown_daemon`] waits between two polls.
const DAEMON_POLL_SLEEP_MS: u64 = 100;

/// The scratch root of THIS test process: `test-scratch-end-to-end/p<pid>`.
fn scratch_root() -> PathBuf {
    return PathBuf::from(SCRATCH_PARENT).join(format!("p{}", std::process::id()));
}

/// Sweep this module's scratch PARENT down to the `p<pid>` segments of processes
/// that are GONE (GitHub issue #11): a run that crashed leaves its whole segment
/// behind and would break the hygiene gate forever. Only an entry whose WHOLE
/// name is `p<digits>` and whose `/proc/<pid>` entry is gone IMMEDIATELY before
/// the removal is touched; if `/proc` cannot be read at all, liveness cannot be
/// told and the sweep does NOTHING rather than guess.
fn sweep_dead_scratch_segments() {
    match std::fs::metadata("/proc") {
        Err(_) => {
            return;
        }
        Ok(_) => {}
    }
    let siblings: Vec<PathBuf> = match std::fs::read_dir(PathBuf::from(SCRATCH_PARENT)) {
        Err(_) => {
            return;
        }
        Ok(entries) => {
            let mut paths = Vec::<PathBuf>::new();
            for entry in entries {
                match entry {
                    Err(_) => {}
                    Ok(one) => {
                        paths.push(one.path());
                    }
                }
            }
            paths
        }
    };
    for path in siblings.into_iter() {
        let name = match path.file_name() {
            None => {
                continue;
            }
            Some(given) => given.to_string_lossy().to_string(),
        };
        let digits = match name.strip_prefix("p") {
            None => {
                continue;
            }
            Some(rest) => rest,
        };
        if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let pid = match digits.parse::<u32>() {
            Err(_) => {
                continue;
            }
            Ok(number) => number,
        };
        if pid == std::process::id() {
            continue;
        }
        match std::fs::metadata(format!("/proc/{pid}")) {
            Ok(_) => {
                continue;
            }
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
/// shape that keeps this suite from running against a scratch directory that
/// vanished mid-creation under a sibling test's cleanup.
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
        std::thread::sleep(std::time::Duration::from_millis(SCRATCH_CREATE_SLEEP_MS));
        tries += 1;
    }
    panic!(
        "cannot create the scratch directory of the end-to-end journey after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
        dir.display()
    );
}

/// A scratch data directory below this process's root, removed first if a failed
/// run left it behind, and ABSOLUTE because the daemon child reads the
/// `--data-dir` and the import path through its OWN process.
fn scratch(name: &str) -> PathBuf {
    let dir = scratch_root().join(name);
    match std::fs::remove_dir_all(&dir) {
        Err(_reason) => {}
        Ok(_) => {}
    }
    create_scratch_dir(&dir);
    match std::fs::canonicalize(&dir) {
        Err(reason) => {
            panic!("cannot make the scratch data dir absolute: {reason}");
        }
        Ok(held) => {
            return held;
        }
    }
}

/// Remove a scratch data directory, then this process's segment and the parent
/// once the last test of this suite is done (best effort: a sibling test still
/// running keeps the directory non-empty, so the removal is simply refused).
fn cleanup(dir: &PathBuf) {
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

/// The configuration of the scratch data directory: the endpoint the daemon
/// binds, and the idle timeout the client hands the SPAWNED child. The idle
/// timeout is 30 SECONDS so the leaked daemon of a FAILED test is gone in half a
/// minute instead of holding the documented 15 minutes — and far too long to end
/// the daemon between two calls of this journey. It is NEVER rewritten
/// mid-journey: the byte-identity of `state/markers.csv` needs the very same
/// configuration the first call read.
fn write_data_config(dir: &PathBuf, port: i64) {
    let text = format!(
        "core.address = \"127.0.0.1:{at}\"\ncore.idle_timeout = 30\n",
        at = port.to_string()
    );
    match std::fs::write(dir.join("phin.toml"), text.as_bytes()) {
        Err(reason) => {
            panic!("cannot write the scratch phin.toml: {reason}");
        }
        Ok(_) => {}
    }
}

/// A port NO listener holds, asked of the OS (`bind` on port `0`, read back with
/// `local_addr`), repeated while it names `transport_cfg::DEFAULT_PORT` (which
/// sits INSIDE this host's ephemeral range). The probe listener drops before the
/// daemon binds — the RESIDUAL port race of GitHub issue #13 — and this test
/// does NOT paper over it with a retry loop: a daemon that cannot bind shows up
/// as step (a)'s own complaint, naming the port and the address.
fn free_port() -> i64 {
    let mut tries: i64 = 0;
    let mut last: i64 = 0;
    while tries < 20 {
        match std::net::TcpListener::bind(("127.0.0.1", 0)) {
            Err(reason) => {
                panic!("cannot learn a free port from the OS: {reason}");
            }
            Ok(listener) => match listener.local_addr() {
                Err(reason) => {
                    panic!("cannot read back the free port: {reason}");
                }
                Ok(address) => {
                    last = address.port() as i64;
                    if last != transport_cfg::DEFAULT_PORT {
                        return last;
                    }
                }
            },
        }
        tries += 1;
    }
    eprintln!("note: the free-port probe kept naming {last}");
    return last;
}

/// The sibling rule of decision D5 for one executable of this build:
/// `<dir of current_exe()'s directory>/../<name>`, tried at EVERY successive
/// ancestor of that directory. This package owns NO bin target, so
/// `CARGO_BIN_EXE_*` is unset here and this rule is the one that applies;
/// walking the executable's OWN ancestors keeps the rule exactly the sibling
/// rule while assuming NOTHING else about the `target/` layout — this cargo
/// places an integration-test executable below `build/<pkg>/<hash>/out/` rather
/// than beside `deps/`, so the one-step rule would not reach the binaries
/// (accepted addendum I1). The FIRST ancestor tried is the one D5 names.
fn exe_sibling(name: &str) -> PathBuf {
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
        "missing the {name} executable at {}; run cargo test --workspace",
        first.display()
    );
}

/// The `phin-cli` executable of THIS build: the environment seam first (unset
/// for a package that owns no bin target), then the sibling rule.
fn cli_bin() -> PathBuf {
    match option_env!("CARGO_BIN_EXE_phin-cli") {
        Some(held) => {
            return PathBuf::from(held);
        }
        None => {}
    }
    return exe_sibling("phin-cli");
}

/// The `core` daemon executable the journey spawns THROUGH the client — the
/// client is the one that spawns it, told which executable to spawn by
/// `--core-executable=` (the D2 flag).
fn core_bin() -> PathBuf {
    match option_env!("CARGO_BIN_EXE_phin-core") {
        Some(held) => {
            return PathBuf::from(held);
        }
        None => {}
    }
    return exe_sibling("phin-core");
}

/// The READ-ONLY `testdata/` fixture directory as an ABSOLUTE path: the daemon
/// child reads the import path through its OWN process, and the fixture
/// directory is the journey's SOURCE, never a place it writes. Integration tests
/// run with the package dir as their working directory, so the repo file is
/// found by walking up the parents.
fn fixture_dir() -> PathBuf {
    let mut dir = match std::env::current_dir() {
        Err(reason) => {
            panic!("cannot read the current directory: {reason}");
        }
        Ok(held) => held,
    };
    loop {
        let candidate = dir.join("testdata");
        if candidate.is_dir() {
            match std::fs::canonicalize(&candidate) {
                Err(_reason) => {
                    return candidate;
                }
                Ok(held) => {
                    return held;
                }
            }
        }
        match dir.parent() {
            None => {
                panic!(
                    "the read-only testdata/ fixture directory was not findable from the tests package directory"
                );
            }
            Some(parent) => {
                dir = parent.to_path_buf();
            }
        }
    }
}

/// What one CLI process run left behind: the exit code and the two streams, each
/// read back from the FILE that run wrote it into.
struct Run {
    pub code: i32,
    pub out: String,
    pub err: String,
}

/// The whole text of `path`, read back after a CLI run wrote it.
fn read_of(path: &PathBuf) -> String {
    match std::fs::read_to_string(path) {
        Err(reason) => {
            panic!("cannot read back the cli's own output at {path:?}: {reason}");
        }
        Ok(held) => {
            return held;
        }
    }
}

/// The whole BYTES of `path` — the unit of the no-op assertion, which is a BYTE
/// comparison of the store files, never a counter the CLI rendered.
fn read_bytes(path: &PathBuf) -> Vec<u8> {
    match std::fs::read(path) {
        Err(reason) => {
            panic!("cannot read the bytes of {} : {reason}", path.display());
        }
        Ok(held) => held,
    }
}

/// Run the CLI as a PROCESS: `words` are the argv AFTER the program name, and the
/// two streams land in FILES of the test's own scratch data directory (never
/// pipes — see the header comment).
fn run_cli(dir: &PathBuf, words: &Vec<String>) -> Run {
    let out_path = dir.join("cli-stdout.log");
    let err_path = dir.join("cli-stderr.log");
    let out_file = match std::fs::File::create(&out_path) {
        Err(reason) => {
            panic!("cannot open the stdout file of a cli run: {reason}");
        }
        Ok(held) => held,
    };
    let err_file = match std::fs::File::create(&err_path) {
        Err(reason) => {
            panic!("cannot open the stderr file of a cli run: {reason}");
        }
        Ok(held) => held,
    };
    let mut child = match Command::new(cli_bin())
        .args(words)
        .stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file))
        .spawn()
    {
        Err(reason) => {
            panic!("the cli executable could not be started: {reason}");
        }
        Ok(held) => held,
    };
    let status = match child.wait() {
        Err(reason) => {
            panic!("the cli process could not be waited for: {reason}");
        }
        Ok(held) => held,
    };
    let code = match status.code() {
        None => {
            panic!(
                "the cli was killed by a signal ({status}): its stderr file held [{shown}]",
                shown = read_of(&err_path)
            );
        }
        Some(held) => held,
    };
    return Run {
        code: code,
        out: read_of(&out_path),
        err: read_of(&err_path),
    };
}

/// The global flags of one CLI call against the scratch data directory:
/// `--flag=value`, the spelling the whole build uses, ahead of the verb, and the
/// daemon executable the client is allowed to spawn (D2).
fn global_flags(dir: &PathBuf) -> Vec<String> {
    return [
        format!("--data-dir={dir}", dir = dir.to_string_lossy()),
        format!("--core-executable={at}", at = core_bin().to_string_lossy()),
    ]
    .to_vec();
}

/// Copy the two store files the journey starts ON into the daemon's data
/// directory: `transactions.csv` and `categories.csv` of the READ-ONLY
/// `testdata/` fixtures — the very two-name list of
/// `core/tests/set_category_lifecycle.rs::copy_store`. The COPIED
/// `transactions.csv` is the seeded store the correction targets; the copied
/// `categories.csv` is what makes `food:supermarket` a node of the tree. Nothing
/// here copies a rule file: the journey's pre-state is a store with NO rules at
/// all, which is what step (b) asserts.
fn copy_store(fixtures: &PathBuf, dir: &PathBuf) -> Vec<String> {
    let mut complaints = Vec::<String>::new();
    for name in ["transactions.csv", "categories.csv"].iter() {
        let held = match std::fs::read(fixtures.join(name)) {
            Err(reason) => {
                complaints.push(format!(
                    "step 5: the fixture store file {name} is unreadable: {reason}"
                ));
                continue;
            }
            Ok(held) => held,
        };
        match std::fs::write(dir.join(name), &held) {
            Err(reason) => {
                complaints.push(format!(
                    "step 5: cannot write {name} into the scratch data directory: {reason}"
                ));
            }
            Ok(_) => {}
        }
    }
    return complaints;
}

/// The nonce `state/core.lock` carries, exactly as `proto` reads it (the file's
/// existence proves nothing: a SPAWNED daemon writes a FRESH nonce, so the nonce
/// is what proves a REUSE).
fn lock_nonce(dir: &PathBuf) -> String {
    let path = dir.join("state").join("core.lock");
    let text = match std::fs::read_to_string(&path) {
        Err(reason) => {
            panic!("the scratch daemon left no readable state/core.lock at {path:?}: {reason}");
        }
        Ok(held) => held,
    };
    match parse_lock(&text).0 {
        None => {
            panic!("the scratch daemon wrote a lock file proto cannot read: {text:?}");
        }
        Some(record) => {
            return record.nonce.to_string();
        }
    }
}

/// Whether `state/core.lock` is there.
fn lock_is_present(dir: &PathBuf) -> bool {
    return dir.join("state").join("core.lock").is_file();
}

/// The `shutdown` of the scratch daemon, on EVERY path of the journey: the ONE
/// way an interface ends a daemon (no interface ever KILLS one), followed by the
/// bounded poll that shows the child left.
///
/// THE POLL: the daemon child of this journey is the CLI's child, never a child
/// of THIS test, so there is no handle for a `try_wait`. The bounded poll is
/// therefore taken on the two things the daemon itself does when it leaves: it
/// removes its OWN lock file (the rule that no interface ever removes a lock),
/// and it releases the endpoint it held — proven by naming that very address
/// again. Both are BOUNDED (100 polls of 100 ms).
fn shutdown_daemon(dir: &PathBuf, port: i64) -> Vec<String> {
    let mut complaints = Vec::<String>::new();
    let mut words = global_flags(dir);
    words.push("shutdown".to_string());
    let out = run_cli(dir, &words);
    if out.code != 0 {
        complaints.push(format!(
            "step (j): the shutdown verb returned exit {code}, its stdout file held [{shown}] and its stderr file held [{shown_err}]",
            code = out.code,
            shown = out.out,
            shown_err = out.err
        ));
        return complaints;
    }
    let mut looks: u64 = 0;
    while lock_is_present(dir) && looks < DAEMON_POLL_ATTEMPTS {
        std::thread::sleep(std::time::Duration::from_millis(DAEMON_POLL_SLEEP_MS));
        looks += 1;
    }
    if lock_is_present(dir) {
        complaints.push(format!(
            "step (j): the daemon kept its state/core.lock for {DAEMON_POLL_ATTEMPTS} polls of {DAEMON_POLL_SLEEP_MS} ms after the shutdown verb answered"
        ));
    }
    let address = format!("127.0.0.1:{port}");
    match std::net::TcpListener::bind(("127.0.0.1", port as u16)) {
        Err(reason) => {
            complaints.push(format!(
                "step (j): the shutdown ended the session but the endpoint {address} named by phin.toml is still held: {reason}"
            ));
        }
        Ok(_released) => {}
    }
    return complaints;
}

/// The integer a rendered `result` line carries for `key`: the payload pairs of
/// a `result` event are `key=value` segments joined by `; ` AFTER the `<cmd>: `
/// header, so the value of a key reaches to the next `; ` separator or the end of
/// the line. The header is cut off FIRST — the first payload pair sits right
/// behind it. `None` names a key that is absent, or a value that is no integer.
fn rendered_value(line: &str, key: &str) -> Option<i64> {
    let payload = match line.find(": ") {
        None => line,
        Some(index) => &line[index + 2..],
    };
    let prefix = format!("{key}=");
    for pair in payload.split("; ") {
        match pair.strip_prefix(prefix.as_str()) {
            None => {
                continue;
            }
            Some(value) => {
                return value.parse::<i64>().ok();
            }
        }
    }
    return None;
}

/// The `result` line of `cmd` in a CLI stdout text, `None` when the run wrote
/// none.
fn result_line(out: &str, cmd: &str) -> Option<String> {
    return out
        .lines()
        .find(|line| line.starts_with(format!("{cmd}:").as_str()))
        .map(|line| line.to_string());
}

/// The ids of the stored transactions, in file order (`read_overrides` needs the
/// ids on file to tell an orphan override from a real one).
fn stored_ids(dir: &PathBuf) -> Vec<String> {
    let text = match std::fs::read_to_string(dir.join("transactions.csv")) {
        Err(_reason) => {
            return Vec::<String>::new();
        }
        Ok(held) => held,
    };
    let mut ids = Vec::<String>::new();
    for row in store_transactions::read(&text).0.iter() {
        ids.push(row.id.to_string());
    }
    return ids;
}

/// The last-wins annotation rows of `annotations.csv`, folded exactly as the
/// daemon's own `list-pending` folds them (the file is append-only: a superseded
/// row of a confirmed annotation is GONE from the fold, it is not removed from
/// the file).
fn surviving_annotations(dir: &PathBuf) -> (Vec<Annotation>, Vec<String>) {
    let path = dir.join("annotations.csv");
    let text = match std::fs::read_to_string(&path) {
        Err(reason) => {
            return (
                Vec::<Annotation>::new(),
                vec![format!(
                    "the journey left no readable annotations.csv at {}: {reason}",
                    path.display()
                )],
            );
        }
        Ok(held) => held,
    };
    let (rows, errors) = store_sidefiles::read_annotations(&text);
    let mut complaints = Vec::<String>::new();
    for error in errors.iter() {
        complaints.push(format!("annotations.csv does not read clean: {error:?}"));
    }
    return (store_sidefiles::last_wins_annotations(&rows), complaints);
}

/// The PENDING rows of the fold — the rows `list-pending` lists: an EMPTY `ref`
/// AND confidence exactly [`link::CONF_PENDING`] (decision D8).
fn pending_of(rows: &[Annotation]) -> Vec<&Annotation> {
    let mut pending = Vec::<&Annotation>::new();
    for row in rows.iter() {
        if row.r#ref.is_empty() && row.confidence == link::CONF_PENDING {
            pending.push(row);
        }
    }
    return pending;
}

/// The last-wins fold of the override rows of `overrides.csv`: the LAST row for
/// an id wins, the order of the file is kept (`doc/architecture/data-files.md`,
/// the same fold `store_sidefiles::last_wins_annotations` performs for
/// `annotations.csv`).
fn last_wins_overrides(rows: &[Override]) -> Vec<&Override> {
    let mut kept = Vec::<&Override>::new();
    for row in rows.iter() {
        let mut replaced = false;
        for slot in kept.iter_mut() {
            if slot.id == row.id {
                *slot = row;
                replaced = true;
                break;
            }
        }
        if !replaced {
            kept.push(row);
        }
    }
    return kept;
}

/// The net cell of the row that names `path`, `None` when the row is there but
/// its net cell is not money. An ABSENT category row is the [`result::Cell`]
/// default of a fresh bucket: a category holding no transaction holds no row at
/// all, and its income, expense and net are all 0 — so the comparison below
/// reads the missing row as 0, which is how the `food:supermarket` row of the
/// BEFORE table enters the comparison (it IS new in the after table).
fn net_of(
    table: &result::Table,
    path: &str,
    category_column: usize,
    net_column: usize,
) -> Option<i64> {
    for row in table.rows.iter() {
        let named = match row.get(category_column) {
            None => {
                continue;
            }
            Some(cell) => match cell {
                result::Cell::Text(given) => given.to_string(),
                _other => {
                    continue;
                }
            },
        };
        if named != path {
            continue;
        }
        return match row.get(net_column) {
            Some(result::Cell::Money(amount)) => Some(*amount),
            _other => None,
        };
    }
    return Some(0);
}

/// The sum of the `net` column OVER THE ROWS THAT PARTITION THE STORE: the rows
/// naming a ROOT of the tree plus the grouped `unknown` row.
///
/// WHY NOT OVER EVERY ROW: a category's row covers that category AND every
/// descendant, each transaction exactly ONCE (the roll-up of
/// `analyse_categories`), so summing EVERY row of the table counts a transaction
/// once per ancestor row. The correction therefore moves the whole-column sum by
/// the moved amount for each extra ancestor row the moved transactions gained —
/// pinned below as its own assertion — and the CONSERVATION of the store's money
/// is taken over the partition, which holds each transaction exactly once.
fn net_over_partition(table: &result::Table, tree: &Tree, net_column: usize) -> Option<i64> {
    let mut total: i64 = 0;
    for row in table.rows.iter() {
        let named = match row.first() {
            None => {
                continue;
            }
            Some(cell) => match cell {
                result::Cell::Text(given) => given.to_string(),
                _other => {
                    continue;
                }
            },
        };
        let counts_once = named == analyse_categories::UNKNOWN_LABEL
            || category::roots(tree).iter().any(|root| *root == named);
        if !counts_once {
            continue;
        }
        match row.get(net_column) {
            Some(result::Cell::Money(amount)) => {
                total += amount;
            }
            _other => {
                return None;
            }
        }
    }
    return Some(total);
}

/// The whole journey, with the complaints COLLECTED so the caller can still end
/// the daemon and clean the scratch dir when a step failed. Every message names
/// its STEP LETTER and quotes what the CLI's own output FILES held.
fn journey(dir: &PathBuf, port: &i64) -> Vec<String> {
    let mut complaints = Vec::<String>::new();
    let fixtures = fixture_dir();

    // ---- step 5: the store the journey starts ON, and the import SOURCE.
    complaints.append(&mut copy_store(&fixtures, dir));

    // ---- step (a): import the READ-ONLY fixture DIRECTORY. This FIRST call is
    // what spawns the daemon; a daemon that cannot bind is REPORTED, never
    // retried (GitHub issue #13), and the complaint names port and address.
    let address = format!("127.0.0.1:{port}");
    let mut words = global_flags(dir);
    words.push("import".to_string());
    words.push(fixtures.to_string_lossy().to_string());
    let out = run_cli(dir, &words);
    if out.code != 0 {
        complaints.push(format!(
            "step (a): the import of the fixture directory exited {}, so the daemon never answered on {address} (this run probed port {port}): stdout file [{out}] stderr file [{err}]",
            out.code,
            out = out.out,
            err = out.err
        ));
        return complaints;
    }
    if out.err.len() != 0 {
        complaints.push(format!(
            "step (a): a successful import writes its events on stdout, never on stderr: stderr file [{}]",
            out.err
        ));
    }
    if !out.out.contains("progress import 1/13") {
        complaints.push(format!(
            "step (a): the walk of the fixture directory rendered as progress lines: stdout file [{}]",
            out.out
        ));
    }
    let import_line = match result_line(&out.out, "import") {
        None => {
            complaints.push(format!(
                "step (a): the import result line is missing: stdout file [{}] stderr file [{}]",
                out.out, out.err
            ));
            return complaints;
        }
        Some(line) => line.to_string(),
    };
    // `added=29` (task T14's GLS fixture and task T16's letter-spaced GLS
    // fixture included) and `annotations >= 10` are
    // the pinned fixture expectations
    // (`core/tests/import_lifecycle.rs`, `cli/tests/cli_lifecycle.rs`) and they
    // transfer unchanged to this setup, because the ids the import computes are
    // NOT the ids of the seeded fixture rows — the seeded rows are the fixture
    // store's own content hashes, the imported ones the core's content hash of
    // the statement, so nothing of the statement collides with the seed and all
    // 29 statement rows are ADDED. `linked` is the one number this setup does NOT
    // keep at the pinned 1: see the header comment and the store cross-check
    // below (every mail fact but issue #9's receipt has its seeded twin as the
    // single candidate, which is what links it).
    match rendered_value(&import_line, "added") {
        None => {
            complaints.push(format!(
                "step (a): the import line names no readable added counter: [{import_line}]"
            ));
        }
        Some(added) => {
            if added != 29 {
                complaints.push(format!(
                    "step (a): the five fixture statements add 29 transactions, this line says added={added}: [{import_line}]"
                ));
            }
        }
    }
    match rendered_value(&import_line, "annotations") {
        None => {
            complaints.push(format!(
                "step (a): the import line names no readable annotations counter: [{import_line}]"
            ));
        }
        Some(count) => {
            if count < 10 {
                complaints.push(format!(
                    "step (a): the mail fixtures annotate at least ten facts, this line says annotations={count}: [{import_line}]"
                ));
            }
        }
    }
    let linked = match rendered_value(&import_line, "linked") {
        None => {
            complaints.push(format!(
                "step (a): the import line names no readable linked counter: [{import_line}]"
            ));
            0
        }
        Some(count) => {
            if count != 8 {
                complaints.push(format!(
                    "step (a): with the fixture store copied in, eight mail facts find their seeded twin as the single candidate, this line says linked={count}: [{import_line}]"
                ));
            }
            count
        }
    };

    // The store the import wrote, read through the view's own readers: the
    // CLI's counters are the store's counters, so the rendered line and the
    // bytes on disk are pinned together.
    let store_view = view::read_view(dir);
    if store_view.corrupt_lines != 0 {
        complaints.push(format!(
            "step (a): a store line of the journey does not parse: {} corrupt",
            store_view.corrupt_lines
        ));
    }
    if store_view.entries.len() != 51 {
        complaints.push(format!(
            "step (a): the store holds {} transactions, expected the 22 seeded fixture rows plus the 29 statement rows",
            store_view.entries.len()
        ));
    }
    let (rows, mut store_complaints) = surviving_annotations(dir);
    complaints.append(&mut store_complaints);
    let mut linked_rows = 0;
    for row in rows.iter() {
        if row.r#ref.len() != 0 {
            linked_rows += 1;
        }
    }
    if linked_rows != linked {
        complaints.push(format!(
            "step (a): the import counter says linked={linked}, annotations.csv names {linked_rows} last-wins rows with a ref"
        ));
    }
    // The nonce of the daemon that served this very first call: the ONE daemon
    // this whole journey is about (step (j)).
    let nonce_of_the_journey = lock_nonce(dir);

    // ---- step (b): the PRE-STATE of the analysis, read through the library.
    // Entries come in `transactions.csv` order, so the first entry the view
    // cannot classify is the target — and the correction's TRANSACTION id is
    // taken from the VIEW, never scraped from the CLI's text. The task brief's
    // parenthetical "(there are 6)" counts the unknowns of a store that ALSO
    // carries the fixture `rules/sample.rules` (`core/src/technical/view.rs`'s
    // own fixture test); this journey copies NO rule file, so every stored
    // transaction is unknown before the correction — the very evidence that a
    // category is derived, not stored.
    let (tree, tree_complaints) = analyse_categories::category_tree_at(dir);
    for complaint in tree_complaints.iter() {
        complaints.push(format!("step (b): categories.csv: {complaint}"));
    }
    if !category::is_valid(&tree, TARGET_CATEGORY) {
        complaints.push(format!(
            "step (b): the pinned correction target [{TARGET_CATEGORY}] is not a node of the tree categories.csv builds"
        ));
    }
    let mut unknown_before = 0;
    for entry in store_view.entries.iter() {
        match &entry.category {
            Classification::Unknown => {
                unknown_before += 1;
            }
            Classification::Category(path) => {
                complaints.push(format!(
                    "step (b): the journey starts with no rule file at all, so {} must not classify as [{path}]",
                    entry.transaction.id
                ));
            }
        }
    }
    if unknown_before == 0 || unknown_before != store_view.entries.len() {
        complaints.push(format!(
            "step (b): every one of the {} stored transactions must be unknown before the correction, {unknown_before} are",
            store_view.entries.len()
        ));
    }
    let target = match store_view
        .entries
        .iter()
        .find(|entry| matches!(&entry.category, Classification::Unknown))
    {
        None => {
            complaints.push("step (b): the view names no unknown entry at all".to_string());
            return complaints;
        }
        Some(entry) => entry.transaction.id.to_string(),
    };
    let target_amount = match store_view
        .entries
        .iter()
        .find(|entry| entry.transaction.id == target)
    {
        None => {
            complaints.push(format!(
                "step (b): the view lost the target entry [{target}]"
            ));
            return complaints;
        }
        Some(entry) => entry.transaction.money.amount,
    };
    let before_table =
        analyse_categories::income_expense_by_category(&store_view.entries, &tree, None);

    // ---- step (c): the PENDING annotation is READ FROM THE STORE (empty ref,
    // confidence exactly `link::CONF_PENDING`), and the CLI has to name it.
    let (folded, mut pending_complaints) = surviving_annotations(dir);
    complaints.append(&mut pending_complaints);
    let pending = pending_of(&folded);
    let mut words = global_flags(dir);
    words.push("list-pending".to_string());
    let out = run_cli(dir, &words);
    if out.code != 0 {
        complaints.push(format!(
            "step (c): the first list-pending exited {}, stdout file [{out}] stderr file [{err}]",
            out.code,
            out = out.out,
            err = out.err
        ));
    }
    if !out.out.starts_with("list-pending:") {
        complaints.push(format!(
            "step (c): the listing renders its result line first, stdout file [{}]",
            out.out
        ));
    }
    if pending.len() != 1 {
        complaints.push(format!(
            "step (c): annotations.csv holds {} pending rows (empty ref, confidence {}), expected the one ambiguous receipt of GitHub issue #9",
            pending.len(),
            link::CONF_PENDING
        ));
    }
    let annotation_id = match pending.first() {
        None => {
            complaints
                .push("step (c): the store names no pending annotation to confirm".to_string());
            return complaints;
        }
        Some(row) => row.id.to_string(),
    };
    if !out.out.contains(annotation_id.as_str()) {
        complaints.push(format!(
            "step (c): the pending annotation [{annotation_id}] of the store is not named by the CLI's listing, stdout file [{}]",
            out.out
        ));
    }

    // ---- step (d): THE CORRECTION: a TRANSACTION id from the view, the pinned
    // category, the fixed reason `user`. The store side is the override plus the
    // learned rule, and the view shows the result because it DERIVES it.
    let transactions_path = dir.join("transactions.csv");
    let transactions_before = read_bytes(&transactions_path);
    let mut words = global_flags(dir);
    words.push("set-category".to_string());
    words.push(target.to_string());
    words.push(TARGET_CATEGORY.to_string());
    let out = run_cli(dir, &words);
    if out.code != 0 {
        complaints.push(format!(
            "step (d): the correction of [{target}] exited {}, stdout file [{out}] stderr file [{err}]",
            out.code,
            out = out.out,
            err = out.err
        ));
        return complaints;
    }
    let set_line = match result_line(&out.out, "set-category") {
        None => {
            complaints.push(format!(
                "step (d): the correction wrote no result line: stdout file [{}] stderr file [{}]",
                out.out, out.err
            ));
            return complaints;
        }
        Some(line) => line.to_string(),
    };
    let affected = match rendered_value(&set_line, "affected") {
        None => {
            complaints.push(format!(
                "step (d): the correction's result line names no affected counter: [{set_line}]"
            ));
            0
        }
        Some(count) => count,
    };
    if affected < 1 {
        complaints.push(format!(
            "step (d): the correction teaches a rule, so affected is at least 1, the line says {affected}: [{set_line}]"
        ));
    }
    let (overrides, orphans, override_errors) =
        store_sidefiles::read_overrides(&read_of(&dir.join("overrides.csv")), &stored_ids(dir));
    if override_errors.len() != 0 {
        complaints.push(format!(
            "step (d): overrides.csv does not read clean: {override_errors:?}"
        ));
    }
    if orphans.len() != 0 {
        complaints.push(format!(
            "step (d): overrides.csv names an id that is not stored: {orphans:?}"
        ));
    }
    let surviving = last_wins_overrides(&overrides);
    if surviving.len() != 1 {
        complaints.push(format!(
            "step (d): overrides.csv holds {} last-wins rows, expected exactly 1: {overrides:?}",
            surviving.len()
        ));
    } else if surviving[0].id != target
        || surviving[0].category != TARGET_CATEGORY
        || surviving[0].reason != "user"
    {
        complaints.push(format!(
            "step (d): the last-wins override row is {:?}, expected [{target}] -> [{TARGET_CATEGORY}] with the fixed reason [user]",
            surviving[0]
        ));
    }
    let learned_path = dir.join("rules").join(LEARNED_RULES_FILE);
    if !learned_path.is_file() {
        complaints.push(format!(
            "step (d): the correction left no rules/{LEARNED_RULES_FILE} at {}",
            learned_path.display()
        ));
        return complaints;
    }
    // R004's second half, and the reviewer's question "what if a category were
    // STORED per transaction?": the correction appended `overrides.csv` and one
    // learned rule and touched NOT ONE BYTE of `transactions.csv`. A stored
    // category column would have rewritten the fact file.
    if read_bytes(&transactions_path) != transactions_before {
        complaints.push(
            "step (d): transactions.csv changed bytes, although the correction only appends overrides.csv and one learned rule".to_string(),
        );
    }
    let after_view = view::read_view(dir);
    let mut moved = Vec::<i64>::new();
    let mut target_now = false;
    for entry in after_view.entries.iter() {
        match &entry.category {
            Classification::Category(path) => {
                if *path == TARGET_CATEGORY {
                    moved.push(entry.transaction.money.amount);
                    if entry.transaction.id == target {
                        target_now = true;
                    }
                }
            }
            Classification::Unknown => {}
        }
    }
    if !target_now {
        complaints.push(format!(
            "step (d): the derived view still does not classify [{target}] as [{TARGET_CATEGORY}]"
        ));
    }
    // The affected counter of the LEARNED RULE and the number of rows the
    // derived view moves are the SAME number: the rule generalizes (the fixture
    // description `REWE MARKT 12` is shared by eight rows of this store — four
    // seeded and four imported), which is why the step (e) delta below holds the
    // whole moved set and not only the target.
    if moved.len() as i64 != affected {
        complaints.push(format!(
            "step (d): the CLI reported affected={affected}, the derived view classifies as many as {} transactions as [{TARGET_CATEGORY}]",
            moved.len()
        ));
    }

    // ---- step (e): the DELTA of the analysis table — the plan's "final table"
    // evidence. THE SIGN CONVENTION of the three money columns, pinned here
    // rather than derived at run time (D10): `analyse_categories` sums the
    // POSITIVE amounts into `income`, the NEGATIVE ones into `expense` (kept
    // NEGATIVE), and `net` is exactly `income + expense`. A transaction that
    // LEAVES the grouped `unknown` row therefore RAISES that row's net by
    // `-amount` and LOWERS the net of the category it ENTERS by the SAME amount:
    //     delta(unknown.net)          = -sum(amounts of the moved rows)
    //     delta(food:supermarket.net) = +sum(amounts of the moved rows)
    // and because every moved amount here is NEGATIVE (an expense), the
    // `unknown` row's net goes UP, the `food:supermarket` net is NEGATIVE, and
    // the two deltas are EXACTLY OPPOSITE, each of the whole moved magnitude.
    // The pinned single-transaction magnitude of the task brief
    // ("|target.transaction.amount|") is the case affected == 1; the correction
    // here teaches a GENERALIZING rule, so the moved set is the rule's
    // `affected` rows and the target's own amount is one of them — see the
    // step (d) cross-check.
    let after_table =
        analyse_categories::income_expense_by_category(&after_view.entries, &tree, None);
    let net_column = match result::column_of(&before_table, "net") {
        None => {
            complaints.push(format!(
                "step (e): the before table carries no net column: {:?}",
                result::header(&before_table)
            ));
            return complaints;
        }
        Some(held) => held,
    };
    let category_column = match result::column_of(&before_table, "category") {
        None => {
            complaints.push(format!(
                "step (e): the before table carries no category column: {:?}",
                result::header(&before_table)
            ));
            return complaints;
        }
        Some(held) => held,
    };
    if result::column_of(&after_table, "net") != Some(net_column)
        || result::column_of(&after_table, "category") != Some(category_column)
    {
        complaints.push(format!(
            "step (e): the columns of the two tables differ: {:?} against {:?}",
            result::header(&before_table),
            result::header(&after_table)
        ));
        return complaints;
    }
    // `result::money_sum` is the exact fold of a money column: it refuses a
    // non-money cell (the `overflow` marker row) instead of skipping it, so both
    // tables are readable end to end here. The WHOLE-COLUMN sums pin the
    // roll-up's double count: the moved transactions gained exactly ONE ancestor
    // row (`food`), so the whole-column sum shifts by exactly the moved total —
    // every row of the pair `food` / `food:supermarket` covers them.
    let before_all = match result::money_sum(&before_table, net_column) {
        Err(reason) => {
            complaints.push(format!(
                "step (e): the net column of the before table is not money: {reason:?}"
            ));
            return complaints;
        }
        Ok(held) => held,
    };
    let after_all = match result::money_sum(&after_table, net_column) {
        Err(reason) => {
            complaints.push(format!(
                "step (e): the net column of the after table is not money: {reason:?}"
            ));
            return complaints;
        }
        Ok(held) => held,
    };
    let unknown_label = analyse_categories::UNKNOWN_LABEL;
    let unknown_before_net = match net_of(&before_table, unknown_label, category_column, net_column)
    {
        Some(held) => held,
        None => {
            complaints.push(format!(
                "step (e): the [{unknown_label}] row of the before table carries a non-money net cell"
            ));
            return complaints;
        }
    };
    let unknown_after_net = match net_of(&after_table, unknown_label, category_column, net_column) {
        Some(held) => held,
        None => {
            complaints.push(format!(
                "step (e): the [{unknown_label}] row of the after table carries a non-money net cell"
            ));
            return complaints;
        }
    };
    let target_before_net = match net_of(
        &before_table,
        TARGET_CATEGORY,
        category_column,
        net_column,
    ) {
        Some(held) => held,
        None => {
            complaints.push(format!(
                    "step (e): the [{TARGET_CATEGORY}] row of the before table carries a non-money net cell"
                ));
            return complaints;
        }
    };
    let target_after_net = match net_of(&after_table, TARGET_CATEGORY, category_column, net_column)
    {
        Some(held) => held,
        None => {
            complaints.push(format!(
                    "step (e): the [{TARGET_CATEGORY}] row of the after table carries a non-money net cell"
                ));
            return complaints;
        }
    };
    let mut moved_total: i64 = 0;
    for amount in moved.iter() {
        moved_total += amount;
    }
    let unknown_delta = unknown_after_net - unknown_before_net;
    let target_delta = target_after_net - target_before_net;
    if target_delta != -unknown_delta {
        complaints.push(format!(
            "step (e): the deltas are not exactly opposite: [{unknown_label}] net went {unknown_before_net} -> {unknown_after_net} (delta {unknown_delta}), [{TARGET_CATEGORY}] net went {target_before_net} -> {target_after_net} (delta {target_delta})"
        ));
    }
    if target_delta != moved_total {
        complaints.push(format!(
            "step (e): the net of [{TARGET_CATEGORY}] moved by {target_delta}, the amounts of the {} transactions the correction classified are {moved:?} totalling {moved_total}",
            moved.len()
        ));
    }
    if unknown_delta != -moved_total {
        complaints.push(format!(
            "step (e): the net of [{unknown_label}] moved by {unknown_delta}, expected the opposite of the moved total {moved_total}"
        ));
    }
    // The SIGN of every leg, exactly as the convention above writes it: the
    // target is an EXPENSE (negative), its new category's net is NEGATIVE, the
    // `unknown` row's net goes UP.
    if target_amount >= 0 {
        complaints.push(format!(
            "step (e): the fixture target [{target}] carries {target_amount}, an expense is the sign convention of this assertion"
        ));
    }
    if !(target_after_net < 0 && unknown_delta > 0 && moved_total < 0 && target_delta < 0) {
        complaints.push(format!(
            "step (e): the sign convention is broken: net of [{TARGET_CATEGORY}] is {target_after_net}, its delta is {target_delta}, the [{unknown_label}] delta is {unknown_delta}, the moved total is {moved_total}"
        ));
    }
    // The magnitude, pinned for THIS fixture: the eight `REWE MARKT` rows of the
    // store the learned rule covers are 4 seeded and 4 imported ones of -3999,
    // -3456 and -1500 minor units each, i.e. 20910 in total, of which the target
    // itself carries -3999.
    if moved_total != -20910 || unknown_delta != 20910 {
        complaints.push(format!(
            "step (e): the magnitude of the move is 20910 minor units (eight REWE MARKT rows, the target [{target}] among them at {target_amount}): moved total {moved_total}, unknown delta {unknown_delta}"
        ));
    }
    // CONSERVATION: over the partition of the store (the root rows plus the
    // grouped unknown row) the correction moves money between rows and creates
    // or destroys none.
    let before_partition = match net_over_partition(&before_table, &tree, net_column) {
        Some(held) => held,
        None => {
            complaints.push(
                "step (e): a partition row of the before table carries a non-money net cell"
                    .to_string(),
            );
            return complaints;
        }
    };
    let after_partition = match net_over_partition(&after_table, &tree, net_column) {
        Some(held) => held,
        None => {
            complaints.push(
                "step (e): a partition row of the after table carries a non-money net cell"
                    .to_string(),
            );
            return complaints;
        }
    };
    if before_partition != after_partition {
        complaints.push(format!(
            "step (e): the net of the store's partition rows went from {before_partition} to {after_partition} although the correction merely reclassified"
        ));
    }
    // The WHOLE-COLUMN sum, by contrast, moves by exactly the moved total — the
    // one extra roll-up row the moved transactions gained (`food`). Pinned so no
    // reader can mistake the partition sum for the column sum.
    if after_all - before_all != moved_total {
        complaints.push(format!(
            "step (e): the whole net column moved by {}, the roll-up of the moved transactions adds exactly one ancestor row ({moved_total})",
            after_all - before_all
        ));
    }

    // ---- step (f): confirm the PENDING annotation, with the store's id and the
    // journey's transaction, then list again.
    let mut words = global_flags(dir);
    words.push("confirm-annotation".to_string());
    words.push(annotation_id.to_string());
    words.push(format!("--id={target}"));
    let out = run_cli(dir, &words);
    if out.code != 0 {
        complaints.push(format!(
            "step (f): the confirmation of [{annotation_id}] --id {target} exited {}, stdout file [{out}] stderr file [{err}]",
            out.code,
            out = out.out,
            err = out.err
        ));
    }
    let (folded, mut confirm_complaints) = surviving_annotations(dir);
    complaints.append(&mut confirm_complaints);
    let mut found = None;
    for row in folded.iter() {
        if row.id == annotation_id {
            found = Some(row);
        }
    }
    match &found {
        None => {
            complaints.push(format!(
                "step (f): annotations.csv holds no last-wins row for the confirmed annotation [{annotation_id}]"
            ));
        }
        Some(row) => {
            if row.r#ref.len() == 0 {
                complaints.push(format!(
                    "step (f): the last-wins row of [{annotation_id}] still names an empty ref"
                ));
            } else if row.r#ref != target {
                complaints.push(format!(
                    "step (f): the last-wins row of [{annotation_id}] names ref [{}], expected the journey's transaction [{target}]",
                    row.r#ref
                ));
            }
        }
    }
    let mut words = global_flags(dir);
    words.push("list-pending".to_string());
    let out = run_cli(dir, &words);
    if out.code != 0 {
        complaints.push(format!(
            "step (f): the second list-pending exited {}, stdout file [{out}] stderr file [{err}]",
            out.code,
            out = out.out,
            err = out.err
        ));
    }
    if out.out.contains(annotation_id.as_str()) {
        complaints.push(format!(
            "step (f): the confirmed annotation [{annotation_id}] is still listed as pending, stdout file [{}]",
            out.out
        ));
    }

    // ---- step (g): the analysis through the CLI, for the RENDERED header only
    // (the MEANING of the table is step (e)'s, through the library).
    let mut words = global_flags(dir);
    words.push("analyze".to_string());
    words.push(analyse_categories::NAME.to_string());
    let out = run_cli(dir, &words);
    if out.code != 0 {
        complaints.push(format!(
            "step (g): the analyze of [{}] exited {}, stdout file [{out}] stderr file [{err}]",
            analyse_categories::NAME,
            out.code,
            out = out.out,
            err = out.err
        ));
    }
    if !out.out.contains("| category | income | expense | net |") {
        complaints.push(format!(
            "step (g): the rendered table header of the categories analysis is missing, stdout file [{}]",
            out.out
        ));
    }

    // ---- step (h): the report document, written twice.
    let mut words = global_flags(dir);
    words.push("report".to_string());
    words.push("markdown".to_string());
    let out = run_cli(dir, &words);
    if out.code != 0 {
        complaints.push(format!(
            "step (h): the report exited {}, stdout file [{out}] stderr file [{err}]",
            out.code,
            out = out.out,
            err = out.err
        ));
        return complaints;
    }
    let report_line = match result_line(&out.out, "report") {
        None => {
            complaints.push(format!(
                "step (h): the report wrote no result line: stdout file [{}] stderr file [{}]",
                out.out, out.err
            ));
            return complaints;
        }
        Some(line) => line.to_string(),
    };
    if report_line != "report: format=markdown; path=report/all.md" {
        complaints.push(format!(
            "step (h): the report result line is [{report_line}], expected [report: format=markdown; path=report/all.md] (stdout file [{}])",
            out.out
        ));
    }
    let document = dir.join("report").join("all.md");
    let bytes_first = match std::fs::read(&document) {
        Err(reason) => {
            complaints.push(format!(
                "step (h): the report wrote no document at {}: {reason}",
                document.display()
            ));
            return complaints;
        }
        Ok(held) => held,
    };
    let text = match std::str::from_utf8(&bytes_first) {
        Err(reason) => {
            complaints.push(format!(
                "step (h): the report document is not UTF-8: {reason}"
            ));
            return complaints;
        }
        Ok(held) => held.to_string(),
    };
    match text.lines().next() {
        None => {
            complaints.push("step (h): the report document is empty".to_string());
        }
        Some(line) => {
            if line != "# Phin report all years" {
                complaints.push(format!(
                    "step (h): the document opens with [{line}], expected [# Phin report all years]"
                ));
            }
        }
    }
    for heading in [
        "## income and expenses by category",
        "## cash flow",
        "## monthly statistics",
        "## biggest spendings",
    ]
    .iter()
    {
        if !text.contains(heading) {
            complaints.push(format!(
                "step (h): the report document holds no section [{heading}]"
            ));
        }
    }
    // The SECOND write of the SAME document: the very same bytes, and the
    // previous document kept in the plain-append `.bak` the `fs_atomic` contract
    // promises. The `.bak` is EXPECTED here, it is no leftover.
    let mut words = global_flags(dir);
    words.push("report".to_string());
    words.push("markdown".to_string());
    let out = run_cli(dir, &words);
    if out.code != 0 {
        complaints.push(format!(
            "step (h): the second report exited {}, stdout file [{out}] stderr file [{err}]",
            out.code,
            out = out.out,
            err = out.err
        ));
    }
    if read_bytes(&document) != bytes_first {
        complaints.push(format!(
            "step (h): the second report wrote bytes that differ from the first document at {}",
            document.display()
        ));
    }
    let backup = dir.join("report").join("all.md.bak");
    match std::fs::read(&backup) {
        Err(reason) => {
            complaints.push(format!(
                "step (h): the second write left no report/all.md.bak at {}: {reason}",
                backup.display()
            ));
        }
        Ok(held) => {
            if held != bytes_first {
                complaints.push(format!(
                    "step (h): report/all.md.bak holds {} bytes, the first document held {}, and they are not the same bytes",
                    held.len(),
                    bytes_first.len()
                ));
            }
        }
    }

    // ---- step (i): THE NO-OP SECOND RUN. Five store files are snapshotted as
    // BYTES, the same commands run again, and the assertion is the BYTE
    // COMPARISON — "the CLI said added=0" is the side evidence, never the point.
    let snapshot_files: [(&str, PathBuf); 5] = [
        ("transactions.csv", dir.join("transactions.csv")),
        ("annotations.csv", dir.join("annotations.csv")),
        ("overrides.csv", dir.join("overrides.csv")),
        (
            "rules/90-learned.txt",
            dir.join("rules").join(LEARNED_RULES_FILE),
        ),
        ("state/markers.csv", dir.join("state").join("markers.csv")),
    ];
    let mut snapshot = Vec::<Vec<u8>>::new();
    for (_name, path) in snapshot_files.iter() {
        snapshot.push(read_bytes(path));
    }

    let mut words = global_flags(dir);
    words.push("import".to_string());
    words.push(fixtures.to_string_lossy().to_string());
    let out = run_cli(dir, &words);
    if out.code != 0 {
        complaints.push(format!(
            "step (i): the second import exited {}, stdout file [{out}] stderr file [{err}]",
            out.code,
            out = out.out,
            err = out.err
        ));
    }
    let again_line = match result_line(&out.out, "import") {
        None => {
            complaints.push(format!(
                "step (i): the second import wrote no result line: stdout file [{}] stderr file [{}]",
                out.out, out.err
            ));
            String::new()
        }
        Some(line) => line.to_string(),
    };
    match rendered_value(&again_line, "added") {
        None => {
            complaints.push(format!(
                "step (i): the second import names no added counter: [{again_line}]"
            ));
        }
        Some(added) => {
            if added != 0 {
                complaints.push(format!(
                    "step (i): the store is append-only and idempotent, the second import says added={added}: [{again_line}]"
                ));
            }
        }
    }
    match rendered_value(&again_line, "linked") {
        None => {
            complaints.push(format!(
                "step (i): the second import names no linked counter: [{again_line}]"
            ));
        }
        Some(count) => {
            if count != 0 {
                complaints.push(format!(
                    "step (i): the annotated mailboxes are marker-skipped, so nothing links a second time; the counter says {count}: [{again_line}]"
                ));
            }
        }
    }

    let mut words = global_flags(dir);
    words.push("set-category".to_string());
    words.push(target.to_string());
    words.push(TARGET_CATEGORY.to_string());
    let out = run_cli(dir, &words);
    if out.code != 0 {
        complaints.push(format!(
            "step (i): the second set-category exited {}, stdout file [{out}] stderr file [{err}]",
            out.code,
            out = out.out,
            err = out.err
        ));
    }
    let second_set = match result_line(&out.out, "set-category") {
        None => {
            complaints.push(format!(
                "step (i): the second correction wrote no result line: stdout file [{}] stderr file [{}]",
                out.out, out.err
            ));
            String::new()
        }
        Some(line) => line.to_string(),
    };
    match rendered_value(&second_set, "affected") {
        None => {
            complaints.push(format!(
                "step (i): the second correction names no affected counter: [{second_set}]"
            ));
        }
        Some(count) => {
            if count != affected {
                complaints.push(format!(
                    "step (i): the second correction says affected={count}, the first one said {affected}: [{second_set}] against [{set_line}]"
                ));
            }
        }
    }

    let mut words = global_flags(dir);
    words.push("report".to_string());
    words.push("markdown".to_string());
    let out = run_cli(dir, &words);
    if out.code != 0 {
        complaints.push(format!(
            "step (i): the third report exited {}, stdout file [{out}] stderr file [{err}]",
            out.code,
            out = out.out,
            err = out.err
        ));
    }
    if read_bytes(&document) != bytes_first {
        complaints.push(format!(
            "step (i): the report document changed bytes although nothing in the store did: {}",
            document.display()
        ));
    }
    for index in 0..snapshot_files.len() {
        let (name, path) = (&snapshot_files[index].0, &snapshot_files[index].1);
        let held = read_bytes(path);
        if held != snapshot[index] {
            complaints.push(format!(
                "step (i): {name} is NOT byte-identical to the {} bytes it held before the second run; it holds {} bytes now",
                snapshot[index].len(),
                held.len()
            ));
        }
    }

    // ---- step (j): ONE daemon served the whole journey. The nonce is taken
    // right AFTER the first call (before it there is no lock file at all — that
    // very first call is what spawns the daemon) and compared at the end: a
    // SPAWNED daemon writes a FRESH nonce, so the equal nonce proves no second
    // daemon was started.
    let at_the_end = lock_nonce(dir);
    if nonce_of_the_journey != at_the_end {
        complaints.push(format!(
            "step (j): one daemon served the whole journey: the lock nonce went from [{}] to [{at_the_end}], so a second daemon was started",
            nonce_of_the_journey
        ));
    }
    return complaints;
}

#[test]
fn end_to_end_import_refine_confirm_analyze_report_and_the_second_run_is_a_no_op() {
    let dir = scratch("journey");
    let port = free_port();
    write_data_config(&dir, port);
    // The scenario COLLECTS its complaints, and a scenario that panics inside a
    // harness helper (a file of the scratch dir that cannot be read, the cli
    // that cannot be spawned) is caught so the teardown below still runs on
    // EVERY path: the daemon ends through the `shutdown` verb, never by killing
    // it, and the scratch dir goes with it.
    let started = std::panic::AssertUnwindSafe(|| journey(&dir, &port));
    let outcome = std::panic::catch_unwind(started);
    let mut complaints = match outcome {
        Ok(held) => held,
        Err(_) => vec![
            "the journey panicked inside a harness helper; the panic message is above, the teardown followed".to_string(),
        ],
    };
    let mut ended = shutdown_daemon(&dir, port);
    complaints.append(&mut ended);
    cleanup(&dir);
    if complaints.len() != 0 {
        panic!("{}", complaints.join("\n"));
    }
}
