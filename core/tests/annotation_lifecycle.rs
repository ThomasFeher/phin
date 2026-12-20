// ============================================================================
// Plan item 6.3 — `list-pending` + `confirm-annotation` THROUGH THE DAEMON
// (requirement R002, GitHub issue #9's dependency).
//
// `core/src/protocol/annotation_work.rs` wires the pair: `list-pending` folds
// `annotations.csv` by the append-only last-wins rule and lists the rows whose
// `ref` is EMPTY and whose confidence is exactly `link::CONF_PENDING`, and
// `confirm-annotation` replaces such a row through the replacement-append of
// `store_sidefiles::replace_annotation` (link -> target `ref` +
// `link::CONF_LINKED`; reject -> EMPTY `ref` + `link::CONF_ORPHAN`), the
// superseded row staying in the file. What THIS file pins is the pair across
// a PROCESS boundary: a real daemon child (`CARGO_BIN_EXE_phin-core`, the spawn
// seam's executable AS DATA), a real TCP session behind a real handshake, and
// real store files under a scratch data directory. That the chain of decision
// D5 (`RefineWork → AnnotationWork → AnalysisWork → ImportWork →
// interpret::WiredNowhere`) is what the DAEMON actually runs — both
// production sites of `core/src/main.rs` — is only checkable here.
//
// WHY the store is HAND-BUILT instead of copied from `testdata/`: no fixture
// produces a PENDING link (the issue #9 message links at once, and the other
// mail facts match nothing), so the pending row this scenario needs is built
// through `store_sidefiles::append_annotation` — the very helper the import
// path uses — and written to the scratch data directory. The fixtures stay
// READ-ONLY (`plan.md:20-21`, their own `README.md`) and untouched here.
//
// Scratch dirs live under the MODULE-PRIVATE parent
// `test-scratch-annotation-lifecycle` (the pattern of `view.rs`,
// `tests/import_lifecycle.rs` and `tests/set_category_lifecycle.rs`: no
// shared parent, so no test's cleanup can delete another module's tree), AND
// below the PER-PROCESS segment `p<pid>` under that parent (GitHub issue #11,
// the pattern of `core/src/technical/fs_atomic.rs`): two concurrent
// `cargo test --workspace` runs share even the module-private parent, so the
// process id is what no other run can name or remove. EVERY wait is BOUNDED
// — a socket deadline on every read, a budgeted `try_wait` poll on every
// child — and `teardown` runs on EVERY path, so no daemon child outlives its
// test and no scratch dir is left behind. The free ports are OS-chosen
// (`bind` on port `0`, read back), so no fixed base range can collide with
// the other lifecycle files' ports OR another concurrent run's probes.
// ============================================================================

use std::io::BufRead;
use std::io::BufReader;
use std::io::Write;
use std::net::TcpStream;
use std::path::PathBuf;

use core::domain::annotation::from_parts;
use core::technical::link;
use core::technical::store_sidefiles;
use core::technical::store_transactions;
use core::technical::transport;
use core::technical::transport_cfg;
use proto::codec::Message;
use proto::codec::decode_line;
use proto::codec::encode_frame;
use proto::command::Command;
use proto::command::ConfirmTarget;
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
    return PathBuf::from("test-scratch-annotation-lifecycle");
}

#[cfg(test)]
fn scratch_root() -> PathBuf {
    // The scratch ROOT of one test PROCESS: `test-scratch-annotation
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
        "cannot create the annotation lifecycle test scratch directory after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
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
    // fixed-BASE scan (base 42011) could NOT promise — TWO concurrent runs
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
/// transport's OWN `read_lock`. The poll is BOUNDED: a child that never came
/// up hands back an empty nonce, and every caller asserts on it.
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
/// politely after a `shutdown`, or KILLED as the failure path), the wait for
/// it stayed bounded, `state/core.lock` is gone when the scenario asked for
/// the documented exit, and the scratch dir is removed. `complaint` is the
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

/// The pending annotation id the scenario seeds, and the one transaction id
/// it confirms to: both built through the store's OWN append helpers, exactly
/// the way the import path builds the store, and written to the scratch data
/// directory — `annotations.csv` holds EXACTLY one pending row (empty ref,
/// confidence `link::CONF_PENDING`), and `transactions.csv` EXACTLY one row.
/// The annotation id is derived from the fixture text like the import's ids,
/// a stable content hash the daemon's fold must find.
#[cfg(test)]
const ANNOTATION_ID: &str = "ann0000iss9";

#[cfg(test)]
fn seed_store(dir: &PathBuf) -> String {
    let mut annotations = String::new();
    let pending = from_parts(
        ANNOTATION_ID.to_string(),
        "".to_string(),
        "PayPal payment to REWE MARKT 12".to_string(),
        "1x groceries".to_string(),
        "mail_paypal.mbox".to_string(),
        link::CONF_PENDING,
    );
    match store_sidefiles::append_annotation(&annotations, &pending) {
        Err(reason) => {
            panic!("the lifecycle fixture row is rejected: {reason:?}");
        }
        Ok(pair) => {
            annotations = pair.0;
        }
    }
    match std::fs::write(&dir.join("annotations.csv"), &annotations) {
        Err(reason) => {
            panic!("cannot write the lifecycle annotations fixture: {reason}");
        }
        Ok(_) => {}
    }
    let mut transactions = String::new();
    let row = match core::domain::transaction::from_stored(
        "lifecycletx1",
        "2024-01-03",
        -3999,
        "EUR",
        "REWE MARKT 12",
        "REWE MARKET",
        "bank_lifecycle.pdf",
    ) {
        Err(reason) => {
            panic!("the lifecycle transaction fixture is rejected: {reason:?}");
        }
        Ok(held) => held,
    };
    match store_transactions::append(&transactions, &row) {
        Err(reason) => {
            panic!("the lifecycle transaction row cannot be appended: {reason:?}");
        }
        Ok(pair) => {
            transactions = pair.0;
        }
    }
    match std::fs::write(&dir.join("transactions.csv"), &transactions) {
        Err(reason) => {
            panic!("cannot write the lifecycle transaction fixture: {reason}");
        }
        Ok(_) => {}
    }
    // The id the file ACTUALLY holds: `store_transactions::append` ignores the
    // id the row was built with and writes the derived content hash instead,
    // exactly like an import does.
    return core::technical::id::transaction_base_id(&row);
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

/// The `pending` list of the LAST `result` event of a session as
/// `(annotation, text, source, confidence)` tuples; an empty vec names an
/// empty list — and NEVER a missing key, which the caller cannot tell apart.
/// An entry without the pinned shape is a hard failure of THIS helper, so no
/// scenario can silently read an empty list off a malformed payload.
#[cfg(test)]
fn pending_last(events: &Vec<Event>) -> Option<Vec<(String, String, String, f64)>> {
    for index in (0..events.len()).rev() {
        match &events[index] {
            Event::Result(_, payload) => match payload.get("pending") {
                None => {
                    panic!("the result of list-pending carries no pending list: {payload:?}");
                }
                Some(serde_json::Value::Array(items)) => {
                    let mut held = Vec::<(String, String, String, f64)>::new();
                    for item in items.iter() {
                        match item.as_object() {
                            None => {
                                panic!("a pending entry is not an object: {item:?}");
                            }
                            Some(object) => {
                                let annotation = match object.get("annotation") {
                                    None => {
                                        panic!("a pending entry has no annotation: {object:?}");
                                    }
                                    Some(v) => v.as_str().unwrap_or_default().to_string(),
                                };
                                let text = match object.get("text") {
                                    None => {
                                        panic!("a pending entry has no text: {object:?}");
                                    }
                                    Some(v) => v.as_str().unwrap_or_default().to_string(),
                                };
                                let source = match object.get("source") {
                                    None => {
                                        panic!("a pending entry has no source: {object:?}");
                                    }
                                    Some(v) => v.as_str().unwrap_or_default().to_string(),
                                };
                                let confidence = match object.get("confidence") {
                                    None => {
                                        panic!("a pending entry has no confidence: {object:?}");
                                    }
                                    Some(v) => v.as_f64().unwrap_or_default(),
                                };
                                held.push((annotation, text, source, confidence));
                            }
                        }
                    }
                    return Some(held);
                }
                Some(other) => {
                    panic!("the pending payload of list-pending is not an array: {other:?}");
                }
            },
            _ => {}
        }
    }
    return None;
}

/// The `annotation`/`ref` pair of the LAST `result` event of a session.
#[cfg(test)]
fn confirm_pair_last(events: &Vec<Event>) -> (String, String) {
    for index in (0..events.len()).rev() {
        match &events[index] {
            Event::Result(_, payload) => {
                let annotation = match payload.get("annotation") {
                    None => String::new(),
                    Some(held) => held.as_str().unwrap_or_default().to_string(),
                };
                let held_ref = match payload.get("ref") {
                    None => String::new(),
                    Some(held) => held.as_str().unwrap_or_default().to_string(),
                };
                return (annotation, held_ref);
            }
            _ => {}
        }
    }
    return (String::new(), String::new());
}

// ----------------------------------------------------------------------------
// The scenario, one function so that the teardown below runs what it must
// whether the scenario passed or failed.
// ----------------------------------------------------------------------------

/// The R002 confirmation round trip THROUGH THE DAEMON: the pending row the
/// store holds is listed, the confirmation links it and answers `result`, and
/// re-listing shows NOTHING (the plan's acceptance, and the last-wins fold
/// doing its one job).
#[cfg(test)]
fn pending_lifecycle_check(dir: &PathBuf, daemon: &mut DaemonChild) -> Option<String> {
    let transaction_id = seed_store(dir);
    if transaction_id.len() == 0 {
        return Some("the store fixture names no transaction at all".to_string());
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
    // (1) `list-pending` over the wire: exactly the one pending row.
    if !write_frame(&mut session.writer, &frame_of(Command::ListPending)) {
        return Some("the list-pending line could not be written".to_string());
    }
    if !read_until_terminal(&mut session) {
        return Some(format!(
            "the list-pending never reached its terminal event, having read {:?}",
            kinds_of(&session.events)
        ));
    }
    if kinds_of(&session.events).last() != Some(&"result".to_string())
        || terminal_cmd(&session.events) != "list-pending".to_string()
    {
        return Some(format!(
            "the list-pending did not end with its result: {:?} (code [{}])",
            kinds_of(&session.events),
            error_code_of(&session.events)
        ));
    }
    let listed = match pending_last(&session.events) {
        None => {
            return Some("the list-pending result carries no pending key".to_string());
        }
        Some(held) => held,
    };
    if listed.len() != 1 {
        return Some(format!(
            "the pending list holds {:?}, expected exactly the seeded row",
            listed
        ));
    }
    if listed[0].0 != ANNOTATION_ID.to_string() {
        return Some(format!(
            "the pending entry names the annotation {}, expected {ANNOTATION_ID}",
            listed[0].0
        ));
    }
    if listed[0].1 != "PayPal payment to REWE MARKT 12".to_string()
        || listed[0].2 != "mail_paypal.mbox".to_string()
    {
        return Some(format!(
            "the pending entry names the wrong text/source: {:?}",
            listed[0]
        ));
    }
    if listed[0].3 != link::CONF_PENDING {
        return Some(format!(
            "the pending entry carries confidence {}, expected the pending {}",
            listed[0].3,
            link::CONF_PENDING
        ));
    }

    // (2) `confirm-annotation` of that annotation to that transaction.
    session.events.clear();
    let confirm = Command::ConfirmAnnotation(
        ANNOTATION_ID.to_string(),
        ConfirmTarget::Id(transaction_id.to_string()),
    );
    if !write_frame(&mut session.writer, &frame_of(confirm)) {
        return Some("the confirm-annotation line could not be written".to_string());
    }
    if !read_until_terminal(&mut session) {
        return Some(format!(
            "the confirm-annotation never reached its terminal event, having read {:?}",
            kinds_of(&session.events)
        ));
    }
    if kinds_of(&session.events).last() != Some(&"result".to_string())
        || terminal_cmd(&session.events) != "confirm-annotation".to_string()
    {
        return Some(format!(
            "the confirm-annotation did not end with its result: {:?} (code [{}])",
            kinds_of(&session.events),
            error_code_of(&session.events)
        ));
    }
    let (named_id, named_ref) = confirm_pair_last(&session.events);
    if named_id != ANNOTATION_ID.to_string() || named_ref != transaction_id {
        return Some(format!(
            "the confirm-annotation result names [{named_id}] -> [{named_ref}], expected [{ANNOTATION_ID}] -> [{}]",
            transaction_id
        ));
    }

    // (3) the store side: the replacement-append `confirm-annotation` wrote is
    // on file — the fold shows the linked row at the link confidence, and the
    // SUPERSEDED pending row stayed in the file (append-only, last wins).
    let (rows, errors) =
        store_sidefiles::read_annotations(&read_text(&dir.join("annotations.csv")));
    if errors.len() != 0 {
        return Some(format!(
            "annotations.csv does not read clean after the confirmation: {errors:?}"
        ));
    }
    if rows.len() != 2 {
        return Some(format!(
            "annotations.csv holds {} rows, expected the superseded pending row plus one appended replacement",
            rows.len()
        ));
    }
    let folded = store_sidefiles::last_wins_annotations(&rows);
    if folded.len() != 1 {
        return Some(format!(
            "the fold of the two rows holds {} rows, expected exactly one winner",
            folded.len()
        ));
    }
    let linked = match folded.first() {
        None => {
            return Some("the fold is empty".to_string());
        }
        Some(held) => held,
    };
    if linked.id != *ANNOTATION_ID
        || linked.r#ref != transaction_id
        || linked.confidence != link::CONF_LINKED
    {
        return Some(format!(
            "the surviving row of the fold is {linked:?}, expected ref [{transaction_id}] at confidence {}",
            link::CONF_LINKED
        ));
    }

    // (4) re-listing on the SAME session: an empty `pending` — the plan's
    // acceptance "re-listing shows nothing".
    session.events.clear();
    if !write_frame(&mut session.writer, &frame_of(Command::ListPending)) {
        return Some("the second list-pending line could not be written".to_string());
    }
    if !read_until_terminal(&mut session) {
        return Some("the second list-pending never reached its terminal event".to_string());
    }
    if kinds_of(&session.events).last() != Some(&"result".to_string())
        || terminal_cmd(&session.events) != "list-pending".to_string()
    {
        return Some(format!(
            "the second list-pending did not end with its result: {:?} (code [{}])",
            kinds_of(&session.events),
            error_code_of(&session.events)
        ));
    }
    let listed = match pending_last(&session.events) {
        None => {
            return Some("the second list-pending result carries no pending key".to_string());
        }
        Some(held) => held,
    };
    if listed.len() != 0 {
        return Some(format!(
            "after the confirmation, re-listing holds {listed:?}, expected an empty pending list"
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
fn a_pending_link_through_the_daemon_is_listed_then_linked_and_vanishes() {
    // Plan item 6.3 through the real daemon of `main.rs`: the chain actually
    // running there (decision D5) owns the pending pair now, so `list-pending`
    // is no longer refused with the `io` code of `interpret::WiredNowhere` —
    // and after the confirmation, re-listing shows nothing.
    let dir =
        scratch("a_pending_link_through_the_daemon_is_listed_then_linked_and_vanishes".to_string());
    let port = free_port();
    let mut daemon = start_daemon(&dir, "127.0.0.1".to_string(), port, 30);
    let complaint = pending_lifecycle_check(&dir, &mut daemon);
    match teardown(&mut daemon, &dir, complaint, true) {
        None => {}
        Some(why) => {
            println!("{why}");
            assert!(false);
        }
    }
}
