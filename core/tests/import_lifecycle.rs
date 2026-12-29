// ============================================================================
// Plan item 4.8 — the `import` command THROUGH THE DAEMON.
//
// `core/src/protocol/import_work.rs` wires the verb: the phase drives its own
// event stream (`progress`/`log`/`result`), the built-in importers plus the
// plugins of `phin.toml` run through `technical::importer_host`, the store
// append is idempotent by occurrence id (decision 24), and the mbox markers
// decide the skip (`state::decide`). What THIS file pins is the same command
// across a PROCESS boundary: a real daemon child (`CARGO_BIN_EXE_phin-core`, the
// spawn seam's executable AS DATA), a real TCP session behind a real
// handshake, and real store files under a scratch data directory.
//
// WHY the fixture directory is the import SOURCE and the scratch dir is the
// data directory: user decision G2 lets `import` take a DIRECTORY, which the
// plan's own T9 test name ("import on the `testdata/` directory") needs; and
// `plan.md:20-21` plus the fixtures' own `README.md` make `testdata/`
// READ-ONLY, so nothing of a run may land in it. The store therefore lands in
// the scratch data dir the daemon was started with (`--data-dir=`, the flag
// `transport::daemon_settings` parses), and the fixture directory is ONLY read.
//
// WHAT THE CANCEL TEST PINS (`cancel_leaves_files_valid`), stated honestly:
// amendment A6 — the daemon reads one line, runs the WHOLE command, then reads
// the next (`transport.rs`, "whole-command-by-whole-command"), so no `cancel`
// line can reach a command that is still running; `interpret::cancel_last`
// answers a `cancel` line with the `cancelled` event of the command the
// connection MOST RECENTLY sent. The OBSERVABLE assertions are therefore: the
// import ran to its ONE `result`; the files it left parse (zero `ReadError`,
// zero `MarkerWarning`); and the following `cancel` line answers `cancelled`
// naming `import` WITHOUT a further write. The per-file branch of the loop
// (finish the current file, nothing half written) is pinned at the UNIT level
// in `import_work.rs`, which is the only place it is reachable at all.
//
// Scratch dirs live under the MODULE-PRIVATE parent
// `test-scratch-import-lifecycle` (the pattern of `technical/view.rs`: no
// shared parent, so no test's cleanup can delete another module's tree), AND
// below the PER-PROCESS segment `p<pid>` under that parent (GitHub issue #11,
// the pattern of `core/src/technical/fs_atomic.rs`): two concurrent
// `cargo test --workspace` runs share even the module-private parent, so the
// process id is what no other run can name or remove. EVERY
// wait is BOUNDED — a socket deadline on every read, a budgeted `try_wait`
// poll on every child — and `teardown` runs on EVERY path, so no daemon child
// outlives its test and no scratch dir is left behind.
// ============================================================================

use std::io::BufRead;
use std::io::BufReader;
use std::io::Write;
use std::net::TcpStream;
use std::path::PathBuf;

use core::technical::state;
use core::technical::store_sidefiles;
use core::technical::store_transactions;
use core::technical::transport;
use core::technical::transport_cfg;
use proto::codec::Message;
use proto::codec::decode_line;
use proto::codec::encode_frame;
use proto::command::Command;
use proto::event::Event;
use proto::event::event_kind;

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
    return PathBuf::from("test-scratch-import-lifecycle");
}

#[cfg(test)]
fn scratch_root() -> PathBuf {
    // The scratch ROOT of one test PROCESS: `test-scratch-import-lifecycle
    // /p<process id>` — see the file header for WHY the process segment
    // exists (GitHub issue #11).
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
        "cannot create the import lifecycle test scratch directory after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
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
    // port `0`, read back with `TcpListener::local_addr`): the old
    // fixed-BASE scan reliably collided — TWO concurrent runs (GitHub
    // issue #11) probed the SAME bases and grabbed one port between a
    // run's probe and its daemon's bind. The OS-assigned probe makes that
    // collision RARE but NOT impossible: the probe listener DROPS here
    // before the caller's daemon binds, so a concurrent run can still be
    // handed the same number in that window (measured: a few hand-offs per
    // hundreds of probes) — a RESIDUAL race recorded for a follow-up issue
    // (the daemon-bind-retry would close it), not a mechanism this probe
    // can promise away. It IS vastly tighter than the fixed-base range was
    // (the pattern of `transport.rs` and `cli/tests/cli_lifecycle.rs`).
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
/// `main.rs`'s `daemon_settings` AGREES on every flag — a drift on either side
/// leaves the child unreadable and the lock wait below unanswered), and the
/// readiness signal is the daemon's OWN `state/core.lock`, polled through the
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
/// `Child::try_wait` polled with a wall-clock budget. `sent_shutdown` says
/// whether the scenario already asked the child to leave; a child that stays
/// past that ask is a bug the poll DETECTS and reports, never one this file
/// hides by killing first.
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
/// documented exit, and the scratch dir is removed. `complaint` is the scenario
///'s own failure text, or `None` when the scenario had none — the teardown
/// never LOSES it, which is what makes a failing assertion still clean up.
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

/// The `testdata/` directory as an ABSOLUTE path: the daemon child reads the
/// import path through its OWN process, so a relative path would resolve
/// against the child's working directory. The walk up the current directory
/// matches the pattern of the store and importer tests, which look for
/// `testdata` next to the package root.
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

/// The `import` command naming the (READ-ONLY) fixture DIRECTORY: the
/// directory half of user decision G2.
#[cfg(test)]
fn import_dir_command(dir: &PathBuf) -> String {
    return frame_of(Command::Import(dir.to_string_lossy().to_string()));
}

#[cfg(test)]
fn shutdown_command() -> String {
    return frame_of(Command::Shutdown);
}

#[cfg(test)]
fn cancel_command() -> String {
    return frame_of(Command::Cancel);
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

/// Connect a session and HANDSHAKE it with the daemon's own lock nonce: the
/// `version` line of `core-protocol.md` ("Handshake"), answered by the `hello`
/// line this test decodes and checks. `None` when the handshake did not answer
/// with the nonce echoed, which every caller asserts on.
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
/// (`result`/`error`/`cancelled`) lands. `false` when the stream broke first
/// (a deadline, an EOF, or a frame `proto` cannot read).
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

/// Move the events read so far out of the session and into the scenario's own
/// list. `proto::event::Event` carries no `Clone`, so a scenario accumulates
/// what it reads instead of copying it.
#[cfg(test)]
fn drain(session: &mut Session, into: &mut Vec<Event>) {
    into.append(&mut session.events);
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

/// The store files of one data directory, read back through the STORE's own
/// readers: the transactions, their read failures, the annotations, their read
/// failures, the markers and their warnings. A scratch file that is not there
/// reads as the empty text (an unwritten store file is an empty store).
#[cfg(test)]
struct Store {
    pub transactions: Vec<core::domain::transaction::Transaction>,
    pub transaction_errors: usize,
    pub annotations: Vec<core::domain::annotation::Annotation>,
    pub annotation_errors: usize,
    pub markers: Vec<state::Marker>,
    pub marker_warnings: usize,
}

#[cfg(test)]
fn read_store(dir: &PathBuf) -> Store {
    let (transactions, transaction_errors) =
        store_transactions::read(&read_text(&dir.join("transactions.csv")));
    let (annotations, annotation_errors) =
        store_sidefiles::read_annotations(&read_text(&dir.join("annotations.csv")));
    let (_, markers, marker_warnings) =
        state::read_markers(&read_text(&dir.join("state").join("markers.csv")));
    return Store {
        transactions: transactions,
        transaction_errors: transaction_errors.len(),
        annotations: annotations,
        annotation_errors: annotation_errors.len(),
        markers: markers,
        marker_warnings: marker_warnings.len(),
    };
}

#[cfg(test)]
fn ids_of(rows: &Vec<core::domain::transaction::Transaction>) -> Vec<String> {
    let mut ids = Vec::<String>::new();
    for row in rows.iter() {
        ids.push(row.id.to_string());
    }
    ids.sort();
    return ids;
}

/// The 29 ids amendment A3, task T14 and task T16 pin (decision I2's EMPTY counterparty,
/// never the hand-curated counterparties of `testdata/transactions.csv`): the
/// six of bank A, the four of bank B1, the four of bank B2 including the
/// occurrence-suffixed pair, the eleven of the GLS Kontokorrent fixture
/// (task T14), and the four of the letter-spaced GLS fixture (task T16). The
/// `#2` suffix of the bank B2 pair is assigned by the store (decision 24),
/// never by a parser.
#[cfg(test)]
fn expected_ids() -> Vec<String> {
    let mut ids = Vec::<String>::new();
    for held in [
        "f694f9c9cf",
        "b9e2c15681",
        "beb2aa2192",
        "a65e62e0a5",
        "04dfddfd6f",
        "967d1a6610",
    ]
    .iter()
    {
        ids.push(held.to_string());
    }
    for held in ["42b62ea5c6", "88a5a3a524", "9f6679bc82", "2b67dab066"].iter() {
        ids.push(held.to_string());
    }
    for held in ["14b233a536", "96c4015370", "96c4015370#2", "0701248af6"].iter() {
        ids.push(held.to_string());
    }
    for held in [
        "9a120531cb",
        "4bfd6dacdf",
        "da409c28c5",
        "abd0367638",
        "e7e47a8577",
        "6e4472985e",
        "1fe31e3e37",
        "71f49be276",
        "28a76bd7ed",
        "3419a0e757",
        "eefdab39da",
    ]
    .iter()
    {
        ids.push(held.to_string());
    }
    // Task T16: the four rows of the letter-spaced GLS fixture, ids computed
    // by the GLS reader through the normalization (pinned values).
    for held in ["5ebdbfc3bf", "7d57eae2d8", "10df17e732", "9767fe80b0"] {
        ids.push(held.to_string());
    }
    ids.sort();
    return ids;
}

// ----------------------------------------------------------------------------
// The four scenarios, each one a function so that the teardown below runs what
// it must whether the scenario passed or failed.
// ----------------------------------------------------------------------------

/// Scenario 1: the fixture DIRECTORY through the daemon, end to end.
#[cfg(test)]
fn scenario_import_directory(dir: &PathBuf, daemon: &mut DaemonChild) -> Option<String> {
    let fixtures = fixture_dir();
    if fixtures.to_string_lossy().len() == 0 {
        return Some("the read-only testdata/ fixture directory was not findable".to_string());
    }
    let host = daemon.host.to_string();
    let port = daemon.port;
    let nonce = daemon.nonce.to_string();
    if nonce.len() != 16 {
        return Some("the daemon child never wrote its lock file".to_string());
    }
    let mut session = match handshaked_session(&host, port, &nonce) {
        None => {
            return Some(
                "the handshake of the session did not answer with the nonce echoed".to_string(),
            );
        }
        Some(held) => held,
    };
    if !write_frame(&mut session.writer, &import_dir_command(&fixtures)) {
        return Some("the import line could not be written".to_string());
    }
    if !read_until_terminal(&mut session) {
        return Some(format!(
            "the import never reached its terminal event, having read {:?}",
            kinds_of(&session.events)
        ));
    }
    let mut events: Vec<Event> = Vec::new();
    drain(&mut session, &mut events);
    // The ONE terminal event of the command is its `result`, naming `import`.
    if terminal_cmd(&events) != "import".to_string() {
        return Some(format!(
            "the terminal event of the import did not name import: {:?}",
            kinds_of(&events)
        ));
    }
    if counter_of(&events, "added") != 29 {
        return Some(format!(
            "the added counter is {}, not the 29 of the five fixture statements",
            counter_of(&events, "added")
        ));
    }
    // Not an exact count on purpose: the two fixtures produce AT LEAST the
    // nine PayPal receipts (the ninth of them the January one GitHub issue
    // #9 added) and the one attached-invoice annotation. The annotation
    // counter is not what the linking counts, so a fixture regeneration must
    // not break this test over a number nothing pins.
    if counter_of(&events, "annotations") < 10 {
        return Some(format!(
            "the annotations counter is {}, below the 10 of the mail fixtures",
            counter_of(&events, "annotations")
        ));
    }
    // GitHub issue #9's own conclusion: the January `REWE MARKT 12` receipt
    // of mail_paypal.mbox falls inside the +-3-day window of the 2024-01-03
    // bank row of the SAME amount and counterparty, and no other stored row
    // does, so exactly ONE annotation ends `LinkStatus::Linked` — the first
    // real `linked == 1` end-to-end case, plan item 6.3's dependency.
    if counter_of(&events, "linked") != 1 {
        return Some(format!(
            "the linked counter is {}, expected the 1 of the issue #9 fixture",
            counter_of(&events, "linked")
        ));
    }
    // The `progress` events name every file of the walked directory and carry
    // the total the walk promised (never passed).
    let mut progress_lines = 0;
    for event in events.iter() {
        match event {
            Event::Progress(_, done, total, file, _) => {
                if *total < 13 || *done > *total || file.is_none() {
                    return Some(format!(
                        "a progress event of the walk is wrong: {done} of {total} files, file {file:?}"
                    ));
                }
                progress_lines = progress_lines + 1;
            }
            _ => {}
        }
    }
    if progress_lines < 13 {
        return Some(format!(
            "the walk of the fixture directory reported {progress_lines} progress lines, below the 13 files it hands over"
        ));
    }

    // The store read back through the store's OWN reader.
    let store = read_store(dir);
    if store.transaction_errors != 0 || store.annotation_errors != 0 || store.marker_warnings != 0 {
        return Some(format!(
            "the store files do not read clean: {} transaction errors, {} annotation errors, {} marker warnings",
            store.transaction_errors, store.annotation_errors, store.marker_warnings
        ));
    }
    if store.transactions.len() != 29 {
        return Some(format!(
            "transactions.csv holds {} rows, not 29",
            store.transactions.len()
        ));
    }
    if ids_of(&store.transactions) != expected_ids() {
        return Some(format!(
            "the produced ids are {:?}, not the 29 amendment A3, task T14 and task T16 pin",
            ids_of(&store.transactions)
        ));
    }
    // R002, in the form amendment A3 pins: no produced row comes from a
    // mailbox, so no mail fact became a transaction.
    for row in store.transactions.iter() {
        if row.source.ends_with(".mbox") {
            return Some(format!(
                "R002: the row {} names the mailbox source {}",
                row.id, row.source
            ));
        }
    }
    if store.annotations.len() < 10 {
        return Some(format!(
            "annotations.csv holds {} rows, below the 10 of the mail fixtures",
            store.annotations.len()
        ));
    }
    // The store read-back of the ONE linked annotation (issue #9): among the
    // annotation rows, the replacement of the January receipt carries a
    // NON-empty ref — one of the 29 ids the store pins — and the confidence
    // `link::auto_link` gives a unique candidate.
    let mut linked_rows = 0;
    let pinned_ids = expected_ids();
    for row in store.annotations.iter() {
        if row.r#ref.len() > 0 && row.confidence == 0.9 {
            let mut known = false;
            for held in pinned_ids.iter() {
                if *held == row.r#ref {
                    known = true;
                }
            }
            if !known {
                return Some(format!(
                    "the linked annotation {} names the unknown transaction {}",
                    row.id, row.r#ref
                ));
            }
            linked_rows = linked_rows + 1;
        }
    }
    if linked_rows != 1 {
        return Some(format!(
            "annotations.csv holds {linked_rows} linked rows at confidence 0.9, expected exactly the 1 of the issue #9 fixture"
        ));
    }

    // The documented end of a session: `shutdown`, and the lock goes with it.
    if !write_frame(&mut session.writer, &shutdown_command()) {
        return Some("the shutdown line could not be written".to_string());
    }
    return None;
}

/// Scenario 2: the SAME directory imported TWICE appends nothing.
#[cfg(test)]
fn scenario_second_import(dir: &PathBuf, daemon: &mut DaemonChild) -> Option<String> {
    let fixtures = fixture_dir();
    if fixtures.to_string_lossy().len() == 0 {
        return Some("the read-only testdata/ fixture directory was not findable".to_string());
    }
    let host = daemon.host.to_string();
    let port = daemon.port;
    let nonce = daemon.nonce.to_string();
    if nonce.len() != 16 {
        return Some("the daemon child never wrote its lock file".to_string());
    }
    let mut session = match handshaked_session(&host, port, &nonce) {
        None => {
            return Some(
                "the handshake of the session did not answer with the nonce echoed".to_string(),
            );
        }
        Some(held) => held,
    };
    let mut added_first = -1;
    let mut added_second = -1;
    let mut annotations_second = -1;
    for run in 0..2 {
        if !write_frame(&mut session.writer, &import_dir_command(&fixtures)) {
            return Some("an import line could not be written".to_string());
        }
        if !read_until_terminal(&mut session) {
            return Some(format!("import run {run} never reached its terminal event"));
        }
        let mut events: Vec<Event> = Vec::new();
        drain(&mut session, &mut events);
        if terminal_cmd(&events) != "import".to_string() {
            return Some(format!(
                "import run {run} did not end with a result naming import: {:?}",
                kinds_of(&events)
            ));
        }
        if run == 0 {
            added_first = counter_of(&events, "added");
        } else {
            added_second = counter_of(&events, "added");
            annotations_second = counter_of(&events, "annotations");
        }
    }
    if added_first != 29 {
        return Some(format!("the first import added {added_first}, not 29"));
    }
    if added_second != 0 || annotations_second != 0 {
        return Some(format!(
            "the second import added {added_second} transactions and {annotations_second} annotations, expected nothing"
        ));
    }
    // The store itself: still exactly 29 rows, still zero read failures, and
    // the byte-identical bank B2 pair still lands on exactly one `base#2`
    // (decision 24 skips a candidate whose EXACT occurrence id already exists,
    // and never records a skipped candidate as an occurrence).
    let store = read_store(dir);
    if store.transaction_errors != 0 || store.annotation_errors != 0 || store.marker_warnings != 0 {
        return Some(format!(
            "the store files do not read clean: {} transaction errors, {} annotation errors, {} marker warnings",
            store.transaction_errors, store.annotation_errors, store.marker_warnings
        ));
    }
    if store.transactions.len() != 29 {
        return Some(format!(
            "transactions.csv holds {} rows after the second import, not 29",
            store.transactions.len()
        ));
    }
    if ids_of(&store.transactions) != expected_ids() {
        return Some(format!(
            "the ids changed on the second import: {:?}",
            ids_of(&store.transactions)
        ));
    }
    // BOTH mailbox fixtures carry a marker, read through `state::marker_of`.
    let paypal = fixtures
        .join("mail_paypal.mbox")
        .to_string_lossy()
        .to_string();
    let invoices = fixtures
        .join("mail_with_pdf.mbox")
        .to_string_lossy()
        .to_string();
    let first = state::marker_of(&store.markers, &paypal);
    let second = state::marker_of(&store.markers, &invoices);
    match (&first, &second) {
        (None, _) | (_, None) => {
            return Some(format!(
                "state/markers.csv holds no marker of both mailboxes: {:?}",
                store.markers
            ));
        }
        (Some(first_marker), Some(second_marker)) => {
            // Decision 25: a marker covers the WHOLE file, because it lands
            // only after a whole file was processed.
            if first_marker.offset != first_marker.size
                || second_marker.offset != second_marker.size
            {
                return Some(format!(
                    "a mailbox marker does not cover its whole file: {first_marker:?} / {second_marker:?}"
                ));
            }
        }
    }
    if !write_frame(&mut session.writer, &shutdown_command()) {
        return Some("the shutdown line could not be written".to_string());
    }
    return None;
}

/// Scenario 3: `import` to its `result`, then a `cancel` line — and the store
/// files stay valid (the honest, observable half of "Cancellation").
#[cfg(test)]
fn scenario_cancel_leaves_files_valid(dir: &PathBuf, daemon: &mut DaemonChild) -> Option<String> {
    let fixtures = fixture_dir();
    if fixtures.to_string_lossy().len() == 0 {
        return Some("the read-only testdata/ fixture directory was not findable".to_string());
    }
    let host = daemon.host.to_string();
    let port = daemon.port;
    let nonce = daemon.nonce.to_string();
    if nonce.len() != 16 {
        return Some("the daemon child never wrote its lock file".to_string());
    }
    let mut session = match handshaked_session(&host, port, &nonce) {
        None => {
            return Some(
                "the handshake of the session did not answer with the nonce echoed".to_string(),
            );
        }
        Some(held) => held,
    };
    if !write_frame(&mut session.writer, &import_dir_command(&fixtures)) {
        return Some("the import line could not be written".to_string());
    }
    if !read_until_terminal(&mut session) {
        return Some(format!(
            "the import never reached its terminal event, having read {:?}",
            kinds_of(&session.events)
        ));
    }
    let mut events: Vec<Event> = Vec::new();
    drain(&mut session, &mut events);
    if kinds_of(&events).last() != Some(&"result".to_string()) || counter_of(&events, "added") != 29
    {
        return Some(format!(
            "the import did not run to its 29-row result: {:?}",
            kinds_of(&events)
        ));
    }
    let transactions_after_import = read_text(&dir.join("transactions.csv"));
    let markers_after_import = read_text(&dir.join("state").join("markers.csv"));

    // The `cancel` line, AFTER the command ended: `interpret::cancel_last`
    // answers the ONE `cancelled` event of the command this connection most
    // recently sent. Nothing of the store is touched by it.
    if !write_frame(&mut session.writer, &cancel_command()) {
        return Some("the cancel line could not be written".to_string());
    }
    if !read_until_terminal(&mut session) {
        return Some("the cancel line did not reach its terminal event".to_string());
    }
    drain(&mut session, &mut events);
    let names = kinds_of(&events);
    if names.last() != Some(&"cancelled".to_string()) {
        return Some(format!(
            "the cancel line did not answer cancelled: {names:?}"
        ));
    }
    if terminal_cmd(&events) != "import".to_string() {
        return Some(format!(
            "the cancelled event does not name the command the connection most recently sent: {:?}",
            terminal_cmd(&events)
        ));
    }
    // NOTHING half written, and nothing written at all: both store files are
    // byte-identical to what the import left, they read clean through the
    // store's own readers, and the counters of the store are intact.
    if read_text(&dir.join("transactions.csv")) != transactions_after_import {
        return Some("the cancel line wrote transactions.csv".to_string());
    }
    if read_text(&dir.join("state").join("markers.csv")) != markers_after_import {
        return Some("the cancel line wrote state/markers.csv".to_string());
    }
    let store = read_store(dir);
    if store.transaction_errors != 0 {
        return Some(format!(
            "transactions.csv does not read clean: {} read errors",
            store.transaction_errors
        ));
    }
    if store.transactions.len() != 29 {
        return Some(format!(
            "transactions.csv holds {} rows, not 29",
            store.transactions.len()
        ));
    }
    if store.marker_warnings != 0 || store.markers.len() < 2 {
        return Some(format!(
            "state/markers.csv does not read clean: {} markers, {} warnings",
            store.markers.len(),
            store.marker_warnings
        ));
    }
    if store.annotation_errors != 0 || store.annotations.len() < 9 {
        return Some(format!(
            "annotations.csv does not read clean: {} rows, {} errors",
            store.annotations.len(),
            store.annotation_errors
        ));
    }
    if !write_frame(&mut session.writer, &shutdown_command()) {
        return Some("the shutdown line could not be written".to_string());
    }
    return None;
}

/// Scenario 4: the handshake gate, BOTH sides of it.
///
/// `transport::open_session` is the interface's own entry point: it writes the
/// `version` line FIRST, reads exactly ONE answer, and hands out a session pair
/// ONLY when `proto::handshake::check_handshake_answer` says the listener is
/// our daemon (decisions 29/30: the transport guarantees the ORDER, the
/// interpreter answers the VERB). So the peer that never handshakes is the peer
/// no interface can send an `import` line to — `core-protocol.md`'s discovery
/// rule "the interface never sends commands to an unknown process" — and no
/// session pair means no command line, therefore no `import` and no store file.
///
/// The OTHER half of the fact is the daemon's side of the gate, the fix of
/// GitHub issue #1 (user decision, option 1): `transport::serve_one_connection`
/// reads the FIRST line of every connection it serves and refuses anything that
/// is not a well-formed `version` handshake with ONE `error` event whose code is
/// `handshake-required`, then closes the socket. Before that gate the daemon
/// served what an interface would never have sent — the same `import` line on a
/// raw socket appended every fixture transaction (29 since tasks T14 and T16) — and this
/// test is where that difference
/// shows up: the name of the test finally matches what the daemon does.
#[cfg(test)]
fn scenario_un_handshaked_peer(dir: &PathBuf, daemon: &mut DaemonChild) -> Option<String> {
    let fixtures = fixture_dir();
    if fixtures.to_string_lossy().len() == 0 {
        return Some("the read-only testdata/ fixture directory was not findable".to_string());
    }
    let host = daemon.host.to_string();
    let port = daemon.port;
    let nonce = daemon.nonce.to_string();
    if nonce.len() != 16 {
        return Some("the daemon child never wrote its lock file".to_string());
    }

    // 1. An interface that cannot handshake cannot import: the transport hands
    // out NO session pair for a listener that does not answer a handshake, so
    // it never even writes a command line. A bare listener on a port of its own
    // — one that accepts nothing but the TCP handshake — is that foreign
    // listener.
    let foreign = match std::net::TcpListener::bind(loopback_any_address()) {
        Err(_) => {
            return Some("the foreign listener of the gate test could not be bound".to_string());
        }
        Ok(held) => held,
    };
    let foreign_at = match foreign.local_addr() {
        Err(_) => {
            return Some("the foreign listener of the gate test named no address".to_string());
        }
        Ok(held) => held,
    };
    let endpoint = transport_cfg::Endpoint {
        host: foreign_at.ip().to_string(),
        port: i64::from(foreign_at.port()),
    };
    let opened = transport::open_session(
        &endpoint,
        nonce.to_string(),
        // The EXPECTED store token of decision I5: THIS scenario's data
        // directory, the one whose daemon the real interface shares — the
        // foreign listener below can only refuse with `NothingListening`,
        // never with the store gate, so the value stays truthful.
        transport_cfg::store_token(dir),
        2,
        20,
    );
    match opened.1 {
        transport::Attempt::Handshook(_, _) => {
            return Some(
                "a listener that never answered a handshake was read as our daemon".to_string(),
            );
        }
        _ => {}
    }
    if opened.0.is_some() {
        return Some(format!(
            "the transport handed a session pair to a listener that is not our daemon: {:?}",
            opened.1
        ));
    }
    // And our daemon's data directory holds NO store file: the interface never
    // sent a single command line, `import` least of all.
    match std::fs::metadata(&dir.join("transactions.csv")) {
        Ok(_) => {
            return Some(
                "a session that never handshook nevertheless wrote transactions.csv".to_string(),
            );
        }
        Err(_) => {}
    }

    // 2. The raw-socket half of that fact: THE DAEMON GATES IT NOW. The very
    // SAME line written on a raw socket is refused — one `error` event whose
    // code is `handshake-required`, then the socket closes — and the data
    // directory never gains a store file.
    let raw = match connect_session(&host, port) {
        None => {
            return Some("the raw socket of the gate test could not be connected".to_string());
        }
        Some(held) => held,
    };
    let mut raw_session = raw;
    if !write_frame(&mut raw_session.writer, &import_dir_command(&fixtures)) {
        return Some("the un-handshaked import line could not be written".to_string());
    }
    // EXACTLY one line, and that line is the refusal: the import NEVER ran.
    let answer = match read_line(&mut raw_session.reader) {
        None => {
            return Some("an un-handshaked import was answered with nothing at all".to_string());
        }
        Some(held) => held,
    };
    let refusal = match decode_line(&answer) {
        Ok(Message::Outbound(event)) => match event {
            Event::Error(_cmd, reason, _text) => proto::event::reason_name(&reason),
            _ => {
                return Some(format!(
                    "an un-handshaked peer was answered an event that is not the refusal: {}",
                    event_kind(&event)
                ));
            }
        },
        Ok(Message::Inbound(_command)) => {
            return Some("an un-handshaked peer was answered an INBOUND line".to_string());
        }
        Err(_why) => {
            return Some(
                "the answer to an un-handshaked peer is not a line this build can decode"
                    .to_string(),
            );
        }
    };
    if refusal != "handshake-required".to_string() {
        return Some(format!(
            "the un-handshaked import was refused with [{refusal}], not [handshake-required]"
        ));
    }
    // And the refusal is the END of the connection: nothing follows it.
    match read_line(&mut raw_session.reader) {
        None => {}
        Some(held) => {
            return Some(format!(
                "the refused peer was answered a SECOND line: [{held}]"
            ));
        }
    }
    // Nothing was appended, and the store was never even CREATED: the refused
    // peer ran no verb, data-changing least of all.
    match std::fs::metadata(&dir.join("transactions.csv")) {
        Ok(_) => {
            return Some(
                "a refused un-handshaked peer nevertheless wrote transactions.csv".to_string(),
            );
        }
        Err(_) => {}
    }
    // And the daemon that refused a peer is still the daemon it was: it stayed
    // alive for the next interface, which shuts it down politely with the
    // documented `shutdown` of a HANDSHAKED session, taking the lock with it.
    let mut session = match handshaked_session(&host, port, &nonce) {
        None => {
            return Some(
                "a handshaked session could not be established after the refusal".to_string(),
            );
        }
        Some(held) => held,
    };
    if !write_frame(&mut session.writer, &shutdown_command()) {
        return Some(
            "the shutdown line of the handshaked session could not be written".to_string(),
        );
    }
    return None;
}

#[cfg(test)]
fn loopback_any_address() -> std::net::SocketAddr {
    return "127.0.0.1:0"
        .parse::<std::net::SocketAddr>()
        .unwrap_or(std::net::SocketAddr::new(
            std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            0,
        ));
}

// ----------------------------------------------------------------------------
// The tests: scenario, then the teardown that runs on EVERY path.
// ----------------------------------------------------------------------------

#[test]
fn import_directory_appends_exactly_expected() {
    // The plan's pinned fixture-directory run with the id list amendment A3,
    // task T14 and task T16 pin: bank A's six rows, bank B1's four, bank B2's
    // four INCLUDING the byte-identical pair on the bare base and on `base#2`
    // (the
    // `14b233a536 / 96c4015370 / 96c4015370#2 / 0701248af6` of bank B2), the
    // GLS fixture's eleven, the letter-spaced GLS fixture's four, `added` 29,
    // `annotations` at least the 9 of the two mailbox fixtures, `linked`
    // exactly 0, and NO row naming a `.mbox` source (R002).
    let dir = scratch("import_directory_appends_exactly_expected".to_string());
    let port = free_port();
    let mut daemon = start_daemon(&dir, "127.0.0.1".to_string(), port, 30);
    let complaint = scenario_import_directory(&dir, &mut daemon);
    match teardown(&mut daemon, &dir, complaint, true) {
        None => {}
        Some(why) => {
            println!("{why}");
            assert!(false);
        }
    }
}

#[test]
fn second_import_appends_nothing() {
    // Decision 24 plus the mbox marker together: the SECOND `import` of the
    // same directory answers a `result` of three ZERO counters, adds no row,
    // and leaves both marker entries of the mailbox fixtures in
    // `state/markers.csv` — the marker skip keeps the annotations from being
    // appended twice, the occurrence-id rule keeps the bank rows from being
    // appended twice, and keeps the pair of the byte-identical bank B2 row from
    // inflating into a `#3`.
    let dir = scratch("second_import_appends_nothing".to_string());
    let port = free_port();
    let mut daemon = start_daemon(&dir, "127.0.0.1".to_string(), port, 40);
    let complaint = scenario_second_import(&dir, &mut daemon);
    match teardown(&mut daemon, &dir, complaint, true) {
        None => {}
        Some(why) => {
            println!("{why}");
            assert!(false);
        }
    }
}

/// Write one extension-less, lossy mailbox into the data directory and import
/// it: the probe claims it by its `From ` opening, the lossy read keeps the
/// one receipt alive, and the store answers with exactly that one annotation.
fn scenario_lossy_extensionless_mailbox(dir: &PathBuf, daemon: &mut DaemonChild) -> Option<String> {
    let import_dir = dir.join("mail-in");
    create_scratch_dir(&import_dir);
    // A Thunderbird-shaped name (a UTF-8 umlaut, NO extension) and a body
    // holding ONE lone Latin-1 ä byte (0xE4) where UTF-8 would need a
    // two-byte sequence — the exact corruption observed in a real profile.
    let receipt = b"From payments@example.com Fri Mar 01 12:00:00 2024\n\
From: payments@example.com\n\
To: tobias@example.com\n\
Subject: Your PayPal payment receipt\n\
Date: 01 Mar 2024 12:00:00 +0100\n\
Content-Type: text/plain; charset=UTF-8\n\
\n\
Betrag: -39,99 EUR\n\
Grund: B\xe4ckerei\n\
\n\
PayPal\n";
    let mailbox = import_dir.join("Einkäufe");
    match std::fs::write(&mailbox, receipt) {
        Err(reason) => {
            return Some(format!(
                "the scratch mailbox could not be written: {reason}"
            ));
        }
        Ok(()) => {}
    }
    let host = daemon.host.to_string();
    let port = daemon.port;
    let nonce = daemon.nonce.to_string();
    if nonce.len() != 16 {
        return Some("the daemon child never wrote its lock file".to_string());
    }
    let mut session = match handshaked_session(&host, port, &nonce) {
        None => {
            return Some(
                "the handshake of the session did not answer with the nonce echoed".to_string(),
            );
        }
        Some(held) => held,
    };
    if !write_frame(&mut session.writer, &import_dir_command(&import_dir)) {
        return Some("the import line could not be written".to_string());
    }
    if !read_until_terminal(&mut session) {
        return Some(format!(
            "the import never reached its terminal event, having read {:?}",
            kinds_of(&session.events)
        ));
    }
    let mut events: Vec<Event> = Vec::new();
    drain(&mut session, &mut events);
    if terminal_cmd(&events) != "import".to_string() {
        return Some(format!(
            "the terminal event of the import did not name import: {:?}",
            kinds_of(&events)
        ));
    }
    if counter_of(&events, "added") != 0 {
        return Some(format!(
            "the added counter is {}, not 0: mail never creates transactions",
            counter_of(&events, "added")
        ));
    }
    if counter_of(&events, "annotations") != 1 {
        return Some(format!(
            "the annotations counter is {}, not the 1 of the lossy receipt",
            counter_of(&events, "annotations")
        ));
    }
    let store = read_store(dir);
    if store.annotations.len() != 1 {
        return Some(format!(
            "the store holds {} annotations, not 1",
            store.annotations.len()
        ));
    }
    let text = store.annotations[0].text.clone();
    if !text.contains('\u{FFFD}') || !text.contains("ckerei") {
        return Some(format!(
            "the stored annotation text lost the corrupt byte's message: {text}"
        ));
    }
    if store.markers.is_empty() {
        return Some("the mailbox left no resume marker".to_string());
    }
    // The documented end of a session: `shutdown`, and the lock goes with it.
    if !write_frame(&mut session.writer, &shutdown_command()) {
        return Some("the shutdown line could not be written".to_string());
    }
    return None;
}

#[test]
fn a_lossy_extensionless_mailbox_imports() {
    // The real-world Thunderbird case end to end: a profile stores its folders
    // as extension-less files, and a real profile held lone Latin-1 umlaut
    // bytes inside a mostly UTF-8 mailbox. The import must claim the
    // extension-less file (the separator probe), read it LOSSILY (the strict
    // read failed the whole file), and annotate the one PayPal receipt — the
    // corrupt byte becoming the replacement character in the stored text.
    let dir = scratch("a_lossy_extensionless_mailbox_imports".to_string());
    let port = free_port();
    let mut daemon = start_daemon(&dir, "127.0.0.1".to_string(), port, 30);
    let complaint = scenario_lossy_extensionless_mailbox(&dir, &mut daemon);
    match teardown(&mut daemon, &dir, complaint, true) {
        None => {}
        Some(why) => {
            println!("{why}");
            assert!(false);
        }
    }
}

#[test]
fn cancel_leaves_files_valid() {
    // The doc's "Cancellation" contract in the only form a whole-command daemon
    // makes observable (amendment A6): `import` runs to its one `result`, the
    // `cancel` line after it answers the one `cancelled` event naming `import`
    // without a further write, and every store file the import left is valid
    // and parseable — zero `ReadError`, zero `MarkerWarning`.
    let dir = scratch("cancel_leaves_files_valid".to_string());
    let port = free_port();
    let mut daemon = start_daemon(&dir, "127.0.0.1".to_string(), port, 40);
    let complaint = scenario_cancel_leaves_files_valid(&dir, &mut daemon);
    match teardown(&mut daemon, &dir, complaint, true) {
        None => {}
        Some(why) => {
            println!("{why}");
            assert!(false);
        }
    }
}

#[test]
fn un_handshaked_peer_cannot_import() {
    // The gate BOTH sides of the socket now run: `open_session` hands out NO
    // session pair to a listener that does not answer the handshake, and the
    // daemon refuses a connection whose FIRST line is not a well-formed
    // `version` handshake (GitHub issue #1). The data directory therefore stays
    // without a store file on BOTH routes — the interface that cannot shake
    // hands, and the raw socket that would have driven `import` blindly.
    let dir = scratch("un_handshaked_peer_cannot_import".to_string());
    let port = free_port();
    let mut daemon = start_daemon(&dir, "127.0.0.1".to_string(), port, 30);
    let complaint = scenario_un_handshaked_peer(&dir, &mut daemon);
    match teardown(&mut daemon, &dir, complaint, true) {
        None => {}
        Some(why) => {
            println!("{why}");
            assert!(false);
        }
    }
}

// ----------------------------------------------------------------------------
// Scenario 5 — plan item 7.6 (task T4): the annotation event of a PLUGIN
// importer lands as a PENDING annotation through the daemon.
//
// WHY A SHEBANG WRAPPER: `phin.toml`'s `plugins` entry is ONE argv element
// (`importer_host::exec_importer_for`), so a plugin needing arguments is the
// documented shell wrapper — and that is exactly what this scenario writes, a
// `#!/bin/sh` exec-ing the test-only fake importer in its `annotation` mode. It
// therefore pins the one-argv-element rule on the way past.
//
// WHY THE STORE IS SEEDED FROM `testdata/`: `confirm-annotation --id` refuses a
// target that is not a stored transaction (`unknown-transaction`), and a plugin
// annotation adds NO transaction (R002), so the data dir needs rows to link
// against. The two store files are copied VERBATIM from the read-only fixture
// directory (the `copy_store` convention of `set_category_lifecycle.rs`); the
// import source itself is a scratch directory holding ONE `.txt` file the
// wrapper accepts and no built-in importer claims.
// ----------------------------------------------------------------------------

/// The absolute path of the test-only fake importer script (`cargo test` runs
/// an integration test with the PACKAGE directory as its working directory, and
/// the DAEMON child reads the wrapper's `exec` line through its OWN process, so
/// the path written into the wrapper must be absolute).
#[cfg(test)]
fn fake_importer_script() -> Option<PathBuf> {
    let start = match std::env::current_dir() {
        Err(_) => {
            return None;
        }
        Ok(held) => held,
    };
    let candidate = start
        .join("tests")
        .join("fixtures")
        .join("fake_importer.py");
    match std::fs::canonicalize(&candidate) {
        Err(_) => None,
        Ok(held) => Some(held),
    }
}

/// Write the `#!/bin/sh` plugin wrapper of the scenario below the data
/// directory, exec-ing the fake importer in its `annotation` mode, and give it
/// the executable bit `transport_cfg::plugin_program_issue` insists on (on
/// other targets the discovery check is existence-only, so no bit is needed).
#[cfg(test)]
fn write_plugin_wrapper(dir: &PathBuf) -> Option<PathBuf> {
    let script = match fake_importer_script() {
        None => {
            return None;
        }
        Some(held) => held,
    };
    let wrapper = dir.join("wrapper.sh");
    let text = format!(
        "#!/bin/sh\nexec python3 \"{}\" annotation \"$@\"\n",
        script.to_string_lossy()
    );
    match std::fs::write(&wrapper, text.as_bytes()) {
        Err(_) => {
            return None;
        }
        Ok(_) => {}
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)) {
            Err(_) => {
                return None;
            }
            Ok(_) => {}
        }
    }
    return Some(wrapper);
}

/// Extend the `phin.toml` the daemon start wrote with the `plugins` key. The
/// daemon reads `phin.toml` when an `import` RUNS, not at startup, so adding the
/// key after the child came up is how this scenario keeps the start-time config
/// of the shared harness untouched.
#[cfg(test)]
fn add_plugins_key(dir: &PathBuf, wrapper: &PathBuf) -> Option<String> {
    let path = dir.join("phin.toml");
    let mut text = match std::fs::read_to_string(&path) {
        Err(reason) => {
            return Some(format!("the daemon's phin.toml is not readable: {reason}"));
        }
        Ok(held) => held,
    };
    // The wrapper is named ABSOLUTELY: the scratch dir of this suite is
    // relative to the package directory, and a relative `plugins` entry would
    // resolve against the DATA DIRECTORY (a doubled path, `PluginNotFound`).
    let wrapper = match std::fs::canonicalize(wrapper) {
        Err(reason) => {
            return Some(format!(
                "the wrapper [{:?}] is not resolvable: {reason}",
                wrapper
            ));
        }
        Ok(held) => held,
    };
    if !text.ends_with("\n") {
        text += "\n";
    }
    text += &format!("plugins = [\"{}\"]\n", wrapper.to_string_lossy());
    match std::fs::write(&path, text.as_bytes()) {
        Err(reason) => {
            return Some(format!("the plugins key could not be written: {reason}"));
        }
        Ok(_) => {}
    }
    return None;
}

/// The entry list of a `list-pending` result: `(annotation id, confidence,
/// source)` per entry, [`None`] when the result carries no `pending` array.
#[cfg(test)]
fn pending_entries(events: &Vec<Event>) -> Option<Vec<(String, f64, String)>> {
    for event in events.iter() {
        match event {
            Event::Result(_, payload) => match payload.get("pending") {
                None => {}
                Some(held) => match held.as_array() {
                    None => {}
                    Some(rows) => {
                        let mut listed = Vec::<(String, f64, String)>::new();
                        for row in rows.iter() {
                            let id = match row.get("annotation") {
                                None => "".to_string(),
                                Some(value) => match value.as_str() {
                                    None => "".to_string(),
                                    Some(text) => text.to_string(),
                                },
                            };
                            let confidence = match row.get("confidence") {
                                None => -1.0,
                                Some(value) => match value.as_f64() {
                                    None => -1.0,
                                    Some(number) => number,
                                },
                            };
                            let source = match row.get("source") {
                                None => "".to_string(),
                                Some(value) => match value.as_str() {
                                    None => "".to_string(),
                                    Some(text) => text.to_string(),
                                },
                            };
                            listed.push((id, confidence, source));
                        }
                        return Some(listed);
                    }
                },
            },
            _ => {}
        }
    }
    return None;
}

#[cfg(test)]
fn scenario_plugin_annotation_lands(dir: &PathBuf, daemon: &mut DaemonChild) -> Option<String> {
    let fixtures = fixture_dir();
    if fixtures.to_string_lossy().len() == 0 {
        return Some("the read-only testdata/ fixture directory was not findable".to_string());
    }
    // The seeded store: the fixture store files VERBATIM (read-only source), so
    // `confirm-annotation --id` has a stored transaction to name.
    for name in ["transactions.csv", "categories.csv"].iter() {
        let held = match std::fs::read(&fixtures.join(name)) {
            Err(reason) => {
                return Some(format!(
                    "the fixture store file [{name}] is not readable: {reason}"
                ));
            }
            Ok(held) => held,
        };
        match std::fs::write(&dir.join(name), &held) {
            Err(reason) => {
                return Some(format!(
                    "the store file [{name}] could not be seeded: {reason}"
                ));
            }
            Ok(_) => {}
        }
    }
    let wrapper = match write_plugin_wrapper(dir) {
        None => {
            return Some(
                "the shell-wrapper plugin of this scenario could not be written".to_string(),
            );
        }
        Some(held) => held,
    };
    match add_plugins_key(dir, &wrapper) {
        None => {}
        Some(why) => {
            return Some(why);
        }
    }
    // The import SOURCE: its own scratch directory with the ONE file the
    // wrapper's probe claims and no built-in importer does.
    let source_dir = match std::fs::canonicalize(scratch("plugin_annotation_source".to_string())) {
        Err(reason) => {
            return Some(format!("the import source dir is not resolvable: {reason}"));
        }
        Ok(held) => held,
    };
    match std::fs::write(&source_dir.join("note.txt"), "not a statement\n".as_bytes()) {
        Err(reason) => {
            cleanup(&source_dir);
            return Some(format!("the scratch .txt could not be written: {reason}"));
        }
        Ok(_) => {}
    }

    let host = daemon.host.to_string();
    let port = daemon.port;
    let nonce = daemon.nonce.to_string();
    if nonce.len() != 16 {
        cleanup(&source_dir);
        return Some("the daemon child never wrote its lock file".to_string());
    }
    let mut session = match handshaked_session(&host, port, &nonce) {
        None => {
            cleanup(&source_dir);
            return Some(
                "the handshake of the session did not answer with the nonce echoed".to_string(),
            );
        }
        Some(held) => held,
    };

    // (1) The import of the plugin-annotated file: the annotation counter rises
    // and R002 keeps `added` at zero — an annotation-emitting plugin adds NO
    // transaction. And NO link happens on this path, so `linked` stays 0 too.
    if !write_frame(&mut session.writer, &import_dir_command(&source_dir)) {
        cleanup(&source_dir);
        return Some("the import line could not be written".to_string());
    }
    if !read_until_terminal(&mut session) {
        cleanup(&source_dir);
        return Some(format!(
            "the import never reached its terminal event, having read {:?}",
            kinds_of(&session.events)
        ));
    }
    if terminal_cmd(&session.events) != "import".to_string() {
        cleanup(&source_dir);
        return Some(format!(
            "the import did not end with its result naming import: {:?}",
            kinds_of(&session.events)
        ));
    }
    if counter_of(&session.events, "added") != 0 {
        cleanup(&source_dir);
        return Some(format!(
            "R002: the annotation plugin added {} transaction(s), expected none",
            counter_of(&session.events, "added")
        ));
    }
    if counter_of(&session.events, "annotations") < 1 {
        cleanup(&source_dir);
        return Some(format!(
            "the plugin's annotation did not land: the annotations counter is {}",
            counter_of(&session.events, "annotations")
        ));
    }
    if counter_of(&session.events, "linked") != 0 {
        cleanup(&source_dir);
        return Some(format!(
            "a plugin annotation is never linked automatically, yet the linked counter is {}",
            counter_of(&session.events, "linked")
        ));
    }

    // (2) The store row itself: pending — EMPTY `ref` at exactly the pending
    // confidence — and `source` reduced to the file NAME the plugin sent.
    let (rows, row_errors) =
        store_sidefiles::read_annotations(&read_text(&dir.join("annotations.csv")));
    if row_errors.len() != 0 {
        cleanup(&source_dir);
        return Some(format!(
            "annotations.csv does not read clean: {row_errors:?}"
        ));
    }
    let folded = store_sidefiles::last_wins_annotations(&rows);
    let landed = match folded.len() {
        1 => match folded.first() {
            None => None,
            Some(held) => Some(held),
        },
        _ => None,
    };
    let landed = match landed {
        None => {
            cleanup(&source_dir);
            return Some(format!(
                "the fold of annotations.csv holds {} rows, expected the plugin's one row",
                folded.len()
            ));
        }
        Some(held) => held,
    };
    if !landed.r#ref.is_empty() {
        cleanup(&source_dir);
        return Some(format!(
            "a plugin annotation lands with an EMPTY ref, got [{:?}]",
            landed.r#ref
        ));
    }
    if landed.confidence != core::technical::link::CONF_PENDING {
        cleanup(&source_dir);
        return Some(format!(
            "the confidence is forced to the pending {}, the plugin sent 0.9: got {}",
            core::technical::link::CONF_PENDING,
            landed.confidence
        ));
    }
    if landed.source != "mail_paypal.mbox" {
        cleanup(&source_dir);
        return Some(format!(
            "`source` is the file NAME the plugin sent, got [{}]",
            landed.source
        ));
    }
    let annotation_id = landed.id.to_string();

    // (3) `list-pending` lists exactly that id, because forcing 0.4 is what
    // makes a plugin annotation visible there.
    session.events.clear();
    if !write_frame(&mut session.writer, &frame_of(Command::ListPending)) {
        cleanup(&source_dir);
        return Some("the list-pending line could not be written".to_string());
    }
    if !read_until_terminal(&mut session) {
        cleanup(&source_dir);
        return Some("the list-pending never reached its terminal event".to_string());
    }
    if terminal_cmd(&session.events) != "list-pending".to_string() {
        cleanup(&source_dir);
        return Some(format!(
            "the list-pending did not end with its result: {:?}",
            kinds_of(&session.events)
        ));
    }
    let listed = match pending_entries(&session.events) {
        None => {
            cleanup(&source_dir);
            return Some("the list-pending result carries no pending key".to_string());
        }
        Some(held) => held,
    };
    if listed.len() != 1 || listed[0].0 != annotation_id {
        cleanup(&source_dir);
        return Some(format!(
            "list-pending lists {listed:?}, expected exactly the plugin annotation [{annotation_id}]"
        ));
    }

    // (4) `confirm-annotation` of that annotation onto a stored transaction of
    // the seeded store, then re-listing shows NOTHING.
    let (transactions, transaction_errors) =
        store_transactions::read(&read_text(&dir.join("transactions.csv")));
    if transaction_errors.len() != 0 {
        cleanup(&source_dir);
        return Some(format!(
            "the seeded transactions.csv does not read clean: {transaction_errors:?}"
        ));
    }
    let target = match transactions.first() {
        None => {
            cleanup(&source_dir);
            return Some("the seeded store holds no transaction to link onto".to_string());
        }
        Some(held) => held.id.to_string(),
    };
    session.events.clear();
    let confirm = Command::ConfirmAnnotation(
        annotation_id.to_string(),
        proto::command::ConfirmTarget::Id(target.to_string()),
    );
    if !write_frame(&mut session.writer, &frame_of(confirm)) {
        cleanup(&source_dir);
        return Some("the confirm-annotation line could not be written".to_string());
    }
    if !read_until_terminal(&mut session) {
        cleanup(&source_dir);
        return Some("the confirm-annotation never reached its terminal event".to_string());
    }
    if terminal_cmd(&session.events) != "confirm-annotation".to_string() {
        cleanup(&source_dir);
        return Some(format!(
            "the confirm-annotation did not end with its result: {:?}",
            kinds_of(&session.events)
        ));
    }
    session.events.clear();
    if !write_frame(&mut session.writer, &frame_of(Command::ListPending)) {
        cleanup(&source_dir);
        return Some("the second list-pending line could not be written".to_string());
    }
    if !read_until_terminal(&mut session) {
        cleanup(&source_dir);
        return Some("the second list-pending never reached its terminal event".to_string());
    }
    let listed = match pending_entries(&session.events) {
        None => {
            cleanup(&source_dir);
            return Some("the second list-pending result carries no pending key".to_string());
        }
        Some(held) => held,
    };
    if listed.len() != 0 {
        cleanup(&source_dir);
        return Some(format!(
            "after the confirmation, list-pending still lists {listed:?}"
        ));
    }

    // (5) A SECOND import of the same file changes NOTHING on disk: the
    // skip-if-identical guard keeps `annotations.csv` byte-identical.
    let before = read_text(&dir.join("annotations.csv"));
    session.events.clear();
    if !write_frame(&mut session.writer, &import_dir_command(&source_dir)) {
        cleanup(&source_dir);
        return Some("the second import line could not be written".to_string());
    }
    if !read_until_terminal(&mut session) {
        cleanup(&source_dir);
        return Some("the second import never reached its terminal event".to_string());
    }
    if counter_of(&session.events, "annotations") != 0 {
        cleanup(&source_dir);
        return Some(format!(
            "the second import appended annotations after all: the counter is {}",
            counter_of(&session.events, "annotations")
        ));
    }
    let after = read_text(&dir.join("annotations.csv"));
    if before != after {
        cleanup(&source_dir);
        return Some(format!(
            "a second import left annotations.csv different: [{before}] vs [{after}]"
        ));
    }

    // The documented end of a session: `shutdown`, and the lock goes with it.
    if !write_frame(&mut session.writer, &shutdown_command()) {
        cleanup(&source_dir);
        return Some("the shutdown line could not be written".to_string());
    }
    cleanup(&source_dir);
    return None;
}

#[test]
fn a_plugin_annotation_source_lands_as_a_pending_annotation() {
    // Plan item 7.6 through the daemon: a plugin importer that emits an
    // `annotation` event stores a PENDING annotation (empty `ref`, confidence
    // 0.4, `source` the file name), adds no transaction (R002), shows up in
    // `list-pending`, is confirmable onto an existing transaction, and a second
    // import of the same file leaves `annotations.csv` byte-identical.
    let dir = scratch("a_plugin_annotation_source_lands_as_a_pending_annotation".to_string());
    let port = free_port();
    let mut daemon = start_daemon(&dir, "127.0.0.1".to_string(), port, 30);
    let complaint = scenario_plugin_annotation_lands(&dir, &mut daemon);
    match teardown(&mut daemon, &dir, complaint, true) {
        None => {}
        Some(why) => {
            println!("{why}");
            assert!(false);
        }
    }
}
