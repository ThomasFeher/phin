// ============================================================================
// Plan item 6.1b — THE COMMAND-LINE CLIENT AGAINST A REAL DAEMON.
//
// What THIS file pins is the interface flow of `architecture.md:245-250` seen
// as a PROCESS: the `cli` executable runs, finds or starts the `core` daemon,
// handshakes, sends the ONE command of the verb, renders the events, and picks
// the exit code of D3. Nothing here talks to a library: every assertion goes
// through a `std::process` run of the built `cli` and the bytes it writes.
//
// THE ACCEPTANCE OF 6.1 IS THE SECOND CALL: "a second CLI invocation while a
// daemon runs reuses it". That is pinned by the NONCE of `state/core.lock` —
// the file's existence proves nothing, a SPAWNED daemon would write a FRESH
// nonce (`transport.rs`: the interface re-reads the lock after a spawn and
// never reuses a stale nonce), so an equal nonce before and after the second
// call is the proof that NOTHING was spawned and the running daemon answered.
//
// WHY THE SCRATCH DATA DIR IS THE DATA DIRECTORY AND `testdata/` IS ONLY READ:
// `plan.md:20-21` and `testdata/README.md` make the fixtures read-only, and the
// daemon child writes its store under the `--data-dir` it was handed. So the
// scratch dir below the MODULE-PRIVATE parent `test-scratch-cli-lifecycle`
// becomes the data directory (`--data-dir=`), carries a `phin.toml` naming a
// FREE port and a SHORT idle timeout, and is gone at the end — after the
// `shutdown` that ends the daemon (D9: an interface never removes the lock, so
// ending the daemon is what the test asks for; the idle timeout is only the
// backstop of a FAILED test, 30 seconds rather than the documented 15 minutes
// of a real data directory).
//
// THE PROCESS ID SEGMENT of the scratch root (GitHub issue #11): `cargo test`
// starts this binary with the `cli` package directory as its working
// directory, so TWO concurrent runs of this suite share even the module-private
// parent; the per-process segment is what keeps them apart, exactly as
// `core/src/technical/transport.rs` and `technical/fs_atomic.rs` now do.
//
// EVERY wait is bounded by the client's own protocol (no test can HANG: the
// daemon answers or the connection ends — see the `shutdown` test, which pins
// that the end of the stream ENDS the client's loop instead of waiting
// forever), and every check runs to the end with the complaints COLLECTED, so
// the `shutdown` and the `cleanup` below happen on the failure path too — no
// child daemon outlives its test.
// ============================================================================

use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use core::technical::store_transactions;
use proto::handshake::parse_lock;

/// The MODULE-PRIVATE scratch parent of this suite, below the package
/// directory; every test owns a directory named for itself, and the PROCESS
/// segment below it keeps two concurrent runs of the same suite apart (GitHub
/// issue #11).
const SCRATCH_PARENT: &str = "test-scratch-cli-lifecycle";

/// The scratch root of THIS test process: `test-scratch-cli-lifecycle/p<pid>`.
fn scratch_root() -> PathBuf {
    return PathBuf::from(SCRATCH_PARENT).join(format!("p{}", std::process::id()));
}

/// A scratch data directory below this process's root, removed first if a
/// failed run left it behind, and ABSOLUTE because the daemon child reads the
/// `--data-dir` and the import path through its OWN process.
fn scratch(name: &str) -> PathBuf {
    let dir = scratch_root().join(name);
    match std::fs::remove_dir_all(&dir) {
        Err(_reason) => {}
        Ok(_) => {}
    }
    match std::fs::create_dir_all(&dir) {
        Err(reason) => {
            panic!("cannot create the scratch data dir of a cli lifecycle test: {reason}");
        }
        Ok(_) => {}
    }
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
/// binds, and the idle timeout the client hands the SPAWNED child (the client
/// reads `core.idle_timeout` back with `transport_cfg::idle_timeout_or_default`
/// and passes it as `--idle-timeout=`, exactly as `architecture.md:249` fixes
/// for a daemon an interface starts). The idle timeout is 30 SECONDS here so a
/// leaked daemon of a FAILED test is gone in half a minute instead of holding
/// the documented 15 minutes — and still far too long to end the daemon
/// between the first call of a reuse test and its second.
fn write_data_config(dir: &PathBuf, port: i64) {
    let text = format!(
        "core.address = \"127.0.0.1:{at}\"\ncore.idle_timeout = 30\n",
        at = port.to_string()
    );
    match std::fs::write(&dir.join("phin.toml"), text.as_bytes()) {
        Err(reason) => {
            panic!("cannot write the scratch phin.toml: {reason}");
        }
        Ok(_) => {}
    }
}

/// A port NO listener holds, asked of the OS (`bind` on port `0`, read back
/// with `TcpListener::local_addr`): the OS never hands the same number to two
/// concurrent probes, which is what GitHub issue #11 could not say about
/// probing a fixed base range.
fn free_port() -> i64 {
    match std::net::TcpListener::bind(("127.0.0.1", 0)) {
        Err(reason) => {
            panic!("cannot learn a free port from the OS: {reason}");
        }
        Ok(listener) => match listener.local_addr() {
            Err(reason) => {
                panic!("cannot read back the free port: {reason}");
            }
            Ok(address) => {
                return address.port() as i64;
            }
        },
    }
}

/// The `cli` executable of THIS build (`CARGO_BIN_EXE_cli`, the spawn seam's
/// executable AS DATA — this toolchain has no
/// `std::process::self_exe_path`).
fn cli_executable() -> String {
    return env!("CARGO_BIN_EXE_cli").to_string();
}

/// The `core` daemon executable THIS suite spawns through the client.
///
/// `CARGO_BIN_EXE_core` names the daemon for the tests of a package that owns
/// the `core` BINARY target; the `cli` package has `core` as a library
/// dependency only, so that variable is NOT set for this suite (it is checked
/// first, and honoured if a future toolchain does set it). The documented
/// fallback of D2 applies instead: the `core` sibling of this package's own
/// `cli` executable — exactly the location `cli::args` looks in,
/// `target/debug/core` next to `target/debug/cli`, both built by the same
/// `cargo test` of the workspace.
fn core_executable() -> String {
    match option_env!("CARGO_BIN_EXE_core") {
        Some(held) => {
            return held.to_string();
        }
        None => {}
    }
    let own = PathBuf::from(cli_executable());
    let sibling = match own.parent() {
        None => {
            panic!("the cli executable has no directory: {own:?}");
        }
        Some(dir) => dir.join("core"),
    };
    if !sibling.is_file() {
        panic!(
            "no core daemon next to the cli executable: {sibling:?} — `cargo test` AT THE WORKSPACE ROOT builds both; run it there, or name the daemon with --core-executable"
        );
    }
    return sibling.to_string_lossy().to_string();
}

/// The `testdata/` fixture directory as an ABSOLUTE path: the daemon child
/// reads the import path through its OWN process, so a relative path would
/// resolve against the child's working directory (the pattern of
/// `core/tests/import_lifecycle.rs`).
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
                    "the read-only testdata/ fixture directory was not findable from the cli package directory"
                );
            }
            Some(parent) => {
                dir = parent.to_path_buf();
            }
        }
    }
}

/// What one CLI process run left behind: the exit code and the two streams.
struct Run {
    pub code: i32,
    pub out: String,
    pub err: String,
}

/// Run the CLI as a PROCESS: `words` are the argv AFTER the program name, and
/// the two streams land in FILES of the test's own scratch data directory.
///
/// WHY NOT a piped `output()`: the interface SPAWNS a daemon that OUTLIVES it
/// (`architecture.md:249`), and `transport::SpawnByArgv` hands that child
/// INHERITED stdio — so a PIPE the client writes stays OPEN after the client is
/// gone, and reading it to the END waits for the daemon to leave (measured on
/// this box: a piped `analyze` blocks for the whole idle timeout of the
/// daemon). A FILE the client's own descriptor was created into is no longer
/// held once the CLIENT exits, so `wait()` returns when the client does and the
/// answer is readable at once. That the transport's spawner holds the pipe is a
/// flaw of `SpawnByArgv`, NOT of the client, and it is recorded as a finding
/// for the reviewer (this suite must not paper over it in the client).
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
    let mut child = match Command::new(cli_executable())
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
                "the cli was killed by a signal ({status}): the stderr of the run was [{shown}",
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

/// Read back one of the two files a CLI run wrote to.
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

/// The global flags of one CLI call against the scratch data directory (D2:
/// `--flag=value`, the spelling the whole build uses).
fn global_flags(dir: &PathBuf) -> Vec<String> {
    return [
        format!("--data-dir={dir}", dir = dir.to_string_lossy()),
        format!("--core-executable={at}", at = core_executable()),
    ]
    .to_vec();
}

/// The `shutdown` of the scratch daemon, on EVERY path of every test: this is
/// the ONE way an interface ends a daemon (D9 pins that NOTHING else an
/// interface does removes the lock), and the exit code of a `shutdown` is part
/// of the pin (D3).
fn shutdown_daemon(dir: &PathBuf) -> Vec<String> {
    let mut words = global_flags(dir);
    words.push("shutdown".to_string());
    let out = run_cli(dir, &words);
    if out.code != 0 {
        return [format!(
            "the shutdown of the scratch daemon returned {code}, its stderr was [{shown}]",
            code = out.code,
            shown = out.err
        )]
        .to_vec();
    }
    return Vec::<String>::new();
}

/// The nonce `state/core.lock` carries, exactly as `proto` reads it (the file's
/// existence proves nothing: a SPAWNED daemon writes a FRESH nonce, so the
/// nonce is what proves a REUSE).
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

#[test]
fn t2_usage_exit_of_an_unknown_option() {
    // The command line is not a command at all: exit 2, the usage table on
    // stderr, nothing on stdout, and NO session attempted (D3's 2).
    let dir = scratch("usage-option");
    let out = run_cli(
        &dir,
        &["--nonsense".to_string(), "import".to_string()].to_vec(),
    );
    let mut complaints = Vec::<String>::new();
    if out.code != 2 {
        complaints.push(format!(
            "an unknown option must exit 2, not {code}: stderr [{shown}]",
            code = out.code,
            shown = out.err
        ));
    }
    if !out.err.to_lowercase().contains("usage") {
        complaints.push(format!(
            "the usage table must name what the user can do: {}",
            out.err
        ));
    }
    if out.out.len() != 0 {
        complaints.push(format!(
            "a usage error writes nothing on stdout: {}",
            out.out
        ));
    }
    cleanup(&dir);
    if complaints.len() != 0 {
        panic!("{}", complaints.join("\n"));
    }
}

#[test]
fn t2_usage_exit_of_an_unknown_verb() {
    // D1: the verbs are the protocol command names and nothing else — `quit` is
    // not one of them, and the complaint names what the user wrote.
    let dir = scratch("usage-verb");
    let out = run_cli(&dir, &["quit".to_string()].to_vec());
    let mut complaints = Vec::<String>::new();
    if out.code != 2 {
        complaints.push(format!("an unknown verb must exit 2, not {}", out.code));
    }
    if !out.err.contains("quit") {
        complaints.push(format!(
            "the complaint names the verb the user wrote: {}",
            out.err
        ));
    }
    cleanup(&dir);
    if complaints.len() != 0 {
        panic!("{}", complaints.join("\n"));
    }
}

#[test]
fn t2_spawn_refusal_names_the_configured_address_and_writes_nothing() {
    // The edge case of the brief: a `--core-executable` that is not there. No
    // daemon can be started, so the client exits 1 with the configured address
    // on stderr (`architecture.md:250`: "reported as an error naming the
    // configured address") and NOTHING on stdout — no half-rendered session.
    let dir = scratch("spawn-refused");
    let port = free_port();
    write_data_config(&dir, port);
    let mut words = [
        format!("--data-dir={dir}", dir = dir.to_string_lossy()),
        "--core-executable=/does/not/exist/at/all".to_string(),
    ]
    .to_vec();
    words.push("list-pending".to_string());
    let out = run_cli(&dir, &words);
    let mut complaints = Vec::<String>::new();
    if out.code != 1 {
        complaints.push(format!("a refused spawn must exit 1, not {}", out.code));
    }
    if out.out.len() != 0 {
        complaints.push(format!(
            "a refused spawn prints nothing on stdout: {}",
            out.out
        ));
    }
    if !out.err.contains(format!("127.0.0.1:{port}").as_str()) {
        complaints.push(format!(
            "the failure names the configured address 127.0.0.1:{port}: {}",
            out.err
        ));
    }
    if lock_is_present(&dir) {
        complaints.push(
            "a refused spawn wrote no lock file, and NOTHING may remove one (D9)".to_string(),
        );
    }
    // The daemon never came up, so the `shutdown` at the end has nothing to
    // end — the same client path, and it must not leave a child either.
    let mut ended = shutdown_daemon(&dir);
    complaints.append(&mut ended);
    cleanup(&dir);
    if complaints.len() != 0 {
        panic!("{}", complaints.join("\n"));
    }
}

#[test]
fn t2_error_exit_of_an_unknown_analysis() {
    // A DAEMON is spawned (the first CLI call is what starts it), and the
    // unknown analysis name comes back as an `error` EVENT, not as a crash:
    // exit 1, the rendered error on stdout. The CODE of that error is phase-5
    // territory, so this test pins the shape, never the name of the code.
    let dir = scratch("error-exit");
    let port = free_port();
    write_data_config(&dir, port);
    let mut words = global_flags(&dir);
    words.push("analyze".to_string());
    words.push("no-such-analysis".to_string());
    let out = run_cli(&dir, &words);
    let mut complaints = Vec::<String>::new();
    if out.code != 1 {
        complaints.push(format!(
            "an error event must exit 1, not {code}: stdout [{shown}]",
            code = out.code,
            shown = out.out
        ));
    }
    if !out.out.contains("error [") {
        complaints.push(format!(
            "the error event is rendered as `error [code] text`: {}",
            out.out
        ));
    }
    if !lock_is_present(&dir) {
        complaints.push("the first call spawned the daemon, so its lock file is there".to_string());
    }
    let mut ended = shutdown_daemon(&dir);
    complaints.append(&mut ended);
    if lock_is_present(&dir) {
        complaints
            .push("the shutdown ended the daemon, and the lock file went with it".to_string());
    }
    cleanup(&dir);
    if complaints.len() != 0 {
        panic!("{}", complaints.join("\n"));
    }
}

#[test]
fn t2_import_lifecycle_over_the_cli_and_the_reuse_of_a_running_daemon() {
    // THE acceptance of 6.1, and the reason the lock NONCE is the proof: the
    // second call while a daemon runs reuses it and answers `added=0`, and no
    // second daemon was started.
    let dir = scratch("import-lifecycle");
    let port = free_port();
    write_data_config(&dir, port);
    let mut complaints = import_lifecycle_check(&dir);
    let mut ended = shutdown_daemon(&dir);
    complaints.append(&mut ended);
    if lock_is_present(&dir) {
        complaints.push("the daemon the shutdown ended removed its own lock file".to_string());
    }
    cleanup(&dir);
    if complaints.len() != 0 {
        panic!("{}", complaints.join("\n"));
    }
}

/// The integer a rendered `result` line carries for `key`.
///
/// `cli::render::render_event` writes a result payload as `key=value` pairs
/// joined by `; ` in the order the wire map keeps them (`render.rs`), so the
/// pairs are the `; `-separated segments of the line AFTER the `<cmd>: `
/// header; the value of a key reaches to the next `; ` separator or the end
/// of the line. [`None`] names what this helper does not answer: the key is
/// absent (never a segment that starts with it), or its value is not an
/// integer.
fn rendered_value(line: &str, key: &str) -> Option<i64> {
    let prefix = format!("{key}=");
    for pair in line.split("; ") {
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

/// The whole import scenario, with the complaints COLLECTED so the caller can
/// still end the daemon when a check failed.
fn import_lifecycle_check(dir: &PathBuf) -> Vec<String> {
    let mut complaints = Vec::<String>::new();
    let fixtures = fixture_dir();

    // THE FIRST CALL: no lock, no daemon, so the client SPAWNS one through the
    // `--core-executable` of D2 and imports the fixture directory.
    let mut first = global_flags(dir);
    first.push("import".to_string());
    first.push(fixtures.to_string_lossy().to_string());
    let out = run_cli(dir, &first);
    if out.code != 0 {
        complaints.push(format!(
            "the first import must exit 0, not {}: stderr [{}]",
            out.code, out.err
        ));
    }
    let shown = out.out.to_string();
    // The rendered `result` event of the import, and the counters of these
    // fixtures. `added` is pinned exactly; `annotations` and `linked` are
    // pinned WITH THEIR NUMBERS, as T2's acceptance words it (`added=14`,
    // `annotations>=10`, `linked=1`-shaped render): the mail fixtures
    // annotate AT LEAST ten facts, and GitHub issue #9's January receipt of
    // mail_paypal.mbox is the ONE annotation that links (it fell inside the
    // +-3-day window of the 2024-01-03 REWE row), so `linked` is exactly 1.
    // THIS is the update T2's comment anticipated for task T4, made here
    // together with the core-side pins of `core/tests/import_lifecycle.rs`.
    let import_line = shown.lines().find(|line| line.starts_with("import:"));
    if import_line.is_none() {
        complaints.push(format!("the import result line is missing: {shown}"));
    }
    if !shown.contains("added=14") {
        complaints.push(format!(
            "the three fixture statements add 14 transactions: {shown}"
        ));
    }
    if let Some(line) = import_line {
        match rendered_value(line, "annotations") {
            None => {
                complaints.push(format!(
                    "the import result line names no readable numeric annotation counter: {line:?}"
                ));
            }
            Some(count) => {
                if count < 10 {
                    complaints.push(format!("the mail fixtures annotate at least ten facts, this line says {count}: {line:?}"));
                }
            }
        }
        match rendered_value(line, "linked") {
            None => {
                complaints.push(format!(
                    "the import result line names no readable numeric linking counter: {line:?}"
                ));
            }
            Some(count) => {
                if count != 1 {
                    complaints.push(format!("the issue #9 fixture links exactly one annotation, this line says linked={count}: {line:?}"));
                }
            }
        }
    }
    if !shown.contains("progress import 1/11") {
        complaints.push(format!(
            "the walk of the fixture directory rendered as progress lines: {shown}"
        ));
    }
    if out.err.len() != 0 {
        complaints.push(format!(
            "a successful import writes its events on stdout, never on stderr: [{}]",
            out.err
        ));
    }

    // THE STORE the daemon wrote, read through the store's OWN text-in/text-out
    // reader (never through the client's rendering): the transactions the
    // fixture hands over are the transactions on disk.
    let store = dir.join("transactions.csv");
    let text = match std::fs::read_to_string(&store) {
        Err(reason) => {
            complaints.push(format!(
                "the import left no transactions.csv at {store:?}: {reason}"
            ));
            String::new()
        }
        Ok(held) => held,
    };
    let read = store_transactions::read(&text);
    if read.1.len() != 0 {
        complaints.push(format!(
            "the store the import wrote does not parse: {:?}",
            read.1
        ));
    }
    if read.0.len() != 14 {
        complaints.push(format!(
            "the store holds {} transactions, not the 14 of the fixtures",
            read.0.len()
        ));
    }

    // THE SECOND CALL: the lock nonce BEFORE, and the SAME nonce AFTER — the
    // proof that the client CONNECTED to the running daemon instead of
    // spawning a second one (a spawned daemon writes a FRESH nonce).
    let before = lock_nonce(dir);
    let mut second = global_flags(dir);
    second.push("import".to_string());
    second.push(fixtures.to_string_lossy().to_string());
    let again = run_cli(dir, &second);
    if again.code != 0 {
        complaints.push(format!(
            "the second import must exit 0, not {}: stderr [{}]",
            again.code, again.err
        ));
    }
    if !again.out.contains("added=0") {
        complaints.push(format!(
            "the second import added nothing, the store is idempotent: {}",
            again.out
        ));
    }
    let after = lock_nonce(dir);
    if before != after {
        complaints.push(format!("a second CLI call while a daemon runs REUSES it: the nonce went from [{before}] to [{after}], so a second daemon was started"));
    }
    return complaints;
}

/// The client never hangs: the `shutdown` the protocol answers with NOTHING
/// ends the client's loop with exit 0 (`cli/src/session.rs::Outcome::Ended`),
/// because the CLOSED stream is the signal
/// (`core-protocol.md:231-238`). Pinned by itself: the end of the stream is the
/// one place a wrong reading of the protocol could hang an interface.
#[test]
fn t2_shutdown_verb_ends_the_daemon_with_exit_zero_and_no_hang() {
    let dir = scratch("shutdown-verb");
    let port = free_port();
    write_data_config(&dir, port);
    let complaints = shutdown_daemon(&dir);
    if lock_is_present(&dir) {
        cleanup(&dir);
        panic!("the daemon the client shut down left its lock file behind");
    }
    cleanup(&dir);
    if complaints.len() != 0 {
        panic!("{}", complaints.join("\n"));
    }
}
