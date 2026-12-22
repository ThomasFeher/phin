// ============================================================================
// Plan item 3.6, clauses (f) and (g) — the PROCESS-LEVEL HALF.
//
// The in-process tests in `core/src/technical/transport.rs` pin the
// DISCOVERY paths (spawn/reuse/stale/foreign) and the SHARED-DAEMON
// whole-command INTERLEAVING by calling the module directly. TWO clauses
// are about a daemon AS A PROCESS and CANNOT be pinned in-process:
//
//   (f) THE idle timeout EXITS THE DAEMON — the idle timeout of
//       `doc/architecture/core-protocol.md` ("Transport", 15 minutes
//       "without commands") — observed
//       here as: an interface that handshakes and NOTHING ELSE ends the
//       daemon PROCESS, and THE LOCK FILE GOES WITH IT; and
//   (g) `shutdown` ENDS THAT PROCESS AND THE LOCK IS REMOVED
//       (`core-protocol.md`, "Shutdown": the daemon exits and removes
//       `state/core.lock`).
//
// THE DAEMON HERE IS A REAL CHILD PROCESS — the executable of the spawn
// seam handed as DATA: `CARGO_BIN_EXE_phin-core`, the integration-test form of
// "the caller's OWN argv[0] IS the executable path" (the transport
// module's decision 36: `std::process::self_exe_path` does not exist in
// this toolchain), started through `main.rs`'s OWN daemon branch with the
// flag list [`transport::spawn_arguments`] ITSELF BUILDS — so THIS file
// pins `spawn_arguments` and `main.rs`'s `daemon_settings` AGREE on
// EVERY flag: if EITHER side drifts, the child never reads its settings
// and the lock wait below FAILS the test. THE IDLE TIMEOUT TRAVELS TO THE
// DAEMON AS THE argv FLAG AND VALUE `--idle-timeout=` (planning decision 34:
// the interface hands the RESOLVED value over, which beats the child's own
// key; user decision 40 added the `core.idle_timeout` key that
// `data-files.md` ("Configuration (TOML)") names), and
// `serve_daemon` runs the SAME CODE with the ONE-SECOND value clause (f)
// can wait for; 15 MINUTES is the DEFAULT of that SAME value, NOT a
// separate path.
//
// Scratch directories live in the workspace's `test-scratch-integration/`
// (the pattern of the package's own `test-scratch/`), each named for its
// test; THE PROCESS ID SEGMENT `p<pid>` BELOW the parent (GitHub issue #11,
// the pattern of `core/src/technical/transport.rs` and `fs_atomic.rs`) is
// what keeps TWO concurrent `cargo test --workspace` runs from reading and
// writing one test's directory — the parent alone is shared by both runs.
// A DAEMON CHILD STILL ALIVE WHEN ITS TEST ENDS IS KILLED — its
// clean exit was ALREADY ASSERTED before cleanup; the kill only protects
// the OTHER tests from an ORPHAN.
// ============================================================================

use std::io::Read;
use std::io::Write;
#[cfg(test)]
fn scratch_root() -> std::path::PathBuf {
    // The scratch ROOT of one test PROCESS: `test-scratch-integration/
    // p<process id>` — see the file header for WHY the process segment
    // exists (GitHub issue #11).
    return std::path::PathBuf::from("test-scratch-integration")
        .join(format!("p{}", std::process::id()));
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
    let siblings: Vec<std::path::PathBuf> =
        match std::fs::read_dir(std::path::PathBuf::from("test-scratch-integration")) {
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
        "cannot create the transport lifecycle test scratch directory after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
        dir.display()
    );
}

#[cfg(test)]
fn scratch(name: String) -> std::path::PathBuf {
    let dir = scratch_root().join(name).to_path_buf();
    match std::fs::remove_dir_all(&dir) {
        Err(_) => {}
        Ok(_) => {}
    }
    create_scratch_dir(&dir);
    return dir;
}

#[cfg(test)]
fn cleanup(dir: &std::path::PathBuf) {
    match std::fs::remove_dir_all(dir) {
        Err(_) => {}
        Ok(_) => {}
    }
    // This run's OWN process segment of the parent first, best effort (a
    // sibling test still RUNNING keeps it non-empty and the removal is
    // simply REFUSED) — then the parent itself.
    match std::fs::remove_dir(scratch_root()) {
        Err(_) => {}
        Ok(_) => {}
    }
    // The EMPTY parent goes too, best effort (the convention of
    // `core/src/technical/view.rs`: a scratch dir is CREATED AND REMOVED
    // by its test, so after a test run `find . -name 'test-scratch*'`
    // reads EMPTY); a sibling test still RUNNING keeps it non-empty and
    // this removal is simply REFUSED.
    match std::fs::remove_dir(std::path::PathBuf::from("test-scratch-integration")) {
        Err(_) => {}
        Ok(_) => {}
    }
}

#[cfg(test)]
fn free_port() -> i64 {
    // A port NO listener holds, ASKED OF THE OS (`bind` on the ephemeral
    // port `0`, read back with `TcpListener::local_addr`): the OS never
    // hands the same number to two concurrent probes, which is what the
    // old fixed-BASE scan (bind-then-release from a per-test range) could
    // NOT promise — TWO concurrent runs (GitHub issue #11) probed the SAME
    // bases and could grab one port between a run's probe and its daemon's
    // bind. The probe listener DROPS here, releasing the port for the
    // caller's daemon to bind. NO port is predictable from the test name
    // any more (the deviation recorded for `transport.rs`'s `free_port`
    // too).
    // The probe is REPEATED until it names a port that is NOT the
    // documented default: core::technical::transport_cfg::DEFAULT_PORT (47623) sits INSIDE this host's ephemeral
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
                    if last != core::technical::transport_cfg::DEFAULT_PORT {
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
fn stop_daemon(child: &mut std::process::Child) {
    // KILL A DAEMON CHILD STILL RUNNING (failure paths only — the success
    // paths have ALREADY waited the clean exit out).
    match child.kill() {
        Err(_) => {}
        Ok(_) => {}
    }
}

#[cfg(test)]
fn wait_for_daemon_exit(_child: &std::process::Child, host: String, port: i64) -> bool {
    // A BOUNDED wait for the daemon PROCESS to exit on its own — the row's
    // rule that NO test may HANG: every child wait carries a wall-clock limit
    // so a mutant daemon that never self-exits FAILS instead of hanging the
    // suite. This toolchain has NO `Child.wait_timeout` and NO stdlib channel
    // (probes: `std::thread::Channel` and `std::sync::BlockingQueue` -> E0433
    // "could not find"), and `TcpStream::connect_timeout` is UNREACHABLE
    // (E0061 wants a `&SocketAddr`, whose value constructors E0423/`SocketAddrV4.ip`
    // E0308 are not expressible in this std) — toolchain facts of this row.
    // So the bound is a POLL OF LIVENESS BY AN ATTEMPTED OPERATION: while
    // the daemon PROCESS lives it holds the ONLY listener socket on its
    // configured port, so a fresh `TcpListener::bind` on that port is
    // REFUSED; the moment the PROCESS EXITS the bind SUCCEEDS (the probe
    // listener is dropped at the end of the scope, releasing the port again).
    // That is the SOCKET the architecture names as the daemon's identity
    // (`architecture.md`, "Daemon transport and discovery": the port and its
    // handshake, NEVER a process id, is the liveness test). Unlike a
    // connect-probe, a failed BIND
    // attempt CANNOT reset the daemon's idle clock — the daemon never even
    // sees the attempt. Once a BIND SUCCEEDS the process has ALREADY EXITED,
    // so the caller's `child.wait()` only REAPS the zombie and returns
    // instantly — never unbounded. POLL PAUSE 100 ms; budget 20 SECONDS.
    let mut tries: i64 = 0;
    while tries < 200 {
        let short: u16 = port.try_into().unwrap_or(0);
        match std::net::TcpListener::bind((host.to_string(), short)) {
            Err(_) => {
                // The port is STILL held: the daemon process is alive.
                // Keep waiting, bounded.
                std::thread::sleep(std::time::Duration::from_millis(100));
                tries += 1;
            }
            Ok(_) => {
                // The port is FREE: the daemon PROCESS that held its listener
                // has EXITED by itself.
                return true;
            }
        }
    }
    return false;
}

#[cfg(test)]
fn executable_path() -> String {
    // The executable of the spawn seam AS DATA — cargo's
    // `CARGO_BIN_EXE_phin-core` (the integration-test form of "`main.rs`'s
    // OWN argv[0]": the transport hands the executable of the daemon
    // child as DATA because `std::process::self_exe_path` does not
    // exist). A MISSING variable is an EMPTY string HERE, and EVERY
    // caller asserts on the child it PRODUCES, so the absence FAILS
    // LOUDLY.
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

#[cfg(test)]
fn start_daemon(
    dir: &std::path::PathBuf,
    host: String,
    port: i64,
    idle_seconds: i64,
) -> DaemonChild {
    // The `phin.toml` of the scratch dir points at the HOST AND FREE port
    // GIVEN: this pins, ACROSS THE PROCESS BOUNDARY, that a CONFIGURED
    // NON-DEFAULT HOST is really APPLIED — the CHILD binds and handshakes
    // the HOST the configuration names, and with the mutant "discard the
    // parsed host, ALWAYS DEFAULT_ADDRESS" the CHILD would listen where
    // the interface does NOT connect and the lock wait below would never
    // produce a NONCE (the review of plan item 3.6b recorded that the
    // `127.0.0.1`-only tests could not SEE such a mutant at all). It
    // ALSO pins the child's `--data-dir=` flag really steers the child:
    // the lock file appears UNDER this dir, which the DEFAULT data dir
    // (the current directory of `data-files.md`'s "Configuration (TOML)"
    // key list) NEVER is.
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
    let endpoint = core::technical::transport_cfg::Endpoint {
        host: host.to_string(),
        port: port,
    };
    let args = core::technical::transport::spawn_arguments(&endpoint, dir, idle_seconds);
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
                    // WAIT FOR THE LOCK FILE — the child binds THEN writes
                    // the lock THEN serves (decision 35's readiness signal;
                    // `architecture.md`, "Daemon transport and discovery":
                    // interfaces find the daemon THROUGH THE LOCK FILE),
                    // polled through the transport's
                    // OWN `read_lock`. A child that NEVER came up hands
                    // back an EMPTY NONCE and EVERY caller asserts on it.
                    let mut tries: i64 = 0;
                    while tries < 160 {
                        match core::technical::transport_cfg::read_lock(dir) {
                            core::technical::transport_cfg::LockReading::Read(record) => {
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

#[cfg(test)]
fn shutdown_frame() -> String {
    // The DOCUMENTED `shutdown` line (`core-protocol.md`, "Shutdown",
    // `proto::command::Command::Shutdown` of the command table) encoded
    // by plan 3.1's codec. NOTE the arm the interpreter stops on: the
    // `Command::Shutdown` arm of `interpret::serve` answers
    // `Step::StoppedShutdown`, which `interpret::run_session` turns into
    // `Stop::ShutdownRequested`. That is the ONE shutdown rule of
    // `interpret` — an event line sent by the interface is answered
    // `unknown-command` by `interpret::handle_line` and the loop carries on —
    // and the transport lands that same stop on `SessionEnd::ShutDown`; the
    // CHILD's exit path is the SAME `serve_daemon`.
    match proto::codec::encode_frame(&proto::codec::Message::Inbound(
        proto::command::Command::Shutdown,
    )) {
        Err(_) => {
            return String::new();
        }
        Ok(frame) => {
            return frame.to_string();
        }
    }
}

#[test]
fn a_daemon_child_handed_only_a_handshake_exits_on_its_idle_timeout_and_removes_its_lock() {
    // Clause (f). THE interface of THIS test IS THE HANDSHAKE ITSELF —
    // the version request of [`transport::open_session`] answered and
    // CHECKED by the CHILD — and NOTHING ELSE was EVER SENT ("WITHOUT
    // COMMANDS"). WHEN the connection DIES (the session's sockets closing
    // at the end of its scope = the interface VANISHING) THE DAEMON'S
    // ACCEPT LOOP MEASURES ITS IDLE TIMEOUT AND THE PROCESS EXITS:
    // `wait()` answers, the exit code is main's CLEAN 0 (`daemon_status`:
    // `IdleExit` + lock REMOVED → 0) AND THE LOCK FILE IS GONE — both
    // halves of the "removed on exit" rule of `architecture.md` ("Daemon
    // transport and discovery"), seen from
    // OUTSIDE the process. THE ONE-SECOND `--idle-timeout=` is the SAME
    // VALUE channel plan 3.5 will drive (decision 34), 15 minutes being
    // the DEFAULT OF that value rather than a DIFFERENT code path.
    let dir = scratch(
        "a_daemon_child_handed_only_a_handshake_exits_on_its_idle_timeout_and_removes_its_lock"
            .to_string(),
    );
    // THE CONFIGURED HOST IS `localhost`, NOT the DEFAULT: seen from
    // OUTSIDE the child, a dropped configured host would put the CHILD
    // at the DEFAULT address while the interface still connects at
    // `localhost` (this toolchain binds the two names as distinct loopback
    // addresses — a probe showed a `localhost` bind is NOT seen by a
    // `127.0.0.1` connect), so the handshake below could not answer at
    // all: the NON-DEFAULT HOST is pinned end-to-end, not just in the
    // configuration unit test.
    let port = free_port();
    let daemon = start_daemon(&dir, "localhost".to_string(), port, 1);
    match daemon.child {
        None => {
            cleanup(&dir);
            assert!(false);
        }
        Some(mut child) => {
            if daemon.nonce.len() != 16 {
                stop_daemon(&mut child);
                cleanup(&dir);
                assert!(false);
            }
            {
                // THE interface: ONE open session and NOTHING ELSE, EVER.
                let endpoint = core::technical::transport_cfg::Endpoint {
                    host: daemon.host.to_string(),
                    port: port,
                };
                let held = core::technical::transport::open_session(
                    &endpoint,
                    daemon.nonce.to_string(),
                    core::technical::transport_cfg::store_token(&dir),
                    5,
                    1,
                );
                match held.1 {
                    core::technical::transport::Attempt::Handshook(_, _) => {}
                    _ => {
                        stop_daemon(&mut child);
                        cleanup(&dir);
                        assert!(false);
                    }
                }
                // THE session id of the handshake is the daemon's OWN,
                // derived from the lock NONCE by proto's OWN function
                // (decision 33's identity rule seen ACROSS A PROCESS
                // BOUNDARY):
                match held.0 {
                    Some(connection) => {
                        // THE session id of the handshake is the daemon's
                        // OWN, derived from the lock NONCE by proto's OWN
                        // function (decision 33's identity rule seen
                        // ACROSS A PROCESS BOUNDARY), and the address the
                        // connection names is THE PORT THE SCRATCH
                        // CONFIGURATION POINTED AT — the child really
                        // serves THE CONFIGURED ENDPOINT, not the default:
                        if connection.session
                            != proto::handshake::session_id_of(&daemon.nonce.to_string())
                        {
                            stop_daemon(&mut child);
                            cleanup(&dir);
                            assert!(false);
                        }
                        if connection.address
                            != core::technical::transport_cfg::endpoint_text(
                                daemon.host.to_string(),
                                daemon.port,
                            )
                        {
                            stop_daemon(&mut child);
                            cleanup(&dir);
                            assert!(false);
                        }
                    }
                    None => {
                        stop_daemon(&mut child);
                        cleanup(&dir);
                        assert!(false);
                    }
                }
                // THE SCOPE ENDING CLOSES THE CONNECTION: the daemon's
                // read of this session's stream ENDS AT EOF, and its
                // accept loop then MEASURES the idle timeout and EXITS.
            }
            // THE PROCESS ITSELF, BOUNDED (the row's NO-test-may-HANG rule):
            // `wait_for_daemon_exit` POLLS the daemon's OWN listener socket
            // until the connect is REFUSED — which can only happen once the
            // DAEMON PROCESS EXITED BY ITSELF — within a 20 SECOND wall-clock
            // budget; a daemon that would NOT exit makes the POLL exhaust and
            // the test FAIL (via `stop_daemon` + `assert`), NEVER HANG. Only
            // THEN is `child.wait()` called, and there it only REAPS an
            // already-EXITED process, so it cannot block. A kill-first would
            // HIDE the non-exiting bug; here the non-exiting daemon is
            // DETECTED, killed for the OTHER tests' sake, and reported.
            if !wait_for_daemon_exit(&child, daemon.host.to_string(), port) {
                stop_daemon(&mut child);
                cleanup(&dir);
                assert!(false);
            }
            match child.wait() {
                Err(_) => {
                    cleanup(&dir);
                    assert!(false);
                }
                Ok(status) => match status.code() {
                    None => {
                        cleanup(&dir);
                        assert!(false);
                    }
                    Some(held_code) => {
                        if held_code != 0 {
                            cleanup(&dir);
                            assert!(false);
                        }
                    }
                },
            }
            // THE LOCK FILE IS GONE — `IdleExit` REMOVED IT BEFORE
            // exiting, read back through the transport's OWN `read_lock`.
            // AND the lock file's OWN address text is the CONFIGURED
            // `localhost:PORT` the interface used... it is GONE, so the
            // address pin here is the CONNECTION'S above; the daemon
            // BINDING THE CONFIGURED HOST is proven by the handshake
            // ANSWERING AT `localhost` at all.
            match core::technical::transport_cfg::read_lock(&dir) {
                core::technical::transport_cfg::LockReading::Absent => {}
                _ => {
                    println!("lock still present when the daemon exited");
                    cleanup(&dir);
                    assert!(false);
                }
            }
            cleanup(&dir);
        }
    }
}

#[test]
fn a_real_interface_sending_shutdown_ends_the_daemon_child_and_the_lock_is_gone() {
    // Clause (g) — WHAT could NOT be pinned in-process (the in-process
    // shutdown test already pins `shutdown` → `DaemonExit::ShutdownExit(
    // Removal::Removed)` and the file GONE): THE DAEMON PROCESS ITSELF
    // EXITING ON a shutdown sent through A REAL interface. The interface
    // here IS the connection [`transport::open_session`] HANDS OUT against
    // the live CHILD writing the DOCUMENTED shutdown line on its OWN
    // sink, THEN DYING. `interpret::run_session` STOPS on the command (the
    // `Command::Shutdown` arm of `interpret::serve`), the transport answers
    // `SessionEnd::ShutDown`, `serve_daemon` EXITS with `ShutdownExit` REMOVING
    // THE LOCK, and `main.rs`'s `daemon_status` ENDS the PROCESS CLEAN.
    // NOTE THE ONE-MINUTE IDLE HERE — if the shutdown did NOTHING, the
    // idle could NOT rescue the test EITHER within the row's wall-clock
    // budget: the wait below is BOUNDED at 20 SECONDS, so a daemon IGNORING
    // shutdown FAILS the test long before its 60-second idle could ever
    // clean it away (a kill-first would HIDE that bug; the bounded liveness
    // poll DETECTS it and reports).
    let dir = scratch(
        "a_real_interface_sending_shutdown_ends_the_daemon_child_and_the_lock_is_gone".to_string(),
    );
    let port = free_port();
    let daemon = start_daemon(&dir, "127.0.0.1".to_string(), port, 60);
    match daemon.child {
        None => {
            cleanup(&dir);
            assert!(false);
        }
        Some(mut child) => {
            if daemon.nonce.len() != 16 {
                stop_daemon(&mut child);
                cleanup(&dir);
                assert!(false);
            }
            let endpoint = core::technical::transport_cfg::Endpoint {
                host: "127.0.0.1".to_string(),
                port: port,
            };
            let held = core::technical::transport::open_session(
                &endpoint,
                daemon.nonce.to_string(),
                core::technical::transport_cfg::store_token(&dir),
                5,
                60,
            );
            match held.0 {
                None => {
                    stop_daemon(&mut child);
                    cleanup(&dir);
                    assert!(false);
                }
                Some(mut connection) => {
                    if connection.session
                        != proto::handshake::session_id_of(&daemon.nonce.to_string())
                    {
                        stop_daemon(&mut child);
                        cleanup(&dir);
                        assert!(false);
                    }
                    // THE interface writes the shutdown line THROUGH THE
                    // SAME SOCKET THE CONNECTION'S SINK WRAPS — the
                    // `EventSink` trait method would need THIS FILE to
                    // IMPORT THAT TRAIT, and writing the ONE LINE
                    // DIRECTLY IS the interface's OWN OBSERVABLE (the
                    // flush mirrors plan 3.3's sink obligation; the
                    // latch below latches the FAILURE the same way).
                    match connection
                        .sink
                        .writer
                        .write_all(shutdown_frame().as_bytes())
                    {
                        Err(_) => {}
                        Ok(_) => match connection.sink.writer.flush() {
                            Err(_) => {}
                            Ok(_) => {}
                        },
                    }
                    if connection.sink.broken {
                        stop_daemon(&mut child);
                        cleanup(&dir);
                        assert!(false);
                    }
                    // THE connection THEN DIES (its scope ENDS): the
                    // shutdown LINE was WRITTEN BEFORE the close, so the
                    // daemon reads IT from its stream BEFORE ANY EOF
                    // could race it away.
                }
            }
            // THE PROCESS ITSELF, BOUNDED: same wall-clock-poll route as the
            // idle test — the daemon's listener socket stops ACCEPTING
            // connections only when the PROCESS IS GONE — then `child.wait()`
            // REAPS the already-exited child, so nothing here can hang.
            if !wait_for_daemon_exit(&child, daemon.host.to_string(), port) {
                stop_daemon(&mut child);
                cleanup(&dir);
                assert!(false);
            }
            match child.wait() {
                Err(_) => {
                    cleanup(&dir);
                    assert!(false);
                }
                Ok(status) => match status.code() {
                    None => {
                        cleanup(&dir);
                        assert!(false);
                    }
                    Some(held_code) => {
                        if held_code != 0 {
                            cleanup(&dir);
                            assert!(false);
                        }
                    }
                },
            }
            // THE LOCK IS GONE: plan 3.5's rule "the daemon exits and
            // removes the lock" seen from THE OUTSIDE.
            match core::technical::transport_cfg::read_lock(&dir) {
                core::technical::transport_cfg::LockReading::Absent => {}
                _ => {
                    println!("lock still present when the daemon exited");
                    cleanup(&dir);
                    assert!(false);
                }
            }
            cleanup(&dir);
        }
    }
}

// ---------------------------------------------------------------------------
// Clause (e), PROCESS-LEVEL: whole-command-by-whole-command interleaving
// across TWO LIVE INTERFACES OF ONE SPAWNED CHILD — and the CONNECION the
// scheduler serializes
// ---------------------------------------------------------------------------

#[cfg(test)]
struct LiveSessionSpec {
    pub host: String,
    pub port: i64,
    pub nonce: String,
    /// The store identity token of the daemon this session handshakes (the
    /// token of the scratch directory `start_daemon` started the child for):
    /// the EXPECTED token of decision I5, which the CHILD answers with as
    /// well, so the handshake of this helper passes the store gate.
    pub store: String,
    pub answered_path: String,
    pub lines_path: String,
}

#[cfg(test)]
fn timeout_value(seconds: i64) -> Option<std::time::Duration> {
    // THE `Option` WRAPPER `set_read_timeout` TAKES in THIS toolchain
    // (the transport's OWN `set_read_deadline` wraps the same way):
    // a DEADLINE is an OPTION, the ABSENCE of one is "wait forever".
    match seconds.try_into() {
        Err(_) => {
            return Some(std::time::Duration::from_secs(0));
        }
        Ok(unsigned) => {
            return Some(std::time::Duration::from_secs(unsigned));
        }
    }
}

#[cfg(test)]
fn command_frame(command: proto::command::Command) -> String {
    // THE FRAME of ONE table command THROUGH PLAN 3.1's OWN codec —
    // `shutdown_frame`'s pattern generalized, so the CHILD's error lines
    // carry the command names the codec itself puts in `cmd=`.
    match proto::codec::encode_frame(&proto::codec::Message::Inbound(command)) {
        Err(_) => {
            return String::new();
        }
        Ok(frame) => {
            return frame.to_string();
        }
    }
}

#[cfg(test)]
fn live_session_work(spec: LiveSessionSpec) {
    // THE SECOND LIVE INTERFACE, RUNNING ON ITS OWN THREAD AGAINST THE
    // CHILD THE MAIN TEST THREAD SPAWNED. `std::thread::spawn` takes a
    // ZERO-ARGUMENT closure and this toolchain's free-variable captures
    // E0373 (the struct-by-value pattern `transport.rs`'s fake-peer seam
    // already uses), so the endpoint, NONCE and output paths arrive as
    // the BYTES of `LiveSessionSpec`. What the thread does: CONNECT +
    // HANDSHAKE — which the CHILD's scheduler answers ONLY WHEN IT
    // FINISHED THE FIRST READER'S SESSION, the doc's one-connection-per-
    // session boundary (`architecture.md`, "Daemon transport and discovery":
    // the core serializes its commands, and here a second live connection
    // WAITS in the backlog) — then write `answered` as FAST as the
    // handshake is up so the MAIN THREAD SEES the MOMENT this session
    // STARTED, then the `report` command and the `shutdown` line through
    // the CONNECTION's OWN SINK SOCKET (commands in, events out: the sink
    // end of the connection), then EVERY
    // LINE THIS READER RECEIVED to `lines_path` for the MAIN THREAD.
    let endpoint = core::technical::transport_cfg::Endpoint {
        host: spec.host.to_string(),
        port: spec.port,
    };
    let held = core::technical::transport::open_session(
        &endpoint,
        spec.nonce.to_string(),
        spec.store.to_string(),
        30,
        60,
    );
    match held.0 {
        None => {
            // THE HANDSHAKE NEVER CAME UP (a MUTANT that never reaches
            // this backlog connection runs into the 30 s deadline HERE):
            // record REFUSED, and the MAIN THREAD's bounded wait reports
            // the failure — NOT a hang.
            match std::fs::write(
                &std::path::PathBuf::from(spec.answered_path.to_string()),
                "refused",
            ) {
                Err(_) => {}
                Ok(_) => {}
            }
            return;
        }
        Some(mut connection) => {
            match std::fs::write(
                &std::path::PathBuf::from(spec.answered_path.to_string()),
                "answered",
            ) {
                Err(_) => {}
                Ok(_) => {}
            }
            let report = proto::command::Command::Report("markdown".to_string(), None);
            for frame_text in [command_frame(report), shutdown_frame()] {
                match connection.sink.writer.write_all(frame_text.as_bytes()) {
                    Err(_) => {}
                    Ok(_) => {}
                }
            }
            match connection.sink.writer.flush() {
                Err(_) => {}
                Ok(_) => {}
            }
            // EVERY LINE RECEIVED, `shutdown` included. The CHILD EXITS
            // AT the shutdown line — `shutdown` NEVER ANSWERS
            // (`core-protocol.md`, "Shutdown") — so this socket then DIES, and
            // `std::io`'s `WouldBlock` ends the loop:
            match connection.text.reader.set_read_timeout(timeout_value(5)) {
                Err(_) => {}
                Ok(_) => {}
            }
            let mut lines = Vec::<u8>::new();
            loop {
                let mut buffer = vec![0u8];
                match connection.text.reader.read(&mut buffer) {
                    Err(_) => {
                        break;
                    }
                    Ok(held) => {
                        if held == 0 {
                            break;
                        }
                        // RAW BYTES to the END of the socket: a decode per read
                        // would drop every multi-byte character the kernel
                        // split across two reads (the T15 transport defect, and
                        // this is the reader that WATCHES the session's lines).
                        let bytes = &buffer[..held];
                        lines.extend_from_slice(bytes);
                    }
                }
            }
            match std::fs::write(
                &std::path::PathBuf::from(spec.lines_path.to_string()),
                lines,
            ) {
                Err(_) => {}
                Ok(_) => {}
            }
        }
    }
}

#[cfg(test)]
fn drain_lines(mut socket: std::net::TcpStream) -> String {
    // EVERY LINE THE FIRST READER RECEIVED, read AFTER the CHILD IS
    // CONFIRMED GONE (port free), so EOF ENDS the loop IMMEDIATELY: the
    // CHILD CLOSED THIS SOCKET AT THE END OF ITS SESSION — `shutdown`
    // NEVER ANSWERS, the process is EXITED — and everything this
    // reader's session ever received sits in the socket's buffer.
    let mut lines = Vec::<u8>::new();
    match socket.set_read_timeout(timeout_value(5)) {
        Err(_) => {}
        Ok(_) => {}
    }
    loop {
        let mut buffer = vec![0u8];
        match socket.read(&mut buffer) {
            Err(_) => {
                break;
            }
            Ok(held) => {
                if held == 0 {
                    break;
                }
                // RAW BYTES, decoded ONCE below: a decode per read DROPS every
                // multi-byte character the kernel splits across two reads (the
                // T15 transport defect).
                let bytes = &buffer[..held];
                lines.extend_from_slice(bytes);
            }
        }
    }
    return String::from_utf8_lossy(&lines).into_owned();
}

#[cfg(test)]
fn shape_of_lines(text: String) -> String {
    // THE WHOLE-COMMAND INTERLEAVING OBSERVABLE IN THE SAME SHAPE THE
    // IN-PROCESS scheduler test asserts: for EVERY decodable line of
    // one reader's stream, the event KIND plus — for the CHILD's error
    // lines — the `cmd` NAME the line CARRIES (`interpret`'s
    // [`WiredNowhere` fills it from plan 3.2's table), entries joined by
    // `|`. The CHILD NEVER emits MULTI-LINE blocks — every table command
    // here answers EXACTLY ONE line — so a reader's block list is
    // complete IFF a command of the OTHER reader's stream sits INSIDE
    // it, and BOTH tests check THE SAME FAMILY: the FIRST entry of each
    // reader is a `hello` (the handshake), EVERY command of that reader
    // appears as ONE CONTIGUOUS GROUP in send order, and NOTHING of
    // the other reader is inside a group: the interleaving unit is the
    // WHOLE command, never the line.
    let mut parts = Vec::<String>::new();
    for line in text.split("\n") {
        if line.len() == 0 {
            continue;
        }
        match proto::codec::decode_line(&line) {
            Err(_) => {}
            Ok(held) => match held {
                proto::codec::Message::Outbound(event) => {
                    let mut entry = proto::event::event_kind(&event);
                    match event {
                        proto::event::Event::Error(cmd, _, _) => match cmd {
                            Some(name) => {
                                entry = format!(
                                    "{at_cmd}:{at_name}",
                                    at_cmd = entry,
                                    at_name = name.to_string()
                                );
                            }
                            None => {}
                        },
                        _ => {}
                    }
                    parts.push(entry);
                }
                _ => {}
            },
        }
    }
    return parts.join("|");
}

#[test]
fn two_live_interfaces_on_one_spawned_daemon_interleave_whole_command_by_whole_command_never_line_by_line()
 {
    // CLAUSE (e) AT PROCESS GRANULARITY. The IN-PROCESS scheduler test
    // of the same clause drives THE SAME THREE FUNCTIONS
    // ([`transport::serve_daemon`] -> [`transport::serve_one_connection`]
    // -> `interpret::run_session`) IN ONE PROCESS with TWO REAL SOCKET
    // CONNECTIONS AND AN INJECTED MULTI-LINE `Work` — the SAME CODE PATH
    // the SPAWNED CHILD RUNS INSIDE ITSELF. This test drives those
    // THREE FUNCTIONS THROUGH ONE SPAWNED CHILD with TWO REAL SOCKET
    // CONNECTIONS AND THE CHILD'S OWN PRODUCTION WORK (`interpret`'s
    // wired table: every command of the STILL-UNWIRED half of the table
    // answers EXACTLY ONE `error` line naming its `cmd`, while the
    // `report` of plan item 5.8b answers a MULTI-LINE block), and asserts
    // THE SAME OBSERVABLE SHAPE at BOTH
    // granularities — one block per command, contiguous, in send order,
    // NEVER A LINE INSIDE THE WRONG COMMAND'S BLOCK — PLUS THE
    // CONNECTION-LEVEL serialization ONLY A LIVE CHILD EXPOSES: READER
    // B'S handshake is answered ONLY AFTER READER A'S SESSION ENDS
    // (`architecture.md`, "Daemon transport and discovery": the core
    // serializes; in this build the backlog waits). Frame of the test:
    // the CHILD's daemon runs with a 60 s idle timeout — NEVER the
    // trigger here — and `shutdown` ENDS IT, whose exit is CONFIRMED by
    // THE FREE-PORT OBSERVATION (`wait_for_daemon_exit`), and the lock
    // removal after the shutdown exit pins `data-files.md` ("`state/`") AND
    // `core-protocol.md` ("Shutdown") from the CHILD's side of the seam.
    let dir = scratch("two_live_interfaces_on_one_spawned_daemon_interleave_whole_command_by_whole_command_never_line_by_line".to_string());
    let port = free_port();
    let daemon = start_daemon(&dir, "127.0.0.1".to_string(), port, 60);
    match daemon.child {
        None => {
            cleanup(&dir);
            assert!(false);
        }
        Some(mut child) => {
            if daemon.nonce.len() != 16 {
                stop_daemon(&mut child);
                cleanup(&dir);
                assert!(false);
            }
            // READER A: A SESSION THAT STAYS OPEN THE WHOLE TEST — the handshake
            // completes (the daemon is here to accept it) and A's TWO commands
            // (`import`, `list-pending`) go THROUGH the connection's OWN SINK
            // SOCKET; A NEVER sends `shutdown` and A's WRITE END CLOSES only at
            // THE OBSERVED MOMENT.
            let endpoint_a = core::technical::transport_cfg::Endpoint {
                host: daemon.host.to_string(),
                port: port,
            };
            let held_a = core::technical::transport::open_session(
                &endpoint_a,
                daemon.nonce.to_string(),
                core::technical::transport_cfg::store_token(&dir),
                5,
                60,
            );
            match held_a.1 {
                core::technical::transport::Attempt::Handshook(_, _) => {}
                _ => {
                    stop_daemon(&mut child);
                    cleanup(&dir);
                    assert!(false);
                }
            }
            match held_a.0 {
                None => {
                    stop_daemon(&mut child);
                    cleanup(&dir);
                    assert!(false);
                }
                Some(mut connection_a) => {
                    // A's COMMAND FRAMES, WRITTEN THROUGH THE CONNECTION'S OWN
                    // SINK SOCKET — commands go to the sink end of the daemon
                    // connection, exactly as test (g)'s
                    // shutdown frame does:
                    let import = proto::command::Command::Import("the-garage".to_string());
                    let pending = proto::command::Command::ListPending;
                    for frame_text in [command_frame(import), command_frame(pending)] {
                        match connection_a.sink.writer.write_all(frame_text.as_bytes()) {
                            Err(_) => {}
                            Ok(_) => {}
                        }
                    }
                    match connection_a.sink.writer.flush() {
                        Err(_) => {}
                        Ok(_) => {}
                    }
                    let answered_path = dir.join("b_answered.txt");
                    let lines_path = dir.join("b_lines.txt");
                    let spec = LiveSessionSpec {
                        host: daemon.host.to_string(),
                        port: port,
                        nonce: daemon.nonce.to_string(),
                        store: core::technical::transport_cfg::store_token(&dir),
                        answered_path: answered_path.to_string_lossy().to_string(),
                        lines_path: lines_path.to_string_lossy().to_string(),
                    };
                    // READER B ON ITS OWN THREAD — the SECOND LIVE INTERFACE
                    // of THE SAME child:
                    let session_thread = std::thread::spawn(|| -> () {
                        live_session_work(spec);
                    });
                    // `join` CONSUMES ITS HANDLE in THIS toolchain, so the
                    // FAILURE branches below NEVER touch it — the HANDLE
                    // DROPS AT THE assert's UNWIND, DETACHING the thread,
                    // WHICH IS BOUNDED ON ITS OWN (5 s READ DEADLINE, and
                    // the branch has already STOPPED THE DAEMON so its
                    // socket DIES within SECONDS); ONLY the SUCCESS path
                    // below joins, AFTER the CHILD'S exit is CONFIRMED, so
                    // the lines file is COMPLETE when read.
                    // THE SERIALIZATION OBSERVABLE FROM THE MAIN THREAD: B
                    // CONNECTED AND SENT its version request LONG BEFORE NOW,
                    // AND THE CHILD'S SCHEDULER IS STILL INSIDE A'S SESSION —
                    // so THE answered FILE CANNOT EXIST YET. THE SLEEP IS NOT
                    // THE PROOF (A MUTANT that served B CONCURRENTLY WOULD FAIL
                    // HERE INSTEAD OF PASSING LATER):
                    std::thread::sleep(std::time::Duration::from_millis(1000));
                    match std::fs::exists(&answered_path) {
                        Err(_) => {}
                        Ok(seen) => {
                            if seen {
                                stop_daemon(&mut child);

                                cleanup(&dir);
                                assert!(false);
                            }
                        }
                    }
                    // NOW A'S SESSION ENDS — A's write end closes (`shutdown`
                    // would KILL THE CHILD and prove NOTHING about the session
                    // boundary; EOF is A's closing the connection, and the
                    // connection close IS a session end of this build's frame
                    // model — the rule of `core-protocol.md` ("Transport",
                    // one connection per session) read together with this
                    // build's `SessionEnd::PeerClosed` is an INFERENCE, not a
                    // quoted rule:
                    match connection_a.text.reader.shutdown(std::net::Shutdown::Write) {
                        Err(_) => {}
                        Ok(_) => {}
                    }
                    // THE MOMENT B'S SESSION STARTED, BOUNDED: poll the
                    // answered file. The CHILD NEEDS NO KILL on this path —
                    // B's OWN shutdown line ENDS IT — and the wait below
                    // bounds EVERY step:
                    let mut tries = 0;
                    let mut answered = false;
                    let mut refused = false;
                    while tries < 200 {
                        match std::fs::read_to_string(&answered_path) {
                            Err(_) => {}
                            Ok(seen) => {
                                if seen == "answered".to_string() {
                                    answered = true;
                                    break;
                                }
                                if seen == "refused".to_string() {
                                    refused = true;
                                    break;
                                }
                            }
                        }
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        tries += 1;
                    }
                    if refused {
                        println!("reader B's handshake was REFUSED, not ANSWERED");
                    }
                    if !answered {
                        stop_daemon(&mut child);

                        cleanup(&dir);
                        assert!(false);
                    }
                    // B'S SESSION NOW RUNS TO THE CHILD'S EXIT THROUGH B'S OWN
                    // shutdown LINE; THE CHILD'S EXIT IS CONFIRMED, NOT ASSUMED:
                    if !wait_for_daemon_exit(&child, "127.0.0.1".to_string(), port) {
                        stop_daemon(&mut child);

                        cleanup(&dir);
                        assert!(false);
                    }
                    match child.wait() {
                        Err(_) => {
                            cleanup(&dir);
                            assert!(false);
                        }
                        Ok(status) => match status.code() {
                            Some(held_code) => {
                                if held_code != 0 {
                                    cleanup(&dir);
                                    assert!(false);
                                }
                            }
                            None => {
                                cleanup(&dir);
                                assert!(false);
                            }
                        },
                    }
                    match session_thread.join() {
                        Err(_) => {
                            cleanup(&dir);
                            assert!(false);
                        }
                        Ok(_) => {}
                    }
                    // THE CHILD REMOVED ITS OWN LOCK ON THE SHUTDOWN EXIT —
                    // `data-files.md` ("`state/`") AND `core-protocol.md`
                    // ("Shutdown")
                    // SEEN FROM the CHILD'S SIDE OF THE SEAM:
                    match core::technical::transport_cfg::read_lock(&dir) {
                        core::technical::transport_cfg::LockReading::Absent => {}
                        _ => {
                            cleanup(&dir);
                            assert!(false);
                        }
                    }
                    // READER A'S STREAM, DRAINED AFTER THE CHILD DIED (EOF
                    // ENDS the helper): [`open_session`] ALREADY CONSUMED A's
                    // handshake ANSWER — the HELLO line is gone from this socket
                    // by the time the session starts — so A's stream is EXACTLY
                    // its TWO command blocks, `import` THEN `list-pending`, one
                    // CONTIGUOUS block each in send order, and NONE of READER
                    // B's lines (its stream is the multi-line `report` block
                    // pinned below) sits INSIDE
                    // one of A's blocks: the exact shape
                    // `whole_command_interleaving_never_line_interleaving` pins
                    // for MULTI-LINE blocks, at the CHILD's one-line granularity.
                    // Plan item 6.3 wired `list-pending` into the CHILD's OWN
                    // production chain (`RefineWork → AnnotationWork → …`), so on
                    // the child's EMPTY scratch store it answers one `result`, not
                    // the `io` refusal of `WiredNowhere` that pinned this shape
                    // until then — the `import` of the un-existent `the-garage`
                    // path is still the one `error`.
                    let a_shape = shape_of_lines(drain_lines(connection_a.text.reader));
                    if a_shape != "error:import|result".to_string() {
                        cleanup(&dir);
                        assert!(false);
                    }
                    // READER B'S STREAM, SAME SHAPE RULE: ITS HANDSHAKE ANSWER
                    // was CONSUMED BY ITS OWN `open_session`, so what the
                    // thread recorded is ITS ONE command block and NOTHING of
                    // A's stream inside it: the `report` command of plan item
                    // 5.8b is WIRED and answers a MULTI-LINE block (five
                    // `progress` lines, one `result`), which makes this the
                    // PROCESS-level twin of the in-process multi-line block
                    // test it mirrors. (ONE `log` warning USED to sit inside
                    // that block — the missing-`categories.csv` complaint of
                    // the child's EMPTY scratch store — but the daemon now
                    // seeds the starter tree before serving a single command
                    // (D15/D28, D31), so the child holds a VALID
                    // `categories.csv` and the block is warning-free; the
                    // MULTI-LINE shape this test pins — several events, ONE
                    // contiguous block — is unchanged by that, FIVE
                    // `progress` lines carry exactly the same weight.)
                    match std::fs::read_to_string(&lines_path) {
                        Err(_) => {
                            cleanup(&dir);
                            assert!(false);
                        }
                        Ok(seen) => {
                            if shape_of_lines(seen)
                                != "progress|progress|progress|progress|progress|result".to_string()
                            {
                                cleanup(&dir);
                                assert!(false);
                            }
                        }
                    }
                    cleanup(&dir);
                }
            }
        }
    }
}
#[test]
fn the_configured_idle_timeout_key_ends_a_spawned_daemon_child_at_that_length() {
    // 3.6d (user decision 40) seen ACROSS A PROCESS BOUNDARY: the daemon child
    // is started with NOTHING but `--serve` and `--data-dir=`, so the ONLY
    // source of its idle timeout is the key `core.idle_timeout` of the
    // `phin.toml` inside that data directory ("Configuration (TOML)" of
    // `data-files.md`). NO interface ever connects, so it is the accept-loop clock of
    // `serve_daemon` that ends the PROCESS, at ONE SECOND — while the
    // 900-SECOND `DEFAULT_IDLE_SECONDS` (the 15 minutes without commands of
    // `core-protocol.md`, "Transport") would leave it alive long past the
    // BOUNDED wait of `wait_for_daemon_exit` (20 SECONDS), which then reports false and
    // THIS test FAILS instead of hanging (the NO-test-may-HANG rule of 3.6c;
    // `child.wait()` is only reached once the process has ALREADY exited by
    // ITSELF, so it merely REAPS a zombie). What a child is HANDED the RESOLVED
    // value as (`--idle-timeout=`, the flag `spawn_arguments` writes) and the
    // PRECEDENCE that flag keeps over the key are pinned in
    // `transport.rs::the_idle_timeout_flag_of_the_daemon_argv_beats_the_configuration_key`.
    let dir = scratch(
        "the_configured_idle_timeout_key_ends_a_spawned_daemon_child_at_that_length".to_string(),
    );
    let port = free_port();
    // THE HOST of the configuration is `localhost`, NOT the default, exactly
    // as the other live tests of this file pin it end-to-end.
    match std::fs::write(
        &dir.join("phin.toml"),
        format!(
            "core.address = \"localhost:{at}\"\ncore.idle_timeout = 1\n",
            at = port.to_string()
        ),
    ) {
        Err(_) => {
            cleanup(&dir);
            assert!(false);
        }
        Ok(_) => {}
    }
    let argv = [
        core::technical::transport::DAEMON_FLAG.to_string(),
        format!(
            "{flag}{value}",
            flag = core::technical::transport::DATA_DIR_FLAG,
            value = dir.display().to_string()
        ),
    ]
    .to_vec();
    match std::process::Command::new(&executable_path())
        .args(&argv)
        .spawn()
    {
        Err(_) => {
            cleanup(&dir);
            assert!(false);
        }
        Ok(mut child) => {
            // THE CHILD IS UP ONCE ITS LOCK FILE EXISTS, polled BOUNDED (160
            // x 50 ms), the existing style of this file: WITHOUT that the
            // bind-probe below could report a FREE port for a child that
            // NEVER CAME UP and this test would pass for the WRONG REASON.
            let mut up: bool = false;
            let mut tries: i64 = 0;
            while tries < 160 {
                match core::technical::transport_cfg::read_lock(&dir) {
                    core::technical::transport_cfg::LockReading::Read(_) => {
                        up = true;
                    }
                    _ => {}
                }
                if up {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
                tries += 1;
            }
            if !up {
                stop_daemon(&mut child);
                cleanup(&dir);
                assert!(false);
            }
            // THE KEY-DRIVEN IDLE EXIT OF THE CHILD ITSELF.
            if !wait_for_daemon_exit(&child, "localhost".to_string(), port) {
                stop_daemon(&mut child);
                println!(
                    "a child configured by core.idle_timeout = 1 was STILL alive after the bounded 20 SECONDS: the key did not reach the daemon process"
                );
                cleanup(&dir);
                assert!(false);
            }
            match child.wait() {
                Err(_) => {
                    cleanup(&dir);
                    assert!(false);
                }
                Ok(status) => match status.code() {
                    Some(held) => {
                        if held != 0 {
                            println!(
                                "the key-driven idle exit of the child was exit code {code}, not the clean 0 of main.rs",
                                code = held.to_string()
                            );
                            cleanup(&dir);
                            assert!(false);
                        }
                    }
                    None => {
                        println!(
                            "the child was ended by a signal, not by its own key-driven idle exit"
                        );
                        cleanup(&dir);
                        assert!(false);
                    }
                },
            }
            match core::technical::transport_cfg::read_lock(&dir) {
                core::technical::transport_cfg::LockReading::Absent => {}
                _ => {
                    println!("the lock file survived the key-driven idle exit of the child");
                    cleanup(&dir);
                    assert!(false);
                }
            }
            cleanup(&dir);
        }
    }
}
// ---------------------------------------------------------------------------
// T4 (issue #20, decisions 8c and 14): THE IDLE WINDOW SURVIVES A RUNNING
// COMMAND. The store's `phin.toml` carries `core.idle_timeout = 2` AND an
// `analysis_plugins` entry naming a `#!/bin/sh` wrapper of the test fixture
// `core/tests/fixtures/fake_analysis.py` in `sleep-then-answer` mode (FIVE
// SECONDS — the same wrapper mechanism `plugin_contract.rs` pins for a
// plugin-taking-arguments configuration entry). The interface sends
// `analyze`, its read goes IN FLIGHT, and the daemon's command runs FIVE
// SECONDS — LONGER than the two-second window. The terminal `result` must
// ARRIVE anyway (the in-flight read carries NO deadline, and the shared clock
// re-armed at command completion), and the daemon THEN must still idle out
// about a window LATER and remove its lock — the child exiting EARLIER would
// mean the command died with it, and its NEVER exiting would mean the
// completion re-arm extended the window forever.
// ---------------------------------------------------------------------------

#[cfg(test)]
fn repo_fixture(subpath: String) -> std::path::PathBuf {
    // The fixture UNDER THE REPOSITORY ROOT: walk up from the integration
    // test's working directory (the `core/` package directory) until the
    // sub-path EXISTS — the pattern of `plugin_contract.rs`'s `repo_file` and
    // `import_lifecycle.rs`'s `fixture_dir`.
    let start = match std::env::current_dir() {
        Err(reason) => {
            panic!("cannot read the current directory: {reason}");
        }
        Ok(held) => held,
    };
    let mut dir = start;
    loop {
        let candidate = dir.join(subpath.as_str());
        if candidate.is_file() {
            return match std::fs::canonicalize(&candidate) {
                Err(_reason) => candidate,
                Ok(held) => held,
            };
        }
        match dir.parent() {
            None => {
                panic!(
                    "no ancestor of the current directory holds [{wanted}]",
                    wanted = subpath
                );
            }
            Some(parent) => {
                dir = parent.to_path_buf();
            }
        }
    }
}

#[cfg(test)]
struct InFlightSessionSpec {
    pub host: String,
    pub port: i64,
    pub nonce: String,
    pub data_dir: std::path::PathBuf,
    // The toolchain's free-variable capture rule (E0373, the pattern of
    // `LiveSessionSpec` above) keeps the thread's data in a BY-VALUE struct.
    pub done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub open_failed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub kinds_cell: std::sync::Arc<std::sync::Mutex<String>>,
}

#[cfg(test)]
fn in_flight_session_work(spec: InFlightSessionSpec) {
    // THE LIVE INTERFACE ON ITS OWN THREAD: open a session, write ONE
    // `analyze` line THROUGH THE CONNECTION'S SINK (the `EventSink` method —
    // exactly the route `cli/src/session.rs` runs, and the route that marks
    // the connection's clock IN FLIGHT), then read events until a TERMINAL one
    // (or the stream's end). The kinds of the events RECEIVED go, `|`-joined,
    // into `kinds_cell` BEFORE `done` is set, so the main thread reading `done`
    // sees a COMPLETE list.
    use core::protocol::interpret::TextInput;
    use core::protocol::writer::EventSink;
    let endpoint = core::technical::transport_cfg::Endpoint {
        host: spec.host.to_string(),
        port: spec.port,
    };
    let held = core::technical::transport::open_session(
        &endpoint,
        spec.nonce.to_string(),
        core::technical::transport_cfg::store_token(&spec.data_dir),
        5,
        2,
    );
    let connection = match held.0 {
        None => {
            spec.open_failed
                .store(true, std::sync::atomic::Ordering::SeqCst);
            spec.done.store(true, std::sync::atomic::Ordering::SeqCst);
            return;
        }
        Some(held_connection) => held_connection,
    };
    let mut session = connection;
    let analyze = command_frame(proto::command::Command::Analyze(
        "sleeping-analysis".to_string(),
        None,
    ));
    session.sink.write_line(analyze);
    if session.sink.broken {
        spec.open_failed
            .store(true, std::sync::atomic::Ordering::SeqCst);
        spec.done.store(true, std::sync::atomic::Ordering::SeqCst);
        return;
    }
    let mut kinds = Vec::<String>::new();
    let mut terminal_seen = false;
    while !terminal_seen {
        match session.text.read_text() {
            core::protocol::interpret::TextRead::Text(chunk) => {
                for line in chunk.split("\n") {
                    if line.len() == 0 {
                        continue;
                    }
                    match proto::codec::decode_line(line) {
                        Err(_reason) => {}
                        Ok(held) => match held {
                            proto::codec::Message::Outbound(event) => {
                                let kind = proto::event::event_kind(&event);
                                kinds.push(kind.to_string());
                                if kind == "result" || kind == "error" || kind == "cancelled" {
                                    terminal_seen = true;
                                    break;
                                }
                            }
                            _other => {}
                        },
                    }
                }
            }
            core::protocol::interpret::TextRead::Done => {
                break;
            }
            core::protocol::interpret::TextRead::Unreadable(_why) => {
                break;
            }
        }
    }
    match spec.kinds_cell.lock() {
        Err(_poisoned) => {}
        Ok(mut held) => {
            *held = kinds.join("|");
        }
    }
    spec.done.store(true, std::sync::atomic::Ordering::SeqCst);
}

#[test]
fn a_command_running_past_the_idle_window_still_answers_and_the_daemon_idles_out_after_it() {
    // THE TEST OF DECISIONS 8c AND 14, ACROSS A PROCESS BOUNDARY. Bounds, all
    // BOUNDED: the lock wait 160 × 50 ms (the pattern of this file), the
    // session's `done` flag ≤ 20 × 100 ms, the idle exit via
    // `wait_for_daemon_exit` (20 SECONDS). A client-side in-flight bug cannot
    // HANG the suite: if the read went on forever, the poll times out, the
    // CHILD IS KILLED (closing the socket, which ends the thread's read as
    // `TextRead::Done`), and the assert reports; if the read TIMED OUT at the
    // two-second window instead, the thread ends EARLY with NO terminal event
    // and the kinds assert reports.
    let name =
        "a_command_running_past_the_idle_window_still_answers_and_the_daemon_idles_out_after_it"
            .to_string();
    let dir = scratch(name.to_string());
    let port = free_port();
    // THE SLEEPING ANALYSIS PLUGIN: the fixture WRAPPED as a configured
    // entry's ONE argv element, with the exec bit `plugin_program_issue`
    // insists on (the wrapper pattern of `plugin_contract.rs`). The sleep, 5
    // SECONDS, is the command's RUN time — LONGER than the 2-second window the
    // SAME store's `core.idle_timeout` fixes.
    let wrapper = dir.join("sleep_analysis.sh");
    match std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nexec python3 \"{fixture}\" sleep-then-answer 5\n",
            fixture = repo_fixture("core/tests/fixtures/fake_analysis.py".to_string())
                .to_string_lossy()
                .to_string()
        )
        .as_bytes(),
    ) {
        Err(reason) => {
            cleanup(&dir);
            panic!("cannot write the sleeping-plugin wrapper: {reason}");
        }
        Ok(_) => {}
    }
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
    let wrapper_text = match std::fs::canonicalize(&wrapper) {
        Err(_reason) => wrapper.to_string_lossy().to_string(),
        Ok(held) => held.to_string_lossy().to_string(),
    };
    match std::fs::write(
        &dir.join("phin.toml"),
        format!(
            "core.address = \"localhost:{at}\"\ncore.idle_timeout = 2\nanalysis_plugins = [\"{plugin}\"]\n",
            at = port.to_string(),
            plugin = wrapper_text
        ),
    ) {
        Err(reason) => {
            cleanup(&dir);
            panic!("cannot write the scratch phin.toml: {reason}");
        }
        Ok(_) => {}
    }
    // THE CHILD: NOTHING but `--serve --data-dir=` (the :1265 route) — the
    // idle value, the plugin entry and the address ALL come from the store's
    // OWN configuration, exactly as an interface's `connect_or_spawn` leaves
    // them for a real store.
    let argv = [
        core::technical::transport::DAEMON_FLAG.to_string(),
        format!(
            "{flag}{value}",
            flag = core::technical::transport::DATA_DIR_FLAG,
            value = dir.display().to_string()
        ),
    ]
    .to_vec();
    match std::process::Command::new(&executable_path())
        .args(&argv)
        .spawn()
    {
        Err(reason) => {
            cleanup(&dir);
            panic!("cannot spawn the daemon child for the running-command test: {reason}");
        }
        Ok(mut child) => {
            let mut nonce = String::new();
            let mut tries: i64 = 0;
            while tries < 160 {
                match core::technical::transport_cfg::read_lock(&dir) {
                    core::technical::transport_cfg::LockReading::Read(record) => {
                        nonce = record.nonce.to_string();
                    }
                    _ => {}
                }
                if nonce.len() == 16 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
                tries += 1;
            }
            if nonce.len() != 16 {
                stop_daemon(&mut child);
                cleanup(&dir);
                assert!(false);
            }
            // THE INTERFACE ON ITS OWN THREAD — the ONE LIVE session of this
            // test, holding its connection OPEN past the two-second window.
            let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let open_failed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let kinds_cell = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
            // THE ZERO-ARGUMENT-CLOSURE / BY-VALUE-SPEC PATTERN of this file's
            // fake-peer seams: the thread's data is BUILT OUTSIDE the closure
            // and MOVED into the worker as ONE value.
            let spec = InFlightSessionSpec {
                host: "localhost".to_string(),
                port: port,
                nonce: nonce.to_string(),
                data_dir: dir.to_path_buf(),
                done: done.clone(),
                open_failed: open_failed.clone(),
                kinds_cell: kinds_cell.clone(),
            };
            let session_thread = std::thread::spawn(|| -> () { in_flight_session_work(spec) });
            // THE BOUNDED WAIT FOR THE SESSION'S TERMINAL EVENT: ≤ 20 SECONDS,
            // 100 ms apart — the command needs ~5, so FIFTEEN SECONDS of slack
            // stay for a broken client, whose read we then KILL by killing the
            // CHILD on the failure path below.
            let mut observed = false;
            let mut tries: i64 = 0;
            while tries < 200 {
                if done.load(std::sync::atomic::Ordering::SeqCst) {
                    observed = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
                tries += 1;
            }
            if !observed {
                stop_daemon(&mut child);
                println!(
                    "the analyze command running FIVE SECONDS never answered within the bounded 20 SECONDS: its connection's read was NOT untimeouted while in flight, or the daemon died mid-command"
                );
                cleanup(&dir);
                assert!(false);
            }
            if open_failed.load(std::sync::atomic::Ordering::SeqCst) {
                stop_daemon(&mut child);
                println!(
                    "the in-flight interface could not open its session against the sleeping-analysis store"
                );
                cleanup(&dir);
                assert!(false);
            }
            let kinds = match kinds_cell.lock() {
                Err(_poisoned) => String::new(),
                Ok(held) => held.to_string(),
            };
            let mut last_kind = String::new();
            for part in kinds.split("|") {
                last_kind = part.to_string();
            }
            if last_kind != "result" {
                stop_daemon(&mut child);
                println!(
                    "the sleeping analyze ended as [{seen}], NOT a terminal `result`: the in-flight read died at the two-second window (or the command failed)",
                    seen = kinds
                );
                cleanup(&dir);
                assert!(false);
            }
            // THE WINDOW STILL IDLES THE DAEMON OUT: the result landed about
            // FIVE SECONDS into a TWO-SECOND window, so the child must go by
            // ITSELF about a window LATER — not never (the completion re-arm
            // holding the daemon forever) and not long before the answer (the
            // kinds assert above already refused that case). The bound: the
            // bounded wait must SUCCEED, and the wait's own length stays well
            // under the 20 SECONDS that would mean "the idle never came"; the
            // 250 ms accept poll and a scheduler-tolerant margin cover the
            // rest. The lower half is NOT pinned: the interface's connection
            // closes when its thread ENDS, so an EOF-driven exit may beat the
            // read-deadline exit by a hair — either way the CHILD exits on its
            // OWN, with code 0 and the lock gone, which is what this half
            // pins.
            let idle_started = std::time::Instant::now();
            if !wait_for_daemon_exit(&child, "localhost".to_string(), port) {
                stop_daemon(&mut child);
                println!(
                    "the daemon NEVER idled out after its completed command: the completion re-arm extended the shared window past the configured 2 seconds"
                );
                cleanup(&dir);
                assert!(false);
            }
            let spent = match i64::try_from(idle_started.elapsed().as_millis()) {
                Err(_reason) => 0,
                Ok(held) => held,
            };
            if spent > 10000 {
                println!(
                    "the daemon took {ms} ms to idle out after the terminal event, far past the 2 SECONDS of the configured window",
                    ms = spent.to_string()
                );
                stop_daemon(&mut child);
                cleanup(&dir);
                assert!(false);
            }
            match session_thread.join() {
                Err(_) => {
                    println!("the in-flight session thread panicked");
                    cleanup(&dir);
                    assert!(false);
                }
                Ok(_held) => {}
            }
            match child.wait() {
                Err(_) => {
                    cleanup(&dir);
                    assert!(false);
                }
                Ok(status) => match status.code() {
                    Some(held) => {
                        if held != 0 {
                            println!(
                                "the idle exit of the running-command child was exit code {code}, not the clean 0 of main.rs",
                                code = held.to_string()
                            );
                            cleanup(&dir);
                            assert!(false);
                        }
                    }
                    None => {
                        println!(
                            "the child was ended by a signal, not by its own post-command idle exit"
                        );
                        cleanup(&dir);
                        assert!(false);
                    }
                },
            }
            match core::technical::transport_cfg::read_lock(&dir) {
                core::technical::transport_cfg::LockReading::Absent => {}
                _ => {
                    println!("the lock file survived the post-command idle exit of the child");
                    cleanup(&dir);
                    assert!(false);
                }
            }
            cleanup(&dir);
        }
    }
}

// ---------------------------------------------------------------------------
// THE CROSS-STORE REFUSAL (decision I5 of plan 2026-12-15): the handshake proves
// the STORE too. A STALE lock pointing at a port held by a DIFFERENT store's
// daemon handshakes PERFECTLY on the nonce — the address IS live, and the
// interface that used to TRUST the lock pair would send its commands to the
// WRONG store. The daemon's `hello` line carries its store identity token
// (`transport_cfg::store_token`, the SHA-256 of the data-directory path), and
// the interface compares it to the token of ITS data directory BEFORE anything
// else happens: the refusal is FINAL — no spawn (the address is held by a live
// phin daemon), the foreign lock is NOT touched, and the text names the address
// and BOTH tokens.
// ---------------------------------------------------------------------------

#[cfg(test)]
fn read_text_file(path: &std::path::Path) -> String {
    match std::fs::read_to_string(path) {
        Err(_) => {
            return String::new();
        }
        Ok(text) => {
            return text;
        }
    }
}

#[cfg(test)]
struct CountingSpawner {
    pub starts: i64,
}

#[cfg(test)]
impl core::technical::transport::Spawner for CountingSpawner {
    fn start(&mut self, _executable: String, _args: Vec<String>) -> bool {
        self.starts += 1;
        // LIE ABOUT NOTHING: report the START that the counter records.
        return false;
    }
}

#[test]
fn a_stale_lock_pointing_at_another_store_daemon_is_refused_by_name_never_spawned() {
    // STORE A owns the live daemon (started exactly as the tests above start
    // theirs). STORE B is a data directory whose configuration points at the
    // SAME address, and whose lock file — written by hand here, the shape of
    // the stale lock of the bug — carries A's address AND A's current nonce.
    // B's command therefore finds a live, nonce-echoing phin daemon... of
    // another store.
    let port = free_port();
    let dir_a = scratch("xport_a".to_string());
    let daemon = start_daemon(&dir_a, "127.0.0.1".to_string(), port, 30);
    let nonce_a = daemon.nonce.to_string();
    let address_a = format!("{}:{}", daemon.host, port);

    // STORE B: same configured address, ITS OWN data directory, and a lock of
    // THE STALE SHAPE — A's address, A's live nonce.
    let dir_b = scratch("xport_b".to_string());
    match std::fs::write(
        &dir_b.join("phin.toml"),
        format!("core.address = \"{address_a}\"\n").as_str(),
    ) {
        Err(_) => {}
        Ok(_) => {}
    }
    let stale = proto::handshake::LockRecord {
        address: address_a.to_string(),
        nonce: nonce_a.to_string(),
    };
    match core::technical::transport_cfg::write_lock(&dir_b, &stale) {
        Ok(_) => {}
        Err(_) => {
            println!("the stale lock of store B could not be written");
            cleanup(&dir_a);
            cleanup(&dir_b);
            assert!(false);
        }
    }
    let lock_before = read_text_file(&core::technical::transport_cfg::lock_path(&dir_b));

    // THE INTERFACE OF STORE B, with a SPOOF SPAWNER that MUST NEVER BE
    // ASKED: the address is held by a live phin daemon, so the flow is a
    // refusal, not a replacement.
    let mut spawner = CountingSpawner { starts: 0 };
    let opened = core::technical::transport::connect_or_spawn(
        executable_path(),
        &dir_b,
        30,
        5,
        1,
        &mut spawner,
    );
    match opened.0 {
        Some(_) => {
            println!("a stale lock onto ANOTHER STORE'S daemon opened a session anyway");
            cleanup(&dir_a);
            cleanup(&dir_b);
            assert!(false);
        }
        None => {}
    }
    match &opened.1[0] {
        core::technical::transport::SessionFailure::WrongStore(address, complaint) => {
            // The refusal NAMES the configured address and BOTH tokens — the
            // user must see which daemon is standing where, and against which
            // store's identity.
            assert!(address == &address_a, "address named: {address}");
            let token_a = core::technical::transport_cfg::store_token(&dir_a);
            let token_b = core::technical::transport_cfg::store_token(&dir_b);
            assert!(
                complaint.contains(&token_a) && complaint.contains(&token_b),
                "both tokens carried in the complaint: {complaint}"
            );
            assert!(
                complaint.contains("reports store identity"),
                "the mismatch wording: {complaint}"
            );
        }
        other => {
            println!("the cross-store handshake refusal was {other:?}, not WrongStore");
            cleanup(&dir_a);
            cleanup(&dir_b);
            assert!(false);
        }
    }

    // NO SPAWN: the daemon never left the door.
    assert!(
        spawner.starts == 0,
        "the spawner was asked {n} time(s)",
        n = spawner.starts
    );

    // THE FOREIGN LOCK IS NOT TOUCHED: the stale lock of B still carries the
    // very text B wrote.
    let lock_after = read_text_file(&core::technical::transport_cfg::lock_path(&dir_b));
    assert!(
        lock_after == lock_before,
        "the stale lock of store B was rewritten by the refusal"
    );

    // THE VICTIM DAEMON STILL STANDS AT THE ADDRESS, ANSWERING AS IT DID —
    // refused-and-not-spawned means the port's owner is UNBOTHERED.
    let endpoint_a = core::technical::transport_cfg::Endpoint {
        host: daemon.host.to_string(),
        port: port,
    };
    match daemon.child {
        None => {
            println!("the daemon of store A was never up to be PROBED with");
            cleanup(&dir_a);
            cleanup(&dir_b);
            assert!(false);
        }
        Some(mut child) => {
            let probe = core::technical::transport::open_session(
                &endpoint_a,
                nonce_a.to_string(),
                core::technical::transport_cfg::store_token(&dir_a),
                5,
                1,
            );
            match probe.1 {
                core::technical::transport::Attempt::Handshook(_, _) => {}
                _ => {
                    println!("the refused interface left A's daemon unable to shake hands with A");
                    stop_daemon(&mut child);
                    cleanup(&dir_a);
                    cleanup(&dir_b);
                    assert!(false);
                }
            }
            stop_daemon(&mut child);
            match child.wait() {
                Err(_) => {}
                Ok(_) => {}
            }
        }
    }
    cleanup(&dir_a);
    cleanup(&dir_b);
}
