// ============================================================================
// Plan item T6 — THE THREE CATEGORY VERBS THROUGH THE DAEMON.
//
// `proto` names them (`list-categories`, `list-unclassified`, `add-category`,
// appended to the command table at positions 10, 11 and 12 — decision D32), and
// `core/src/protocol/{analysis_work,refine_work}.rs` runs them: the two listing
// verbs answer ONE `result` each with a table payload (decision D32's
// `analysis_host::json_of_table` shape), and the append verb writes the ONE row
// it adds to `categories.csv` (decision D28: the file is never rewritten, only
// appended). What THIS file pins is all three across a PROCESS boundary: a real
// daemon child (`CARGO_BIN_EXE_phin-core`, the spawn seam's executable AS DATA),
// a real TCP session behind a real handshake, and real store files under a
// scratch data directory. `add-category`'s refusal path is pinned HERE too
// because writing NOTHING to the store is what the review focus of the task
// asks about, and it is only checkable against the daemon's own view of the
// tree.
//
// WHY the daemon SEEDS the category tree instead of the fixture copying it:
// T2 made `main.rs` seed `categories.csv` from
// `analyse_categories::STARTER_CATEGORIES` when the file is ABSENT, and the
// `list-categories` payload is the FILE, so this scenario copies ONLY
// `transactions.csv` of the READ-ONLY `testdata/` fixtures (`plan.md:20-21` and
// the fixtures' own `README.md` forbid writing there) and reads back the tree
// the daemon seeded for itself. That is also what makes the append half of the
// scenario honest: the starter tree is the tree a real fresh store has, and
// `leisure` is a root of it.
//
// Scratch dirs live under the MODULE-PRIVATE parent
// `test-scratch-category-commands-lifecycle` (the pattern of
// `technical/view.rs` and `tests/import_lifecycle.rs`: no shared parent, so no
// test's cleanup can delete another module's tree), AND below the PER-PROCESS
// segment `p<pid>` under that parent (GitHub issue #11, the pattern of
// `core/src/technical/fs_atomic.rs`): two concurrent `cargo test --workspace`
// runs share even the module-private parent, so the process id is what no other
// run can name or remove. EVERY wait is BOUNDED — a socket deadline on every
// read, a budgeted `try_wait` poll on every child — and `teardown` runs on EVERY
// path, so no daemon child outlives its test and no scratch dir is left behind.
// ============================================================================

use std::io::BufRead;
use std::io::BufReader;
use std::io::Write;
use std::net::TcpStream;
use std::path::PathBuf;

use core::domain::category;
use core::domain::classify::Classification;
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
use serde_json::Value;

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
}

#[cfg(test)]
fn scratch_parent() -> PathBuf {
    return PathBuf::from("test-scratch-category-commands-lifecycle");
}

#[cfg(test)]
fn scratch_root() -> PathBuf {
    // The scratch ROOT of one test PROCESS: `test-scratch-category-commands-
    // lifecycle/p<process id>` — see the file header for WHY the process segment
    // exists (GitHub issue #11).
    return scratch_parent().join(format!("p{}", std::process::id()));
}

/// The scratch MACHINERY of this module — its OWN copy, like every other
/// module's, so no module's test setup depends on another module's file: a
/// DEAD-PID SWEEP of the scratch parent plus a creation that is ROBUST and, if
/// it cannot be made robust, FAILS LOUD. Both exist because of the flake the
/// cycle-2 review reproduced under genuinely concurrent `cargo test
/// --workspace` runs of GitHub issue #11.

/// How many times [`create_scratch_dir`] tries to build its directory, and how
/// many milliseconds it waits between two attempts. The retry SHAPE is the one
/// `transport_cfg.rs`'s `scratch_dir` proved against the parent-level race of
/// the review of plan item 3.6b; the VERIFICATION of the leaf after every
/// attempt and the fail-loud at the end are what the cycle-2 review of GitHub
/// issue #11 added. FIVE attempts BOUND the loop so a genuine failure cannot
/// spin, and the sleep sits ONLY between two attempts.
#[cfg(test)]
const SCRATCH_CREATE_ATTEMPTS: u64 = 5;

/// Milliseconds [`create_scratch_dir`] waits before it retries.
#[cfg(test)]
const SCRATCH_CREATE_SLEEP_MS: u64 = 20;

/// Sweep this module's scratch PARENT down to the `p<pid>` segments of
/// processes that are GONE (GitHub issue #11, cycle-2 review). A run that
/// crashed or was killed never runs its own cleanup, so its whole segment stays
/// below the parent forever and the hygiene gate (`find . -name
/// 'test-scratch*'` reads EMPTY) remains broken until someone deletes the
/// residue by hand. The sweep therefore runs at the entry of EVERY creation of
/// this module. It removes NOTHING but an entry whose WHOLE name is `p<digits>`
/// whose `/proc/<pid>` entry is gone — read IMMEDIATELY before the removal, so
/// the segment of a LIVE process (another concurrent `cargo test` run of this
/// workspace, or this very process's own segment) is never reachable. If
/// `/proc` cannot be read at all, liveness cannot be told and the sweep does
/// NOTHING rather than guess.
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
        // with NO entry ANY MORE counts as dead. The window in which the kernel
        // hands that exact pid NUMBER to a new process between this check and
        // the removal cannot be closed from user space and is inherited by any
        // pid-based sweep on Linux — which is exactly why this sweep is a
        // HYGIENE mechanism (reclaiming crash residue) and NEVER something a
        // test's correctness depends on.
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
/// failed its own read-back. `create_dir_all` RECREATES the missing segments, so
/// ONE MORE ATTEMPT succeeds; at most [`SCRATCH_CREATE_ATTEMPTS`] attempts BOUND
/// the loop, [`SCRATCH_CREATE_SLEEP_MS`] milliseconds separate them, the leaf is
/// CHECKED after every attempt, and a leaf still missing at the end PANICS
/// naming the directory — so no test of this module can run against a scratch
/// directory that is not there.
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
        "cannot create the category-commands lifecycle test scratch directory after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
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
    // The process segment first (a sibling test still running keeps it non-empty
    // and the removal is simply REFUSED) — then the EMPTY parent goes too, best
    // effort.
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
    // A port NO listener holds, ASKED OF THE OS (`bind` on the ephemeral port
    // `0`, read back with `TcpListener::local_addr`): the OS never hands the
    // same number to two concurrent probes, which the old fixed-BASE scan (base
    // 42001) could NOT promise — TWO concurrent runs (GitHub issue #11) probed
    // the SAME base and could grab one port between a run's probe and its
    // daemon's bind. The probe listener DROPS here, releasing the port for the
    // caller's daemon to bind (the pattern of `transport.rs` and
    // `cli/tests/cli_lifecycle.rs`).
    // The probe is REPEATED until it names a port that is NOT the documented
    // default: transport_cfg::DEFAULT_PORT (47623) sits INSIDE this host's
    // ephemeral range, which its own `ip_local_port_range` reads as
    // 32768-60999, so an OS-assigned port CAN land on the very port
    // `data-files.md` fixes. THE SAME EXCLUSION `transport.rs`'s own `free_port`
    // applies (`port != DEFAULT_PORT`, the retry loop of that module): the probe
    // runs again while it names the default. The probe listener is DROPPED
    // before the next attempt either way, and the loop is BOUNDED — a host that
    // keeps handing out the default port is reported by the caller's own bind,
    // not spun on here.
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
                    // The probe listener DROPS here, releasing the port for the
                    // caller's daemon to bind.
                    drop(listener);
                    if last != transport_cfg::DEFAULT_PORT {
                        return last;
                    }
                }
            },
        }
        tries += 1;
    }
    // BOUNDED, as every wait of these tests is: the port of the LAST probe is
    // handed to the caller, whose own bind reports what is wrong.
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
/// `main.rs`'s `daemon_settings` AGREES on every flag), and the readiness signal
/// is the daemon's OWN `state/core.lock`, polled through the transport's OWN
/// `read_lock`. The poll is BOUNDED: a child that never came up hands back an
/// empty nonce, and every caller asserts on it.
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
/// teardown never LOSES it, which is what makes a failing assertion still clean
/// up.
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

/// Copy the ONE store file the scenario needs into the daemon's data directory:
/// `transactions.csv` of the READ-ONLY `testdata/` fixtures. `categories.csv` is
/// deliberately NOT copied — the daemon's OWN seeding (T2) is what writes it,
/// and `list-categories` lists the FILE, so the scenario then pins the seed
/// against the wire. `false` when the copy failed, which every caller asserts
/// on.
#[cfg(test)]
fn copy_transactions(fixtures: &PathBuf, dir: &PathBuf) -> bool {
    let held = match std::fs::read(&fixtures.join("transactions.csv")) {
        Err(_) => {
            return false;
        }
        Ok(held) => held,
    };
    match std::fs::write(&dir.join("transactions.csv"), &held) {
        Err(_) => {
            return false;
        }
        Ok(_) => {}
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

/// Read events into `gathered` until the ONE terminal event of a command
/// (`result`/`error`/`cancelled`) lands.
#[cfg(test)]
fn read_until_terminal(session: &mut Session, gathered: &mut Vec<Event>) -> bool {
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
                gathered.push(event);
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

/// Write ONE command and read back exactly ITS OWN events: every command of the
/// scenario asks for one answer, so the events of the previous command are never
/// mixed into the next assertion. `None` when the answer never landed (the
/// session died or the read deadline passed — both BOUNDED failures).
#[cfg(test)]
fn ask(session: &mut Session, command: Command) -> Option<Vec<Event>> {
    if !write_frame(&mut session.writer, &frame_of(command)) {
        return None;
    }
    let mut gathered = Vec::<Event>::new();
    if !read_until_terminal(session, &mut gathered) {
        return None;
    }
    return Some(gathered);
}

/// The `event` names of one answer, in order.
#[cfg(test)]
fn kinds_of(events: &Vec<Event>) -> Vec<String> {
    let mut names = Vec::<String>::new();
    for index in 0..events.len() {
        names.push(event_kind(&events[index]).to_string());
    }
    return names;
}

/// The `level` of every `log` event of one answer, in order.
#[cfg(test)]
fn levels_of(events: &Vec<Event>) -> Vec<String> {
    let mut levels = Vec::<String>::new();
    for event in events.iter() {
        match event {
            Event::Log(level, _) => levels.push(level.to_string()),
            _ => {}
        }
    }
    return levels;
}

/// The text of every `log` event of one answer, joined for a `contains` check.
#[cfg(test)]
fn log_texts(events: &Vec<Event>) -> String {
    let mut joined = String::new();
    for event in events.iter() {
        match event {
            Event::Log(_, text) => {
                joined.push_str(text);
                joined.push('\n');
            }
            _ => {}
        }
    }
    return joined;
}

/// The `code` of the FIRST `error` event of one answer, empty when it wrote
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

/// The text of the FIRST `error` event of one answer, empty when it wrote none.
#[cfg(test)]
fn error_text_of(events: &Vec<Event>) -> String {
    for event in events.iter() {
        match event {
            Event::Error(_, _, text) => {
                return text.to_string();
            }
            _ => {}
        }
    }
    return String::new();
}

/// The `cmd` field of the LAST terminal event of one answer, empty when it names
/// none.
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

/// The payload key `key` of the ONE `result` event of one answer, read as text;
/// `None` when no result carries it as text.
#[cfg(test)]
fn text_of(events: &Vec<Event>, key: &str) -> Option<String> {
    for event in events.iter() {
        match event {
            Event::Result(_, payload) => match payload.get(key) {
                None => {}
                Some(held) => match held.as_str() {
                    None => {}
                    Some(one) => {
                        return Some(one.to_string());
                    }
                },
            },
            _ => {}
        }
    }
    return None;
}

/// The wire payload's ONE table of a listing verb, as `(name, columns,
/// column_types, rows-as-text)`: the `analysis_host::json_of_table` shape of
/// decision D32 is read through JSON, never through a Rust struct, so this pins
/// what an INTERFACE on the other side of the socket sees. A missing or extra
/// table is a failure, and so is a cell that is not text.
#[cfg(test)]
fn one_table(
    events: &Vec<Event>,
) -> Result<(String, Vec<String>, Vec<String>, Vec<Vec<String>>), String> {
    let payload = match events.last() {
        None => {
            return Err("the answer wrote no event at all".to_string());
        }
        Some(Event::Result(_, held)) => held,
        Some(other) => {
            return Err(format!(
                "the answer ended with a {} event, so it carries no table",
                event_kind(other)
            ));
        }
    };
    let shown = serde_json::Value::Object(payload.clone()).to_string();
    let tables = match payload.get("tables") {
        None => {
            return Err(format!("the result payload carries no tables key: {shown}"));
        }
        Some(Value::Array(given)) => given.to_vec(),
        Some(held) => {
            return Err(format!(
                "the result payload's tables is not an array: {held}"
            ));
        }
    };
    if tables.len() != 1 {
        return Err(format!(
            "the result payload carries {} tables, expected exactly 1",
            tables.len()
        ));
    }
    let table = &tables[0];
    let name = match table.get("name") {
        Some(Value::String(one)) => one.to_string(),
        _ => {
            return Err(format!("the wire table names no table: {table}"));
        }
    };
    let mut columns = Vec::<String>::new();
    match table.get("columns") {
        Some(Value::Array(given)) => {
            for held in given.iter() {
                match held.as_str() {
                    None => {
                        return Err(format!(
                            "a column name of the wire table is not text: {table}"
                        ));
                    }
                    Some(one) => columns.push(one.to_string()),
                }
            }
        }
        _ => {
            return Err(format!("the wire table carries no columns array: {table}"));
        }
    };
    let mut column_types = Vec::<String>::new();
    match table.get("column_types") {
        Some(Value::Array(given)) => {
            for held in given.iter() {
                match held.as_str() {
                    None => {
                        return Err(format!(
                            "a column type of the wire table is not text: {table}"
                        ));
                    }
                    Some(one) => column_types.push(one.to_string()),
                }
            }
        }
        _ => {
            return Err(format!(
                "the wire table carries no column_types array: {table}"
            ));
        }
    };
    let mut rows = Vec::<Vec<String>>::new();
    match table.get("rows") {
        Some(Value::Array(given)) => {
            for given_row in given.iter() {
                match given_row {
                    Value::Array(cells) => {
                        let mut rendered = Vec::<String>::new();
                        for cell in cells.iter() {
                            // A TEXT cell is handed back bare; any other cell
                            // (the `money` column of the doc is a NUMBER) is
                            // handed back as its JSON text, so a test can pin
                            // `-123456` and NOT `"-123456"`.
                            match cell.as_str() {
                                None => {
                                    rendered.push(cell.to_string());
                                }
                                Some(one) => rendered.push(one.to_string()),
                            }
                        }
                        rows.push(rendered);
                    }
                    _ => {
                        return Err(format!(
                            "a wire row of the table is not an array: {given_row}"
                        ));
                    }
                }
            }
        }
        None => {
            return Err(format!("the wire table carries no rows array: {table}"));
        }
        Some(given) => {
            return Err(format!("a wire row of the table is not an array: {given}"));
        }
    };
    return Ok((name, columns, column_types, rows));
}

/// The payload key `key` of the ONE `result` event of one answer, read as a
/// number; `-1` when no result carries it as a number (a missing key is a
/// failure to find, never a zero).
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

/// The transactions the daemon's data directory holds, read through the store's
/// OWN reader.
#[cfg(test)]
fn stored_rows(dir: &PathBuf) -> Vec<core::domain::transaction::Transaction> {
    let (rows, _) = store_transactions::read(&read_text(&dir.join("transactions.csv")));
    return rows;
}

/// The `(parent, name)` pairs of `categories.csv` as the store's OWN reader sees
/// them, in FILE order — the same order `run_list_categories` promises on the
/// wire. The comment lines the seeding writes are NOT rows and never reach the
/// wire.
#[cfg(test)]
fn file_category_rows(dir: &PathBuf) -> Vec<Vec<String>> {
    let (lines, rows, errors) =
        store_sidefiles::read_categories(&read_text(&dir.join("categories.csv")));
    if errors.len() != 0 {
        println!("categories.csv does not read clean: {errors:?} ({lines:?})");
    }
    let mut rendered = Vec::<Vec<String>>::new();
    for row in rows.iter() {
        rendered.push(vec![row.parent().to_string(), row.name().to_string()]);
    }
    return rendered;
}

/// The `(parent, name)` pairs of the starter tree T2 seeds, in the order the
/// seeded TEXT writes them (comments and blank lines are not rows).
#[cfg(test)]
fn starter_rows() -> Vec<Vec<String>> {
    let mut rendered = Vec::<Vec<String>>::new();
    for line in analyse_categories::STARTER_CATEGORIES.split('\n') {
        if line.len() == 0 || line.starts_with('#') {
            continue;
        }
        let mut pair = Vec::<String>::new();
        for field in line.split(';') {
            pair.push(field.to_string());
        }
        if pair.len() != 2 {
            continue;
        }
        rendered.push(pair);
    }
    return rendered;
}

/// The ids of the store's rows the CURRENT view leaves `unknown`, in the order
/// the wire table promises: `date` first, then `id`. `read_view` is the
/// rules-and-overrides view (no classifier is configured in this data
/// directory — D17 makes an absent `classifier.model` mean off), which is what
/// the scenario needs: the listing must be exactly the rows the tree cannot
/// place.
#[cfg(test)]
fn unknown_ids_in_order(dir: &PathBuf) -> Vec<String> {
    let read = view::read_view(dir);
    let mut held: Vec<(String, String)> = Vec::new();
    for entry in read.entries.iter() {
        match &entry.category {
            Classification::Category(_) => {}
            Classification::Unknown => {
                held.push((
                    entry.transaction.date.to_string(),
                    entry.transaction.id.to_string(),
                ));
            }
        }
    }
    // The pair already IS `(date, id)`, so the plain ordering of the pairs is the
    // order the wire table promises: date first, then id.
    held.sort();
    let mut ids = Vec::<String>::new();
    for (_, id) in held.into_iter() {
        ids.push(id);
    }
    return ids;
}

/// The whole rendered row of the store's OWN view for one id, in the order the
/// wire columns name: `id`, `date`, `amount` as its NUMBER text, `currency`,
/// `description`, `counterparty`.
#[cfg(test)]
fn expected_row(dir: &PathBuf, id: &str) -> Vec<String> {
    let read = view::read_view(dir);
    for entry in read.entries.iter() {
        if entry.transaction.id != id {
            continue;
        }
        let transaction = &entry.transaction;
        return vec![
            transaction.id.to_string(),
            transaction.date.to_string(),
            format!("{}", transaction.money.amount),
            transaction.money.currency.to_string(),
            transaction.description.to_string(),
            transaction.counterparty.to_string(),
        ];
    }
    return Vec::<String>::new();
}

/// The year the copied store's FIRST row falls in, `""` when it names none (the
/// `--year` filter of the wire verb is checked against the store, never against
/// a hardcoded year, so a regenerated fixture cannot silently break the test).
#[cfg(test)]
fn first_stored_year(dir: &PathBuf) -> String {
    let rows = stored_rows(dir);
    let date = match rows.first() {
        None => {
            return String::new();
        }
        Some(held) => held.date.to_string(),
    };
    return date.chars().take(4).collect::<String>();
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

/// The id of the FIRST row of the copied store, `""` when it names none (every
/// caller asserts on it). Learning a rule needs a description that shares a
/// leading token run with at least one other row of the store (the
/// `UniqueDescription` refusal of `domain::learn`), and the first fixture row is
/// the row the `set-category` test of `tests/set_category_lifecycle.rs` shows
/// shares its description with three siblings.
#[cfg(test)]
fn first_stored_id(dir: &PathBuf) -> String {
    let rows = stored_rows(dir);
    match rows.first() {
        None => {
            return String::new();
        }
        Some(held) => {
            return held.id.to_string();
        }
    }
}

// ----------------------------------------------------------------------------
// The scenario, one function so that the teardown below runs what it must
// whether the scenario passed or failed.
// ----------------------------------------------------------------------------

/// The THREE category verbs THROUGH THE DAEMON, in the order the GUI needs them:
/// the tree the store has, the rows the tree cannot place, the new node appended
/// to the tree, and — after the correction that uses it — the listing WITHOUT
/// the row it placed. Every refusal writes NOTHING, which is the review focus of
/// the task, and every answer carries exactly ONE terminal event.
#[cfg(test)]
fn scenario_category_commands(dir: &PathBuf, daemon: &mut DaemonChild) -> Option<String> {
    let fixtures = fixture_dir();
    if fixtures.to_string_lossy().len() == 0 {
        return Some("the read-only testdata/ fixture directory was not findable".to_string());
    }
    if !copy_transactions(&fixtures, dir) {
        return Some(
            "the fixture transactions.csv could not be copied into the data directory".to_string(),
        );
    }
    let host = daemon.host.to_string();
    let port = daemon.port;
    let nonce = daemon.nonce.to_string();
    if nonce.len() != 16 {
        return Some("the daemon child never wrote its lock file".to_string());
    }
    // (0) THE SEED the daemon runs for itself (T2): a fresh data directory has
    // no `categories.csv`, and the startup seeding writes the starter tree. The
    // scenario copied ONLY `transactions.csv`, so anything the file holds came
    // from the daemon.
    let categories_path = dir.join("categories.csv");
    if !exists(&categories_path) {
        return Some("the daemon seeded no categories.csv into its own data directory".to_string());
    }
    let mut session = match handshaked_session(&host, port, &nonce) {
        None => {
            return Some(
                "the handshake of the session did not answer with the nonce echoed".to_string(),
            );
        }
        Some(held) => held,
    };

    // (1) `list-categories` — the tree AS THE FILE, in file order, one result and
    // no progress line (a payload-only command, the shape `list-analyses` pins).
    let events = match ask(&mut session, Command::ListCategories) {
        None => {
            return Some("the list-categories answer never reached its terminal event".to_string());
        }
        Some(held) => held,
    };
    let names = kinds_of(&events);
    if names != vec![String::from("result")] {
        return Some(format!(
            "list-categories wrote {names:?}, expected exactly one result (code [{}])",
            error_code_of(&events)
        ));
    }
    if terminal_cmd(&events) != "list-categories".to_string() {
        return Some(format!(
            "the terminal event of list-categories did not name the verb: {:?}",
            terminal_cmd(&events)
        ));
    }
    let (table, columns, column_types, rows) = match one_table(&events) {
        Err(why) => {
            return Some(format!("the list-categories payload is wrong: {why}"));
        }
        Ok(held) => held,
    };
    if table != "categories".to_string() {
        return Some(format!(
            "the list-categories table is named [{table}], expected [categories]"
        ));
    }
    if columns != vec![String::from("parent"), String::from("name")] {
        return Some(format!(
            "the list-categories columns are {columns:?}, expected [parent, name]"
        ));
    }
    if column_types != vec![String::from("text"), String::from("text")] {
        return Some(format!(
            "the list-categories column types are {column_types:?}, expected [text, text]"
        ));
    }
    // The wire rows ARE the file's rows, in file order — the rule of
    // `data-fileS.md` for that column, and the reason the listing reads the FILE
    // and not the derived tree.
    let file_rows = file_category_rows(&dir);
    if rows != file_rows {
        return Some(format!(
            "the list-categories wire rows {rows:?} are not the rows of categories.csv in file order {file_rows:?}"
        ));
    }
    let starter = starter_rows();
    if rows != starter {
        return Some(format!(
            "the seeded categories.csv {rows:?} is not the starter tree T2 seeds {starter:?}"
        ));
    }
    // `leisure` is a root of that tree and `chores` is not anywhere in it: the
    // append of the scenario's SECOND half asks for exactly that pair.
    let (tree, complaints) = analyse_categories::category_tree_at(dir);
    if complaints.len() != 0 {
        return Some(format!(
            "the seeded categories.csv brings complaints: {complaints:?}"
        ));
    }
    if !category::is_valid(&tree, "leisure") {
        return Some("the seeded tree names no [leisure] root to append under".to_string());
    }
    if category::is_valid(&tree, "leisure:chores") {
        return Some("the seeded tree already names [leisure:chores]".to_string());
    }

    // (2) `list-unclassified` with NO classifier configured: exactly the rows
    // the rules and overrides leave unknown, in date-then-id order, under the
    // pinned columns and column types (the amount of a `money` column travels as
    // a NUMBER, which the rendering of the helper pins).
    let events = match ask(&mut session, Command::ListUnclassified(None)) {
        None => {
            return Some(
                "the list-unclassified answer never reached its terminal event".to_string(),
            );
        }
        Some(held) => held,
    };
    let names = kinds_of(&events);
    if names != vec![String::from("result")] {
        return Some(format!(
            "list-unclassified wrote {names:?}, expected exactly one result (code [{}])",
            error_code_of(&events)
        ));
    }
    if terminal_cmd(&events) != "list-unclassified".to_string() {
        return Some(format!(
            "the terminal event of list-unclassified did not name the verb: {:?}",
            terminal_cmd(&events)
        ));
    }
    let (table, columns, column_types, rows) = match one_table(&events) {
        Err(why) => {
            return Some(format!("the list-unclassified payload is wrong: {why}"));
        }
        Ok(held) => held,
    };
    if table != "unclassified".to_string() {
        return Some(format!(
            "the list-unclassified table is named [{table}], expected [unclassified]"
        ));
    }
    if columns
        != vec![
            String::from("id"),
            String::from("date"),
            String::from("amount"),
            String::from("currency"),
            String::from("description"),
            String::from("counterparty"),
        ]
    {
        return Some(format!("the list-unclassified columns are {columns:?}"));
    }
    if column_types
        != vec![
            String::from("text"),
            String::from("date"),
            String::from("money"),
            String::from("text"),
            String::from("text"),
            String::from("text"),
        ]
    {
        return Some(format!(
            "the list-unclassified column types are {column_types:?}"
        ));
    }
    let wire_ids: Vec<String> = rows.iter().map(|row| row[0].to_string()).collect();
    let listed = unknown_ids_in_order(dir);
    if wire_ids != listed {
        return Some(format!(
            "the list-unclassified wire ids {wire_ids:?} are not the unknown rows of the store's own view {listed:?}"
        ));
    }
    if wire_ids.len() == 0 {
        return Some(
            "the copied store leaves no row unknown: the listing is empty for the wrong reason"
                .to_string(),
        );
    }
    // Without a `rules/` directory, an `overrides.csv` or a classifier, EVERY
    // row of the store is unclassified (the starter tree is a display tree, not
    // a rule set — decision D11).
    if wire_ids.len() != stored_rows(dir).len() {
        return Some(format!(
            "the listing holds {} of the store's {} rows",
            wire_ids.len(),
            stored_rows(dir).len()
        ));
    }
    for row in rows.iter() {
        let id = row[0].to_string();
        let wanted = expected_row(dir, &id);
        if *row != wanted {
            return Some(format!(
                "the wire row for {id} is {row:?}, expected {wanted:?}"
            ));
        }
    }

    // (3) `add-category chores leisure`: ONE result naming the node as a path,
    // and the file BYTE-APPENDED below the bytes it already had (D28: the file
    // is never rewritten).
    let before = read_text(&categories_path);
    let events = match ask(
        &mut session,
        Command::AddCategory("chores".to_string(), Some("leisure".to_string())),
    ) {
        None => {
            return Some("the add-category answer never reached its terminal event".to_string());
        }
        Some(held) => held,
    };
    let names = kinds_of(&events);
    if names != vec![String::from("result")] {
        return Some(format!(
            "add-category wrote {names:?}, expected exactly one result (code [{}]: {})",
            error_code_of(&events),
            error_text_of(&events)
        ));
    }
    if terminal_cmd(&events) != "add-category".to_string() {
        return Some(format!(
            "the terminal event of add-category did not name the verb: {:?}",
            terminal_cmd(&events)
        ));
    }
    match text_of(&events, "category") {
        None => {
            return Some("the add-category result carries no category key".to_string());
        }
        Some(one) => {
            if one != "leisure:chores".to_string() {
                return Some(format!(
                    "the add-category result names [{one}], expected [leisure:chores]"
                ));
            }
        }
    }
    let after = read_text(&categories_path);
    if !after.starts_with(&before) {
        return Some("the append rewrote the bytes categories.csv already held".to_string());
    }
    if !after.ends_with("leisure;chores\n") {
        return Some(format!(
            "categories.csv does not end with the appended [leisure;chores] row: {after:?}"
        ));
    }
    // The tree the DAEMON validates against the NEXT command is the tree the row
    // built — which is what makes the `set-category` below possible at all.
    let written = after.to_string();
    let (tree, complaints) = analyse_categories::category_tree_at(dir);
    if complaints.len() != 0 {
        return Some(format!(
            "categories.csv with the appended row brings complaints: {complaints:?}"
        ));
    }
    if !category::is_valid(&tree, "leisure:chores") {
        return Some("the appended node is not a node of the reloaded tree".to_string());
    }

    // (4) The SAME append again: the exact row is already in the file, so nothing
    // is written, ONE warn log says so, and the answer is still the documented
    // success (the idempotence of `store_sidefiles::append_category`).
    let events = match ask(
        &mut session,
        Command::AddCategory("chores".to_string(), Some("leisure".to_string())),
    ) {
        None => {
            return Some(
                "the repeated add-category answer never reached its terminal event".to_string(),
            );
        }
        Some(held) => held,
    };
    let names = kinds_of(&events);
    if names != vec![String::from("log"), String::from("result")] {
        return Some(format!(
            "the repeated add-category wrote {names:?}, expected one warn log and one result (code [{}]: {})",
            error_code_of(&events),
            error_text_of(&events)
        ));
    }
    if levels_of(&events) != vec![String::from("warn")] {
        return Some(format!(
            "the repeated add-category logged {:#?}, expected exactly one warn line",
            levels_of(&events)
        ));
    }
    match text_of(&events, "category") {
        None => {
            return Some("the repeated add-category result carries no category key".to_string());
        }
        Some(one) => {
            if one != "leisure:chores".to_string() {
                return Some(format!("the repeated add-category result names [{one}]"));
            }
        }
    }
    if read_text(&categories_path) != written {
        return Some("the repeated add-category wrote a second copy of the row".to_string());
    }

    // (5) EVERY refusal of the verb writes NOTHING to the store and names what
    // is wrong in its own code: a name the tree already holds under ANOTHER
    // parent is an `invalid-parameter` (node names address a node through the
    // `parent` column alone, so a clash is ambiguous), a parent the tree does
    // not name is `unknown-category` with the candidates of the domain's own
    // validation, and a name no `parent;name` line can hold — the reserved
    // `unknown`, or one carrying the column or path separator — is
    // `invalid-parameter` too.
    let refusals: Vec<(Command, String, Vec<String>)> = vec![
        (
            Command::AddCategory("rent".to_string(), Some("leisure".to_string())),
            "invalid-parameter".to_string(),
            vec!["rent".to_string(), "already exists".to_string()],
        ),
        (
            Command::AddCategory("cinema".to_string(), Some("nosuchparent".to_string())),
            "unknown-category".to_string(),
            vec!["nosuchparent".to_string(), "leisure".to_string()],
        ),
        (
            Command::AddCategory("unknown".to_string(), None),
            "invalid-parameter".to_string(),
            vec!["unknown".to_string()],
        ),
        (
            Command::AddCategory("x:y".to_string(), None),
            "invalid-parameter".to_string(),
            vec!["x:y".to_string()],
        ),
        (
            Command::AddCategory("bad;name".to_string(), None),
            "invalid-parameter".to_string(),
            vec!["bad;name".to_string()],
        ),
    ];
    for case in refusals.into_iter() {
        let (command, code, needles) = case;
        let events = match ask(&mut session, command) {
            None => {
                return Some("a refusal answer never reached its terminal event".to_string());
            }
            Some(held) => held,
        };
        let names = kinds_of(&events);
        if names != vec![String::from("error")] {
            return Some(format!(
                "a refusal wrote {names:?}, expected exactly one error"
            ));
        }
        if error_code_of(&events) != code {
            return Some(format!(
                "the refusal wrote code [{}], expected [{code}]: {}",
                error_code_of(&events),
                error_text_of(&events)
            ));
        }
        let said = format!("{} / {}", error_text_of(&events), log_texts(&events));
        for needle in needles.iter() {
            if !said.contains(&needle.to_string()) {
                return Some(format!(
                    "the refusal text [{said}] does not name [{needle}]"
                ));
            }
        }
        if read_text(&categories_path) != written {
            return Some(format!("the refusal [{code}] wrote to categories.csv"));
        }
    }

    // (6) `set-category` with the NEW node: the correction is the reason the
    // append exists (issue #16's prompt flow), and a fresh tree read per command
    // is what makes the new path VALID here. The rule the correction teaches
    // reaches BEYOND its seed (that is what the `affected` counter counts), so
    // the listing below shrinks by more than one row and is pinned against the
    // store's own view rather than against a row count.
    let id = first_stored_id(dir);
    if id.len() == 0 {
        return Some("the copied store names no transaction at all".to_string());
    }
    if category_in_view(dir, &id).len() != 0 {
        return Some(format!(
            "{id} already carries a category before the correction"
        ));
    }
    let events = match ask(
        &mut session,
        Command::SetCategory(
            id.to_string(),
            "leisure:chores".to_string(),
            "user".to_string(),
        ),
    ) {
        None => {
            return Some("the set-category answer never reached its terminal event".to_string());
        }
        Some(held) => held,
    };
    let names = kinds_of(&events);
    if names.last() != Some(&String::from("result")) {
        return Some(format!(
            "set-category did not end with a result: {names:?} (code [{}]: {})",
            error_code_of(&events),
            error_text_of(&events)
        ));
    }
    if counter_of(&events, "affected") < 1 {
        return Some(format!(
            "set-category reported affected {}, below 1",
            counter_of(&events, "affected")
        ));
    }
    if category_in_view(dir, &id) != "leisure:chores".to_string() {
        return Some(format!(
            "the view classifies {id} as [{}], expected [leisure:chores]",
            category_in_view(dir, &id)
        ));
    }

    // (7) The listing WITHOUT the corrected row: the correction left the table,
    // and the table is still exactly what the store's own view calls unknown.
    let events = match ask(&mut session, Command::ListUnclassified(None)) {
        None => {
            return Some(
                "the second list-unclassified answer never reached its terminal event".to_string(),
            );
        }
        Some(held) => held,
    };
    let names = kinds_of(&events);
    if names != vec![String::from("result")] {
        return Some(format!(
            "the second list-unclassified wrote {names:?}, expected exactly one result (code [{}])",
            error_code_of(&events)
        ));
    }
    let (_table, _columns, _types, rows) = match one_table(&events) {
        Err(why) => {
            return Some(format!(
                "the second list-unclassified payload is wrong: {why}"
            ));
        }
        Ok(held) => held,
    };
    let wire_ids: Vec<String> = rows.iter().map(|row| row[0].to_string()).collect();
    if wire_ids.contains(&id.to_string()) {
        return Some(format!(
            "{id} is still listed as unclassified after its correction"
        ));
    }
    if wire_ids != unknown_ids_in_order(dir) {
        return Some(format!(
            "the corrected listing {wire_ids:?} is not the unknown rows of the store's own view {:?}",
            unknown_ids_in_order(dir)
        ));
    }
    if wire_ids.len() >= listed.len() {
        return Some(format!(
            "the corrected listing holds {} rows, not fewer than the {} before it",
            wire_ids.len(),
            listed.len()
        ));
    }

    // (8) The `year` filter of the verb: a year the store's FIRST row falls in
    // lists exactly the rows of that year, and a year that holds NONE is NOT an
    // error — one result, the header, no rows.
    let year = match first_stored_year(dir).parse::<i64>() {
        Err(_) => {
            return Some("the first row of the copied store carries no year".to_string());
        }
        Ok(number) => number,
    };
    let events = match ask(&mut session, Command::ListUnclassified(Some(year))) {
        None => {
            return Some(
                "the year-filtered list-unclassified answer never reached its terminal event"
                    .to_string(),
            );
        }
        Some(held) => held,
    };
    let names = kinds_of(&events);
    if names != vec![String::from("result")] {
        return Some(format!(
            "the year-filtered list-unclassified wrote {names:?}, expected exactly one result (code [{}])",
            error_code_of(&events)
        ));
    }
    let (table, _columns, _types, rows) = match one_table(&events) {
        Err(why) => {
            return Some(format!(
                "the year-filtered list-unclassified payload is wrong: {why}"
            ));
        }
        Ok(held) => held,
    };
    if table != "unclassified".to_string() {
        return Some(format!("the year-filtered table is named [{table}]"));
    }
    // The result echoes the `year` it was asked for (the doc's result line).
    match events.last() {
        Some(Event::Result(_, payload)) => match payload.get("year") {
            None => {
                return Some("the year-filtered result carries no year key".to_string());
            }
            Some(held) => {
                if held.as_i64() != Some(year) {
                    return Some(format!(
                        "the year-filtered result echoes {held}, expected {year}"
                    ));
                }
            }
        },
        _ => {
            return Some("the year-filtered result carries no payload at all".to_string());
        }
    }
    let filtered_ids: Vec<String> = rows.iter().map(|row| row[0].to_string()).collect();
    let prefix = format!("{year}-");
    let mut of_year = 0;
    for row in rows.iter() {
        if !row[1].starts_with(&prefix) {
            return Some(format!(
                "the year {year} lists a row dated {}, which is not in that year",
                row[1]
            ));
        }
        of_year += 1;
    }
    if of_year == 0 {
        return Some(format!(
            "the year {year} of the copied store lists no row at all"
        ));
    }
    // The filter is a SUBSET of the unfiltered listing, in the same order, and
    // it holds every row of that listing whose date falls in the year asked for
    // — computed from the store, never from a hardcoded year.
    let mut of_year_ids = Vec::<String>::new();
    for one in wire_ids.iter() {
        let rendered = expected_row(dir, one);
        if rendered.len() > 1 && rendered[1].starts_with(&prefix) {
            of_year_ids.push(one.to_string());
        }
    }
    if of_year_ids.len() == 0 {
        return Some(format!(
            "no unclassified row of the copied store falls in {year}"
        ));
    }
    if filtered_ids != of_year_ids {
        return Some(format!(
            "the year {year} listed {filtered_ids:?}, expected the subset {of_year_ids:?} of the unfiltered listing {wire_ids:?}"
        ));
    }
    let events = match ask(&mut session, Command::ListUnclassified(Some(1979))) {
        None => {
            return Some(
                "the empty-year list-unclassified answer never reached its terminal event"
                    .to_string(),
            );
        }
        Some(held) => held,
    };
    let names = kinds_of(&events);
    if names != vec![String::from("result")] {
        return Some(format!(
            "the empty-year list-unclassified wrote {names:?}, expected exactly one result (code [{}])",
            error_code_of(&events)
        ));
    }
    let (table, _columns, _types, rows) = match one_table(&events) {
        Err(why) => {
            return Some(format!(
                "the empty-year list-unclassified payload is wrong: {why}"
            ));
        }
        Ok(held) => held,
    };
    if table != "unclassified".to_string() || rows.len() != 0 {
        return Some(format!(
            "the year 1979 answered with the table [{table}] of {} rows, expected the header and no rows",
            rows.len()
        ));
    }

    // (9) `list-categories` again: the appended node is part of the tree the NEXT
    // listing reads, in the file order the append gives it (the last row).
    let events = match ask(&mut session, Command::ListCategories) {
        None => {
            return Some(
                "the second list-categories answer never reached its terminal event".to_string(),
            );
        }
        Some(held) => held,
    };
    let names = kinds_of(&events);
    if names != vec![String::from("result")] {
        return Some(format!(
            "the second list-categories wrote {names:?}, expected exactly one result (code [{}])",
            error_code_of(&events)
        ));
    }
    let (_table, _columns, _types, rows) = match one_table(&events) {
        Err(why) => {
            return Some(format!(
                "the second list-categories payload is wrong: {why}"
            ));
        }
        Ok(held) => held,
    };
    if rows != file_category_rows(&dir) {
        return Some(format!(
            "the second list-categories wire rows {rows:?} are not the rows of the appended file {rows:?}"
        ));
    }
    match rows.last() {
        None => {
            return Some("the second list-categories table holds no row at all".to_string());
        }
        Some(last) => {
            if *last != vec![String::from("leisure"), String::from("chores")] {
                return Some(format!(
                    "the last row of the listing is {last:?}, expected [leisure, chores]"
                ));
            }
        }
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
fn the_three_category_verbs_through_the_daemon_list_append_and_refuse() {
    // T6 through the real daemon of `main.rs`: the chain running there owns
    // `list-categories`, `list-unclassified` (AnalysisWork) and `add-category`
    // (RefineWork) now, so the three verbs are no longer refused with the `io`
    // code of `interpret::WiredNowhere` — and the store side of the append
    // (categories.csv byte-appended, refusals writing nothing) holds.
    let dir =
        scratch("the_three_category_verbs_through_the_daemon_list_append_and_refuse".to_string());
    let port = free_port();
    let mut daemon = start_daemon(&dir, "127.0.0.1".to_string(), port, 30);
    let complaint = scenario_category_commands(&dir, &mut daemon);
    match teardown(&mut daemon, &dir, complaint, true) {
        None => {}
        Some(why) => {
            println!("{why}");
            assert!(false);
        }
    }
}
