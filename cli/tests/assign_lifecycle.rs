// ============================================================================
// Plan item T8 — THE `assign-categories` PROMPT AGAINST A REAL DAEMON.
//
// What THIS file pins is the D20 prompt seen as a PROCESS: the `cli`
// executable runs the special-cased `assign-categories` verb (NO wire frame
// for it — issue #16), the session SPAWNS the daemon through the documented
// start-up of `architecture.md`, the two listing commands OPEN the prompt,
// and the scripted stdin answers the entries ONE LINE PER ENTRY. The pinned
// outcome is on the store, read through the store's own readers: the skipped
// entry is untouched, the picked entry carries the EXISTING category it
// picked by number, the new entry carries the invented category — and the
// `add-category` BEFORE `set-category` order shows in `categories.csv`,
// whose appended row no listing rewrote.
//
// ONE note on the brief's words: its "scratch store with 2 imported
// transactions" and its THREE named transactions (one untouched, one over-
// ridden to an existing seeded category, one to the new one) under an
// `assigned 2` summary do not line up; the ASSERTIONS are what this scenario
// pins, and they need THREE unclassified rows — the scripted stdin answers
// exactly THREE entries (`s`, `1`, `n groceries`) and the trailing `q` ends
// the loop. The store is SEEDED, not imported: the three rows are written
// into `transactions.csv` with UNIQUE descriptions on purpose — `set-
// category` learns a rule only from descriptions it can GENERALIZE (the
// `UniqueDescription` refusal of `domain::learn`), so unique descriptions
// keep the ONLY effect of the prompt on the store the three overrides, which
// is exactly what the assertions then read back.
//
// WHY `categories.csv` IS NOT COPIED: the daemon seeds the starter tree at
// startup when the file is ABSENT (T2's seeding, `analyse_categories::
// STARTER_CATEGORIES`), and `list-categories` answers the FILE — so the
// numbered list the prompt prints is the starter tree, its FIRST row (`income`)
// is what the answer `1` picks, and the appended `;groceries` row sits under
// the seeded bytes, which the test checks.
//
// Scratch dirs live below the MODULE-PRIVATE parent
// `test-scratch-cli-assign-lifecycle` and the PER-PROCESS segment `p<pid>`
// (GitHub issue #11, the pattern of `cli/tests/cli_lifecycle.rs` and
// `core/src/technical/fs_atomic.rs`), and EVERY wait is bounded: the client's
// own protocol ends the session, `shutdown_daemon` runs on EVERY path, and no
// daemon child outlives this test.
// ============================================================================

use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use core::domain::classify::Classification;
use core::technical::transport_cfg;
use core::technical::view;

/// The MODULE-PRIVATE scratch parent of this suite, below the package
/// directory; every test owns a directory named for itself, and the PROCESS
/// segment below it keeps two concurrent runs of the same suite apart (GitHub
/// issue #11).
const SCRATCH_PARENT: &str = "test-scratch-cli-assign-lifecycle";

/// The scratch root of THIS test process: `test-scratch-cli-assign-lifecycle/p<pid>`.
fn scratch_root() -> PathBuf {
    return PathBuf::from(SCRATCH_PARENT).join(format!("p{}", std::process::id()));
}

/// The scratch MACHINERY of this module — its OWN copy, like every other
/// module's, so no module's test setup depends on another module's file: a
/// DEAD-PID SWEEP of the scratch parent plus a creation that is ROBUST and,
/// if it cannot be made robust, FAILS LOUD. Both exist because of the flake
/// the cycle-2 review reproduced under genuinely concurrent `cargo test`
/// runs of GitHub issue #11.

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
/// never reachable. If `/proc` cannot be read at all, liveness cannot be
/// told and the sweep does NOTHING rather than guess.
fn sweep_dead_scratch_segments() {
    match std::fs::metadata("/proc") {
        Err(_) => return,
        Ok(_) => {}
    }
    let siblings: Vec<std::path::PathBuf> = match std::fs::read_dir(PathBuf::from(SCRATCH_PARENT)) {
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
/// after every attempt, retry BOUNDED, and FAIL LOUD if it never appears —
/// the fix of the reproduced cycle-2 flake of GitHub issue #11. A SIBLING
/// test's cleanup does an EMPTY-CHECK-then-remove of the TRANSIENTLY EMPTY
/// `p<pid>` root (and then of the parent) while this test sits INSIDE
/// `create_dir_all`, so the segment under our feet vanishes mid-call and the
/// child creation dies with ENOENT. The swallowed `Err(_) => {}` of the
/// creation helper turned that into the failure the reviewer saw: the test
/// RAN WITH NO DIRECTORY AT ALL and failed its own read-back.
/// `create_dir_all` RECREATES the missing segments, so ONE MORE ATTEMPT
/// succeeds; at most [`SCRATCH_CREATE_ATTEMPTS`] attempts BOUND the loop,
/// [`SCRATCH_CREATE_SLEEP_MS`] milliseconds separate them, the leaf is
/// CHECKED after every attempt, and a leaf still missing at the end PANICS
/// naming the directory — so no test of this module can run against a scratch
/// directory that is not there.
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
        "cannot create the scratch directory of a cli assign-lifecycle test after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
        dir.display()
    );
}

/// A scratch data directory below this process's root, removed first if a
/// failed run left it behind, and ABSOLUTE because the daemon child reads the
/// `--data-dir` through its OWN process.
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

/// Remove a scratch data directory, then this process's segment and the
/// parent once the last test of this suite is done (best effort: a sibling
/// test still running keeps the directory non-empty, so the removal is
/// simply refused).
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
/// binds, and the SHORT idle timeout (the backstop of a FAILED test, not the
/// documented 15 minutes of a real data directory).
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
/// with `TcpListener::local_addr`), the probe REPEATED while it names
/// `transport_cfg::DEFAULT_PORT` and BOUNDED — the pattern of
/// `cli/tests/cli_lifecycle.rs` and the core lifecycle suites.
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

/// The `phin-cli` executable of THIS build (the spawn seam's executable AS
/// DATA — this toolchain has no `std::process::self_exe_path`).
fn cli_executable() -> String {
    return env!("CARGO_BIN_EXE_phin-cli").to_string();
}

/// The `core` daemon executable THIS suite reaches through the client. The
/// documented fallback of D2: the `phin-core` sibling of this package's own
/// `phin-cli`, built by the same `cargo test` of the workspace (the pattern
/// of `cli/tests/cli_lifecycle.rs`).
fn core_executable() -> String {
    match option_env!("CARGO_BIN_EXE_phin-core") {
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
        Some(dir) => dir.join("phin-core"),
    };
    if !sibling.is_file() {
        panic!(
            "no core daemon next to the phin-cli executable: {sibling:?} — `cargo test` AT THE WORKSPACE ROOT builds both; run it there, or name the daemon with --core-executable"
        );
    }
    return sibling.to_string_lossy().to_string();
}

/// What one CLI process run left behind: the exit code and the two streams.
struct Run {
    pub code: i32,
    pub out: String,
    pub err: String,
}

/// Run the CLI as a PROCESS with a scripted stdin: `words` are the argv
/// AFTER the program name, `answers` is a FILE holding the prompt's answer
/// lines, one per entry, and the two streams land in FILES of the test's own
/// scratch data directory (the reason is `run_cli` in
/// `cli/tests/cli_lifecycle.rs`: the SPAWNED daemon outlives the client, and
/// the streams of the spawn are NULLED, so the daemon never reads the
/// answers and never holds the answer file open either).
fn run_cli_with_stdin(dir: &PathBuf, words: &Vec<String>, answers: &PathBuf) -> Run {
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
    let answer_file = match std::fs::File::open(answers) {
        Err(reason) => {
            panic!("the scripted prompt answers are not readable at {answers:?}: {reason}");
        }
        Ok(held) => held,
    };
    let mut child = match Command::new(cli_executable())
        .args(words)
        .stdin(Stdio::from(answer_file))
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

/// The `shutdown` of the scratch daemon, on EVERY path of every test (D9;
/// the pattern of `cli/tests/cli_lifecycle.rs`).
fn shutdown_daemon(dir: &PathBuf) -> Vec<String> {
    let mut words = global_flags(dir);
    words.push("shutdown".to_string());
    // The shutdown needs NO stdin of its own: keep it a CLOSED null, never a
    // left-over answer file.
    let out = run_cli_no_stdin(dir, &words);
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

/// The plain `run_cli` of `cli/tests/cli_lifecycle.rs`: stdin NULLED (no
/// prompt reads anything), the two streams in FILES.
fn run_cli_no_stdin(dir: &PathBuf, words: &Vec<String>) -> Run {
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
    return Run {
        code: match status.code() {
            None => {
                panic!("the cli was killed by a signal ({status})");
            }
            Some(held) => held,
        },
        out: read_of(&out_path),
        err: read_of(&err_path),
    };
}

/// The SEEDED store of the scenario: three unclassified rows, unique
/// descriptions (never a generalizable description run — see the file header
/// for WHY that keeps the assertions exact), distinct dates so the listing's
/// pinned order (`date`, then `id`) is the answer order.
fn seed_store(dir: &PathBuf) {
    let text = "seedtx0001;2024-04-01;-100;EUR;anchor desk one;First Store;seed.csv\nseedtx0002;2024-04-02;-250;EUR;bridge galley two;Second Store;seed.csv\nseedtx0003;2024-04-03;-700;EUR;cedar works three;Third Store;seed.csv\n";
    match std::fs::write(&dir.join("transactions.csv"), text.as_bytes()) {
        Err(reason) => {
            panic!("cannot write the scratch transactions.csv: {reason}");
        }
        Ok(_) => {}
    }
}

/// The category `read_view` derives for one id, `"unknown"` when the view
/// leaves the entry unplaced.
fn category_in_view(dir: &PathBuf, id: &str) -> String {
    let read = view::read_view(dir);
    for entry in read.entries.iter() {
        if entry.transaction.id != id {
            continue;
        }
        match &entry.category {
            Classification::Category(path) => {
                return path.to_string();
            }
            Classification::Unknown => {
                return "unknown".to_string();
            }
        }
    }
    return "no such entry".to_string();
}

#[test]
fn t8_assign_categories_prompt_over_the_daemon_skips_picks_and_adds() {
    // The pinned acceptance of T8: THREE scripted entries — `s` (skip), `1`
    // (the FIRST category of the seeded starter tree, `income`), `n
    // groceries` (add-category BEFORE set-category) — then the loop ends; the
    // `q` line is never even read, because nothing is left. The store reads
    // back: the skipped row untouched, the picked row `income`, the new row
    // `groceries`, and `categories.csv` carries the appended `;groceries`
    // row UNDER the seeded starter bytes.
    let dir = scratch("assign-prompt");
    let port = free_port();
    write_data_config(&dir, port);
    seed_store(&dir);
    let answers = dir.join("prompt-answers.txt");
    match std::fs::write(&answers, "s\n1\nn groceries\nq\n".as_bytes()) {
        Err(reason) => {
            panic!("cannot write the scripted prompt answers: {reason}");
        }
        Ok(_) => {}
    }
    let mut words = global_flags(&dir);
    words.push("assign-categories".to_string());
    let out = run_cli_with_stdin(&dir, &words, &answers);

    let mut complaints = Vec::<String>::new();
    if out.code != 0 {
        complaints.push(format!(
            "the prompt run must exit 0, not {code}: stdout [{shown}] stderr [{errors}]",
            code = out.code,
            shown = out.out,
            errors = out.err
        ));
    }
    if !out.out.contains("assigned 2") {
        complaints.push(format!(
            "the final summary line names `assigned 2`: {}",
            out.out
        ));
    }
    // The skipped, the picked and the new entry, as the pinned store reads:
    // entry 1 untouched, entry 2 an EXISTING seeded category, entry 3 the
    // invented one.
    if category_in_view(&dir, "seedtx0001") != "unknown" {
        complaints.push(format!(
            "the skipped entry stays unclassified: {:?}",
            category_in_view(&dir, "seedtx0001")
        ));
    }
    if category_in_view(&dir, "seedtx0002") != "income" {
        complaints.push(format!(
            "the entry answered `1` carries the FIRST seeded category `income`: {:?}",
            category_in_view(&dir, "seedtx0002")
        ));
    }
    if category_in_view(&dir, "seedtx0003") != "groceries" {
        complaints.push(format!(
            "the entry answered `n groceries` carries the new category `groceries`: {:?}",
            category_in_view(&dir, "seedtx0003")
        ));
    }
    // The `add-category` HALF of the order rule: the appended row sits in the
    // file the `add-category` wrote (the parent is EMPTY, hence the row is
    // the empty-name `;groceries`), and the seeded starter bytes stayed.
    let categories = read_of(&dir.join("categories.csv"));
    if !categories.contains(";groceries") {
        complaints.push(format!(
            "categories.csv holds the appended `;groceries` row: {categories}"
        ));
    }
    if !categories.contains("income") {
        complaints.push(format!(
            "categories.csv still holds the seeded starter tree: {categories}"
        ));
    }
    // The listing opened the prompt and the answers reached the entries: the
    // three rows appear (by id) in the rendered prompt, and the daemon
    // answered the add and the overrides under the summary.
    for id in ["seedtx0001", "seedtx0002", "seedtx0003"] {
        if !out.out.contains(id) {
            complaints.push(format!("the prompt shows the entry {id}: {}", out.out));
        }
    }
    if out.err.len() != 0 {
        complaints.push(format!(
            "a prompt run writes the prompt on stdout, never on stderr: [{}]",
            out.err
        ));
    }

    let mut ended = shutdown_daemon(&dir);
    complaints.append(&mut ended);
    cleanup(&dir);
    if complaints.len() != 0 {
        panic!("{}", complaints.join("\n"));
    }
}
