// ============================================================================
// Plan item 6.2 — `set-category` THROUGH THE DAEMON (requirement R004).
//
// `core/src/protocol/refine_work.rs` wires the verb: the correction is stored
// as an `overrides.csv` record FIRST, the rule it teaches is appended to
// `rules/90-learned.txt` second, and the command answers its ONE `result`
// whose payload is `affected` — the number of transactions the learned rule
// now covers, seed included, `0` when learning refused. What THIS file pins is
// the same command across a PROCESS boundary: a real daemon child
// (`CARGO_BIN_EXE_phin-core`, the spawn seam's executable AS DATA), a real TCP
// session behind a real handshake, and real store files under a scratch data
// directory. That the chain of decision D5 (`RefineWork → AnalysisWork →
// ImportWork → interpret::WiredNowhere`) is what the DAEMON actually runs —
// both production sites of `core/src/main.rs` — is only checkable here.
//
// WHY the fixture store is COPIED into the scratch data directory:
// `plan.md:20-21` and the fixtures' own `README.md` make `testdata/` READ-ONLY,
// so nothing of a run may land in it — while the daemon's data directory must
// hold a store with transactions AND a `categories.csv` whose tree names the
// category the correction asks for. The two fixture files are therefore copied
// in, and the correction lands in the copy.
//
// Scratch dirs live under the MODULE-PRIVATE parent
// `test-scratch-set-category-lifecycle` (the pattern of `technical/view.rs`
// and `tests/import_lifecycle.rs`: no shared parent, so no test's cleanup can
// delete another module's tree), AND below the PER-PROCESS segment `p<pid>`
// under that parent (GitHub issue #11, the pattern of
// `core/src/technical/fs_atomic.rs`): two concurrent `cargo test --workspace`
// runs share even the module-private parent, so the process id is what no
// other run can name or remove. EVERY wait is BOUNDED — a socket deadline on
// every read, a budgeted `try_wait` poll on every child — and `teardown` runs
// on EVERY path, so no daemon child outlives its test and no scratch dir is
// left behind.
// ============================================================================

use std::io::BufRead;
use std::io::BufReader;
use std::io::Write;
use std::net::TcpStream;
use std::path::PathBuf;

use core::domain::category;
use core::domain::classify::Classification;
use core::domain::classify::Override;
use core::domain::rule::parse_rules;
use core::technical::analyse_categories;
use core::technical::store_sidefiles;
use core::technical::store_transactions;
use core::technical::transport;
use core::technical::transport_cfg;
use core::technical::view;
use proto::codec::Message;
use proto::codec::decode_line;
use proto::codec::encode_frame;
use proto::command::Command;
use proto::event::Event;
use proto::event::event_kind;
use proto::event::reason_name;

/// The event frames of one session, read as far as the session has answered.
/// Every frame is DECODED with `proto` (`decode_line`), never compared as
/// bytes: `serde_json` writes the keys of a line in lexicographic order, so a
/// byte comparison against a doc example would be wrong on both sides.
#[cfg(test)]
struct Session {
    /// The read side, with a deadline set at connect time so no read can wait
    /// forever.
    pub reader: BufReader<TcpStream>,
    /// The write side of the SAME socket (`TcpStream::try_clone`).
    pub writer: TcpStream,
    /// Every event read so far, in order.
    pub events: Vec<Event>,
}

#[cfg(test)]
fn scratch_parent() -> PathBuf {
    return PathBuf::from("test-scratch-set-category-lifecycle");
}

#[cfg(test)]
fn scratch_root() -> PathBuf {
    // The scratch ROOT of one test PROCESS: `test-scratch-set-category
    // -lifecycle/p<process id>` — see the file header for WHY the process
    // segment exists (GitHub issue #11).
    return scratch_parent().join(format!("p{}", std::process::id()));
}

/// The scratch MACHINERY of this module — its OWN copy, like every other
/// module's, so no module's test setup depends on another module's file: a
/// DEAD-PID SWEEP of the scratch parent plus a creation that is ROBUST and,
/// if it cannot be made robust, FAILS LOUD. Both exist because of the flake
/// the cycle-2 review reproduced under genuinely concurrent
/// `cargo test --workspace` runs of GitHub issue #11.

/// How many times [`create_scratch_dir`] tries to build its directory, and
/// how many milliseconds it waits between two attempts. The retry SHAPE is
/// the one `transport_cfg.rs`'s `scratch_dir` proved against the
/// parent-level race of the review of plan item 3.6b; the VERIFICATION of
/// the leaf after every attempt and the fail-loud at the end are what the
/// cycle-2 review of GitHub issue #11 added. FIVE attempts BOUND the loop
/// so a genuine failure cannot spin, and the sleep sits ONLY between two
/// attempts.
#[cfg(test)]
const SCRATCH_CREATE_ATTEMPTS: u64 = 5;

/// Milliseconds [`create_scratch_dir`] waits before it retries.
#[cfg(test)]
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
/// `cargo test` run of this workspace, or this very process's own segment)
/// is never reachable. If `/proc` cannot be read at all, liveness cannot be
/// told and the sweep does NOTHING rather than guess.
#[cfg(test)]
fn sweep_dead_scratch_segments() {
    match std::fs::metadata("/proc") {
        Err(_) => return,
        Ok(_) => {}
    }
    let siblings: Vec<std::path::PathBuf> = match std::fs::read_dir(scratch_parent()) {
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
        // ONLY the whole name `p<digits>` is a candidate: a stray file
        // or the name of an older layout in this parent is left exactly
        // where it is.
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
        // `/proc/<pid>` read again IMMEDIATELY before the removal: only a
        // pid with NO entry ANY MORE counts as dead. The window in
        // which the kernel hands that exact pid NUMBER to a new process
        // between this check and the removal cannot be closed from user
        // space and is inherited by any pid-based sweep on Linux — which
        // is exactly why this sweep is a HYGIENE mechanism (reclaiming
        // crash residue) and NEVER something a test's correctness
        // depends on.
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

/// Create `dir` TOGETHER WITH every missing segment above it, VERIFY the
/// leaf after every attempt, retry BOUNDED, and FAIL LOUD if it never
/// appears — the fix of the reproduced cycle-2 flake of GitHub issue #11. A
/// SIBLING test's cleanup does an EMPTY-CHECK-then-remove of the
/// TRANSIENTLY EMPTY `p<pid>` root (and then of the parent) while this test
/// sits INSIDE `create_dir_all`, so the segment under our feet vanishes
/// mid-call and the child creation dies with ENOENT. The swallowed
/// `Err(_) => {}` of the creation helper turned that into the failure the
/// reviewer saw: the test RAN WITH NO DIRECTORY AT ALL and failed its own
/// read-back. `create_dir_all` RECREATES the missing segments, so ONE MORE
/// ATTEMPT succeeds; at most [`SCRATCH_CREATE_ATTEMPTS`] attempts BOUND the
/// loop, [`SCRATCH_CREATE_SLEEP_MS`] milliseconds separate them, the leaf is
/// CHECKED after every attempt, and a leaf still missing at the end PANICS
/// naming the directory — so no test of this module can run against a
/// scratch directory that is not there.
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
        std::thread::sleep(std::time::Duration::from_millis(SCRATCH_CREATE_SLEEP_MS));
        tries += 1;
    }
    panic!(
        "cannot create the set-category lifecycle test scratch directory after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
        dir.display()
    );
}

#[cfg(test)]
fn scratch(name: String) -> PathBuf {
    let dir = scratch_root().join(name).to_path_buf();
    match std::fs::remove_dir_all(&dir) {
        Err(_) => {}
        Ok(_) => {}
    }
    create_scratch_dir(&dir);
    return dir;
}

#[cfg(test)]
fn cleanup(dir: &PathBuf) {
    match std::fs::remove_dir_all(dir) {
        Err(_) => {}
        Ok(_) => {}
    }
    // The process segment first (a sibling test still running keeps it
    // non-empty and the removal is simply REFUSED) — then the EMPTY parent
    // goes too, best effort.
    match std::fs::remove_dir(scratch_root()) {
        Err(_) => {}
        Ok(_) => {}
    }
    match std::fs::remove_dir(scratch_parent()) {
        Err(_) => {}
        Ok(_) => {}
    }
}

#[cfg(test)]
fn free_port() -> i64 {
    // A port NO listener holds, ASKED OF THE OS (`bind` on the ephemeral
    // port `0`, read back with `TcpListener::local_addr`): the OS never
    // hands the same number to two concurrent probes, which the old
    // fixed-BASE scan (base 42001) could NOT promise — TWO concurrent runs
    // (GitHub issue #11) probed the SAME base and could grab one port
    // between a run's probe and its daemon's bind. The probe listener
    // DROPS here, releasing the port for the caller's daemon to bind (the
    // pattern of `transport.rs` and `cli/tests/cli_lifecycle.rs`).
    // The probe is REPEATED until it names a port that is NOT the
    // documented default: transport_cfg::DEFAULT_PORT (47623) sits INSIDE this host's ephemeral
    // range, which its own `ip_local_port_range` reads as 32768-60999, so an
    // OS-assigned port CAN land on the very port `data-files.md` fixes — an
    // earlier comment here claimed the opposite, and was FALSE. THE SAME
    // EXCLUSION `transport.rs`'s own `free_port` applies (`port !=
    // DEFAULT_PORT`, the retry loop of that module): the probe runs again
    // while it names the default. The probe listener is DROPPED before the
    // next attempt either way, and the loop is BOUNDED — a host that keeps
    // handing out the default port is reported by the caller's own bind, not
    // spun on here.
    let mut tries: i64 = 0;
    let mut last: i64 = 0;
    while tries < 20 {
        match std::net::TcpListener::bind(("127.0.0.1", 0)) {
            Err(_reason) => {
                panic!("cannot learn a free port from the OS: {_reason}");
            }
            Ok(listener) => match listener.local_addr() {
                Err(_reason) => {
                    panic!("cannot read back the free port: {_reason}");
                }
                Ok(address) => {
                    last = address.port() as i64;
                    // The probe listener DROPS here, releasing the port for
                    // the caller's daemon to bind.
                    drop(listener);
                    if last != transport_cfg::DEFAULT_PORT {
                        return last;
                    }
                }
            },
        }
        tries += 1;
    }
    // BOUNDED, as every wait of these tests is: the port of the LAST probe
    // is handed to the caller, whose own bind reports what is wrong.
    return last;
}

#[cfg(test)]
fn executable_path() -> String {
    // `CARGO_BIN_EXE_phin-core`: the executable of the spawn seam AS DATA (this
    // toolchain has no `std::process::self_exe_path`). A MISSING variable is an
    // empty string here, and every caller asserts on the child IT produces.
    match std::env::var("CARGO_BIN_EXE_phin-core") {
        Err(_) => {
            return String::new();
        }
        Ok(held) => {
            return held.to_string();
        }
    }
}

#[cfg(test)]
struct DaemonChild {
    pub child: Option<std::process::Child>,
    pub host: String,
    pub port: i64,
    pub nonce: String,
}

/// Start a REAL daemon child for one scratch data directory: the `phin.toml`
/// points at the host and the FREE port given, the argv is the one
/// [`transport::spawn_arguments`] itself builds (so this file pins that
/// `main.rs`'s `daemon_settings` AGREES on every flag), and the readiness
/// signal is the daemon's OWN `state/core.lock`, polled through the
/// transport's OWN `read_lock`. The poll is BOUNDED: a child that never came up
/// hands back an empty nonce, and every caller asserts on it.
#[cfg(test)]
fn start_daemon(dir: &PathBuf, host: String, port: i64, idle_seconds: i64) -> DaemonChild {
    match std::fs::write(
        &dir.join("phin.toml"),
        format!(
            "core.address = \"{at_host}:{at}\"\n",
            at_host = host.to_string(),
            at = port.to_string()
        ),
    ) {
        Err(_) => {}
        Ok(_) => {}
    }
    let endpoint = transport_cfg::Endpoint {
        host: host.to_string(),
        port: port,
    };
    let args = transport::spawn_arguments(&endpoint, dir, idle_seconds);
    match args {
        None => {
            return DaemonChild {
                child: None,
                host: host.to_string(),
                port: port,
                nonce: String::new(),
            };
        }
        Some(held_args) => {
            match std::process::Command::new(&executable_path())
                .args(&held_args)
                .spawn()
            {
                Err(_) => {
                    return DaemonChild {
                        child: None,
                        host: host.to_string(),
                        port: port,
                        nonce: String::new(),
                    };
                }
                Ok(child) => {
                    let mut tries: i64 = 0;
                    while tries < 160 {
                        match transport_cfg::read_lock(dir) {
                            transport_cfg::LockReading::Read(record) => {
                                return DaemonChild {
                                    child: Some(child),
                                    host: host.to_string(),
                                    port: port,
                                    nonce: record.nonce.to_string(),
                                };
                            }
                            _ => {}
                        }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                        tries += 1;
                    }
                    return DaemonChild {
                        child: Some(child),
                        host: host.to_string(),
                        port: port,
                        nonce: String::new(),
                    };
                }
            }
        }
    }
}

/// A BOUNDED wait for a daemon child to exit on its own (no test may HANG):
/// `Child::try_wait` polled with a wall-clock budget.
#[cfg(test)]
fn daemon_exited(child: &mut std::process::Child) -> bool {
    let mut tries: i64 = 0;
    while tries < 100 {
        match child.try_wait() {
            Err(_) => {
                return false;
            }
            Ok(None) => {
                std::thread::sleep(std::time::Duration::from_millis(100));
                tries += 1;
            }
            Ok(Some(_status)) => {
                return true;
            }
        }
    }
    return false;
}

/// The ONE teardown every test runs on every path: the child is gone (exited
/// politely after a `shutdown`, or KILLED as the failure path), the wait for it
/// stayed bounded, `state/core.lock` is gone when the scenario asked for the
/// documented exit, and the scratch dir is removed. `complaint` is the
/// scenario's own failure text, or `None` when the scenario had none — the
/// teardown never LOSES it, which is what makes a failing assertion still
/// clean up.
#[cfg(test)]
fn teardown(
    daemon: &mut DaemonChild,
    dir: &PathBuf,
    complaint: Option<String>,
    lock_expected_gone: bool,
) -> Option<String> {
    let mut kept = complaint;
    match &mut daemon.child {
        None => match &kept {
            None => {
                kept = Some(
                    "the daemon child never started (no lock file within the bounded poll)"
                        .to_string(),
                );
            }
            Some(_) => {}
        },
        Some(child) => {
            if !daemon_exited(child) {
                // The child is STILL alive: kill it for the other tests' sake
                // and report the non-exit.
                match child.kill() {
                    Err(_) => {}
                    Ok(_) => {}
                }
                match child.wait() {
                    Err(_) => {}
                    Ok(_) => {}
                }
                match &kept {
                    None => {
                        kept = Some(
                            "the daemon child was still running at the end of the test".to_string(),
                        );
                    }
                    Some(_) => {}
                }
            }
        }
    }
    if lock_expected_gone {
        match transport_cfg::read_lock(dir) {
            transport_cfg::LockReading::Absent => {}
            _ => match &kept {
                None => {
                    kept = Some("the daemon left state/core.lock behind".to_string());
                }
                Some(_) => {}
            },
        }
    }
    cleanup(dir);
    return kept;
}

/// The `testdata/` directory as an ABSOLUTE path. The walk up the current
/// directory matches the pattern of the store tests, which look for `testdata`
/// next to the package root.
#[cfg(test)]
fn fixture_dir() -> PathBuf {
    let start = match std::env::current_dir() {
        Err(_) => {
            return PathBuf::new();
        }
        Ok(held) => held,
    };
    let mut dir = start.to_path_buf();
    loop {
        let candidate = dir.join("testdata");
        if candidate.is_dir() {
            match std::fs::canonicalize(&candidate) {
                Err(_) => {
                    return candidate;
                }
                Ok(held) => {
                    return held;
                }
            }
        }
        match dir.parent() {
            None => {
                return PathBuf::new();
            }
            Some(parent) => {
                dir = parent.to_path_buf();
            }
        }
    }
}

/// Copy the two store files the scenario needs into the daemon's data
/// directory: `transactions.csv` and `categories.csv` of the READ-ONLY
/// `testdata/` fixtures. `false` when either copy failed, which every caller
/// asserts on.
#[cfg(test)]
fn copy_store(fixtures: &PathBuf, dir: &PathBuf) -> bool {
    for name in ["transactions.csv", "categories.csv"].iter() {
        let held = match std::fs::read(&fixtures.join(name)) {
            Err(_) => {
                return false;
            }
            Ok(held) => held,
        };
        match std::fs::write(&dir.join(name), &held) {
            Err(_) => {
                return false;
            }
            Ok(_) => {}
        }
    }
    return true;
}

/// The whole text of `path`, empty when the file is not there (an unwritten
/// store file is an empty store, the rule `technical::view` applies too).
#[cfg(test)]
fn read_text(path: &PathBuf) -> String {
    match std::fs::read_to_string(path) {
        Err(_) => {
            return String::new();
        }
        Ok(held) => {
            return held;
        }
    }
}

/// Whether `path` exists at all.
#[cfg(test)]
fn exists(path: &PathBuf) -> bool {
    match std::fs::metadata(path) {
        Err(_) => {
            return false;
        }
        Ok(_) => {
            return true;
        }
    }
}

#[cfg(test)]
fn frame_of(command: Command) -> String {
    match encode_frame(&Message::Inbound(command)) {
        Err(_) => {
            return String::new();
        }
        Ok(held) => {
            return held;
        }
    }
}

#[cfg(test)]
fn shutdown_command() -> String {
    return frame_of(Command::Shutdown);
}

#[cfg(test)]
fn connect_session(host: &String, port: i64) -> Option<Session> {
    let parsed = match format!("{host}:{port}").parse::<std::net::SocketAddr>() {
        Err(_) => {
            return None;
        }
        Ok(held) => held,
    };
    let connected = match TcpStream::connect(parsed) {
        Err(_) => {
            return None;
        }
        Ok(held) => held,
    };
    // NO read of this session may block forever: the deadline is what keeps
    // every wait of every test bounded.
    match connected.set_read_timeout(Some(std::time::Duration::from_secs(25))) {
        Err(_) => {}
        Ok(_) => {}
    }
    let for_reader = match connected.try_clone() {
        Err(_) => {
            return None;
        }
        Ok(held) => held,
    };
    let writer = match connected.try_clone() {
        Err(_) => {
            return None;
        }
        Ok(held) => held,
    };
    return Some(Session {
        reader: BufReader::new(for_reader),
        writer: writer,
        events: Vec::<Event>::new(),
    });
}

/// Connect a session and HANDSHAKE it with the daemon's own lock nonce.
#[cfg(test)]
fn handshaked_session(host: &String, port: i64, nonce: &String) -> Option<Session> {
    let mut session = match connect_session(host, port) {
        None => {
            return None;
        }
        Some(held) => held,
    };
    if !write_frame(
        &mut session.writer,
        &frame_of(Command::Version(nonce.to_string())),
    ) {
        return None;
    }
    let answer = match read_line(&mut session.reader) {
        None => {
            return None;
        }
        Some(held) => held,
    };
    match decode_line(&answer) {
        Ok(Message::Outbound(Event::Hello(echoed, _, _, _))) => {
            if echoed != *nonce {
                return None;
            }
        }
        _ => {
            return None;
        }
    }
    return Some(session);
}

#[cfg(test)]
fn write_frame(writer: &mut TcpStream, frame: &String) -> bool {
    if frame.len() == 0 {
        return false;
    }
    match writer.write_all(frame.as_bytes()) {
        Err(_) => {
            return false;
        }
        Ok(_) => {}
    }
    match writer.flush() {
        Err(_) => {
            return false;
        }
        Ok(_) => {
            return true;
        }
    }
}

#[cfg(test)]
fn read_line(reader: &mut BufReader<TcpStream>) -> Option<String> {
    let mut line = String::new();
    match reader.read_line(&mut line) {
        Err(_) => {
            return None;
        }
        Ok(0) => {
            return None;
        }
        Ok(_) => {}
    }
    let cut = match line.strip_suffix('\n') {
        None => line.as_str(),
        Some(short) => short,
    };
    return Some(cut.to_string());
}

/// Read events into the session until the ONE terminal event of a command
/// (`result`/`error`/`cancelled`) lands.
#[cfg(test)]
fn read_until_terminal(session: &mut Session) -> bool {
    loop {
        let line = match read_line(&mut session.reader) {
            None => {
                return false;
            }
            Some(held) => held,
        };
        match decode_line(&line) {
            Ok(Message::Outbound(event)) => {
                let name = event_kind(&event);
                session.events.push(event);
                if name == "result" || name == "error" || name == "cancelled" {
                    return true;
                }
            }
            _ => {
                return false;
            }
        }
    }
}

/// The `event` names of a session, in order.
#[cfg(test)]
fn kinds_of(events: &Vec<Event>) -> Vec<String> {
    let mut names = Vec::<String>::new();
    for index in 0..events.len() {
        names.push(event_kind(&events[index]).to_string());
    }
    return names;
}

/// The payload counter of a session's `result` event, `-1` when no result
/// carries that key (a missing key is a failure to find, never a zero).
#[cfg(test)]
fn counter_of(events: &Vec<Event>, key: &str) -> i64 {
    for event in events.iter() {
        match event {
            Event::Result(_, payload) => match payload.get(key) {
                None => {}
                Some(held) => match held.as_i64() {
                    None => {}
                    Some(number) => {
                        return number;
                    }
                },
            },
            _ => {}
        }
    }
    return -1;
}

/// The `code` of the FIRST `error` event of a session, empty when it wrote
/// none.
#[cfg(test)]
fn error_code_of(events: &Vec<Event>) -> String {
    for event in events.iter() {
        match event {
            Event::Error(_, reason, _) => {
                return reason_name(reason).to_string();
            }
            _ => {}
        }
    }
    return String::new();
}

/// The `cmd` field of the LAST terminal event of a session, empty when it
/// names none.
#[cfg(test)]
fn terminal_cmd(events: &Vec<Event>) -> String {
    for index in (0..events.len()).rev() {
        match &events[index] {
            Event::Result(name, _) => {
                return name.to_string();
            }
            Event::Error(name, _, _) => {
                return match name {
                    None => String::new(),
                    Some(held) => held.to_string(),
                };
            }
            Event::Cancelled(name) => {
                return match name {
                    None => String::new(),
                    Some(held) => held.to_string(),
                };
            }
            _ => {}
        }
    }
    return String::new();
}

/// The ids of the store's transactions, in `transactions.csv` order.
#[cfg(test)]
fn stored_ids(dir: &PathBuf) -> Vec<String> {
    let (rows, _) = store_transactions::read(&read_text(&dir.join("transactions.csv")));
    let mut ids = Vec::<String>::new();
    for row in rows.iter() {
        ids.push(row.id.to_string());
    }
    return ids;
}

/// The FIRST id of the copied store, empty when the copy names none (every
/// caller asserts on it).
#[cfg(test)]
fn first_stored_id(dir: &PathBuf) -> String {
    let ids = stored_ids(dir);
    match ids.first() {
        None => {
            return String::new();
        }
        Some(held) => {
            return held.to_string();
        }
    }
}

/// A category path taken from the COPIED `categories.csv`, derived through the
/// store's own readers: the tree `analyse_categories::category_tree_at` builds
/// from the file, its first root and that root's first child. `""` when the
/// tree holds no child at all (every caller asserts on it), and the path IS
/// what `category::is_valid` accepts — so the scenario asks for a category the
/// fixture really defines, never for a hardcoded string that drifts the moment
/// a fixture is regenerated.
#[cfg(test)]
fn first_valid_category(dir: &PathBuf) -> String {
    let (tree, _) = analyse_categories::category_tree_at(dir);
    let roots = category::roots(&tree);
    for root in roots.iter() {
        for child in category::children(&tree, root).iter() {
            let path = format!("{root}:{child}");
            if category::is_valid(&tree, &path) {
                return path;
            }
        }
    }
    return String::new();
}

/// The category `read_view` derives for one id, `""` when no entry carries a
/// category (or no entry names the id at all).
#[cfg(test)]
fn category_in_view(dir: &PathBuf, id: &str) -> String {
    let read = view::read_view(dir);
    for entry in read.entries.iter() {
        if entry.transaction.id == id {
            match &entry.category {
                Classification::Category(path) => {
                    return path.to_string();
                }
                Classification::Unknown => {
                    return String::new();
                }
            }
        }
    }
    return String::new();
}

// ----------------------------------------------------------------------------
// The scenario, one function so that the teardown below runs what it must
// whether the scenario passed or failed.
// ----------------------------------------------------------------------------

/// The R004 round trip THROUGH THE DAEMON: the correction answers exactly one
/// `result` with `affected >= 1`, the override row and the learned rule land on
/// disk, the rule parses, and the merge-on-read view shows the new category for
/// the seed.
#[cfg(test)]
fn scenario_correction_round_trip(dir: &PathBuf, daemon: &mut DaemonChild) -> Option<String> {
    let fixtures = fixture_dir();
    if fixtures.to_string_lossy().len() == 0 {
        return Some("the read-only testdata/ fixture directory was not findable".to_string());
    }
    if !copy_store(&fixtures, dir) {
        return Some("the fixture store could not be copied into the data directory".to_string());
    }
    let host = daemon.host.to_string();
    let port = daemon.port;
    let nonce = daemon.nonce.to_string();
    if nonce.len() != 16 {
        return Some("the daemon child never wrote its lock file".to_string());
    }
    let id = first_stored_id(dir);
    if id.len() == 0 {
        return Some("the copied transactions.csv names no transaction at all".to_string());
    }
    let category = first_valid_category(dir);
    if category.len() == 0 {
        return Some("the copied categories.csv defines no child category at all".to_string());
    }
    let mut session = match handshaked_session(&host, port, &nonce) {
        None => {
            return Some(
                "the handshake of the session did not answer with the nonce echoed".to_string(),
            );
        }
        Some(held) => held,
    };
    // (1) the correction over the wire.
    let line = frame_of(Command::SetCategory(
        id.to_string(),
        category.to_string(),
        "user".to_string(),
    ));
    if !write_frame(&mut session.writer, &line) {
        return Some("the set-category line could not be written".to_string());
    }
    if !read_until_terminal(&mut session) {
        return Some(format!(
            "the set-category never reached its terminal event, having read {:?}",
            kinds_of(&session.events)
        ));
    }
    let events = &session.events;
    // EXACTLY one terminal event, and it is the `result` of `set-category`.
    let names = kinds_of(events);
    if names
        .iter()
        .filter(|name| *name == "result" || *name == "error" || *name == "cancelled")
        .count()
        != 1
    {
        return Some(format!(
            "the session wrote more than one terminal event: {names:?}"
        ));
    }
    if names.last() != Some(&"result".to_string()) {
        return Some(format!(
            "the correction did not end with a result: {names:?} (code [{}])",
            error_code_of(events)
        ));
    }
    if terminal_cmd(events) != "set-category".to_string() {
        return Some(format!(
            "the terminal event of the correction did not name set-category: {names:?}"
        ));
    }
    if error_code_of(events).len() != 0 {
        return Some(format!(
            "the correction wrote an error event with code [{}] next to its result",
            error_code_of(events)
        ));
    }
    // `affected` = the transactions the LEARNED rule now covers, seed
    // included. The first fixture row shares its description with three more
    // rows of testdata/transactions.csv, so the rule covers at least the seed
    // itself; a `0` here means the rule was NOT learned, i.e. R004 failed.
    let affected = counter_of(events, "affected");
    if affected < 1 {
        return Some(format!(
            "the result of the correction reported affected {affected}, below 1"
        ));
    }

    // (2) the store side: the override, appended and readable through the
    // store's OWN reader, with the pinned triple.
    let (rows, orphans, errors) =
        store_sidefiles::read_overrides(&read_text(&dir.join("overrides.csv")), &stored_ids(dir));
    if errors.len() != 0 {
        return Some(format!("overrides.csv does not read clean: {errors:?}"));
    }
    if orphans.len() != 0 {
        return Some(format!(
            "overrides.csv holds an orphan override naming no stored id: {orphans:?}"
        ));
    }
    if rows.len() != 1 {
        return Some(format!(
            "overrides.csv holds {} rows, expected exactly 1",
            rows.len()
        ));
    }
    let expected = Override {
        id: id.to_string(),
        category: category.to_string(),
        reason: "user".to_string(),
    };
    if rows[rows.len() - 1] != expected {
        return Some(format!(
            "the LAST override row is {:?}, not {expected:?}",
            rows[rows.len() - 1]
        ));
    }

    // (3) the learned rule: the ONE file the core appends to, read back
    // through the rule parser of plan item 1.5.
    let learned_path = dir.join("rules").join("90-learned.txt");
    if !exists(&learned_path) {
        return Some("rules/90-learned.txt was not written by the correction".to_string());
    }
    let learned = match parse_rules(&read_text(&learned_path)) {
        Err(why) => {
            return Some(format!("rules/90-learned.txt does not parse: {why:?}"));
        }
        Ok(held) => held,
    };
    if learned.len() != 1 {
        return Some(format!(
            "rules/90-learned.txt holds {} rules, expected exactly 1",
            learned.len()
        ));
    }
    if learned[0].category != category {
        return Some(format!(
            "the learned rule categorizes [{}], not the correction's [{category}]",
            learned[0].category
        ));
    }

    // (4) R004's second half and `architecture.md`, "Classification is Derived,
    // never Stored": nothing stores a category, so the read view DERIVES the
    // new category from the override and the rule it just learned.
    let seen = category_in_view(dir, &id);
    if seen != category {
        return Some(format!(
            "the read view classifies {id} as [{seen}], expected [{category}]"
        ));
    }
    // The rule reaches BEYOND the seed: every transaction the learned pattern
    // covers now reads with the same category (the `affected` counter the
    // command reported is exactly that number of transactions).
    let mut covered = 0;
    let read = view::read_view(dir);
    for entry in read.entries.iter() {
        match &entry.category {
            Classification::Category(path) => {
                if *path == category {
                    covered += 1;
                }
            }
            Classification::Unknown => {}
        }
    }
    if covered < affected {
        return Some(format!(
            "the read view classifies {covered} transactions as [{category}], below the reported affected {affected}"
        ));
    }

    // The documented end of a session: `shutdown`, and the lock goes with it.
    if !write_frame(&mut session.writer, &shutdown_command()) {
        return Some("the shutdown line could not be written".to_string());
    }
    return None;
}

// ----------------------------------------------------------------------------
// The test: scenario, then the teardown that runs on EVERY path.
// ----------------------------------------------------------------------------

#[test]
fn a_correction_through_the_daemon_stores_an_override_and_teaches_a_rule() {
    // Plan item 6.2 through the real daemon of `main.rs`: the chain actually
    // running there (decision D5) owns `set-category` now, so the R004
    // round trip is no longer refused with the `io` code of
    // `interpret::WiredNowhere` — and the store side of the round trip
    // (overrides.csv, rules/90-learned.txt, the merge-on-read view) holds.
    let dir = scratch(
        "a_correction_through_the_daemon_stores_an_override_and_teaches_a_rule".to_string(),
    );
    let port = free_port();
    let mut daemon = start_daemon(&dir, "127.0.0.1".to_string(), port, 30);
    let complaint = scenario_correction_round_trip(&dir, &mut daemon);
    match teardown(&mut daemon, &dir, complaint, true) {
        None => {}
        Some(why) => {
            println!("{why}");
            assert!(false);
        }
    }
}
