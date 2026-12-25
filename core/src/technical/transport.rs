//! The daemon transport and discovery of plan item 3.6 — connect-or-spawn.
//!
//! This is the transport the row of the plan puts under `core/src/technical/`
//! ("opening the stream is transport, which lives in the core", `proto`'s own
//! module doc): `state/core.lock` is written and removed, `phin.toml` is read,
//! a TCP stream is bound on `127.0.0.1`, the handshake is performed **before any
//! command**, and the socket pair is fed to the interpreter of plan items 3.4/3.5
//! (`interpret::run_session` of `core/src/protocol/interpret.rs` plus the
//! `EventSink` of plan 3.3) instead of to stdin/stdout, which
//! `core/src/main.rs` keeps for the pipe session of those items.
//!
//! # The other half of the row (plan sub-row 3.6b, the USER's decision 38)
//!
//! The CONFIG/LOCK/ENDPOINT/NONCE half of this row — the address names,
//! the `phin.toml` reading (`endpoint_from_config`), the `state/core.lock`
//! file (`lock_path`/`read_lock`/`write_lock`/`remove_lock`) and the nonce
//! mint (`mint_nonce`) — lives in the sibling module
//! `core/src/technical/transport_cfg.rs` with its OWN tests; what stays HERE is
//! the connection gate, the daemon side, the spawn seam and `connect_or_spawn`.
//! THIS module is no second home for those names and carries no re-export block:
//! it CONSUMES `transport_cfg` through ordinary `use` lines (see the comment and
//! the `use` lines below), and every caller names each module
//! DIRECTLY for the half it wants — `core/src/main.rs`'s daemon branch and
//! `core/tests/transport_lifecycle.rs` take the daemon-side and connect-or-spawn
//! items from HERE and the configuration, lock, endpoint and nonce items from
//! `core::technical::transport_cfg`.
//!
//! # What the interface docs fix
//!
//! * **Framing and carrier** (`doc/architecture/core-protocol.md`, "Transport"
//!   — framing and carrier rows): JSON-Lines
//!   over a TCP stream on `127.0.0.1`, one connection per session; the framing
//!   belongs to `proto::codec` and is reused, never re-implemented here.
//! * **Address** (`core-protocol.md`, "Transport", the address row, and
//!   `architecture.md`, "Daemon transport and discovery"): the keys
//!   `core.address` and `core.port` are TOML configuration, default
//!   `127.0.0.1:47623`; both keys are configuration, the framing (newline)
//!   is not, and the idle timeout is configurable too (`core.idle_timeout`
//!   of `data-files.md`, "Configuration (TOML)").
//! * **Lock file** (`core-protocol.md`, "Lock file and discovery",
//!   `data-files.md` ("`state/`")):
//!   `state/core.lock` inside the data directory, holding the address the daemon
//!   listens on plus its nonce; written at daemon start-up, removed on exit. The
//!   text itself is encoded and parsed by `proto/src/handshake.rs`, which is
//!   `proto`'s half of this row.
//! * **Discovery** (`architecture.md`, "Interface start-up (connect or
//!   spawn)"): a lock file that READS ->
//!   connect to the CONFIGURED address and handshake; success means REUSE and
//!   the lock is NOT removed on exit; a MISSING lock, a lock whose text gives
//!   NO usable nonce (a failed handshake by construction) or a STALE one
//!   (nothing listens at the endpoint) -> start a core daemon which binds
//!   the configured address, writes the lock and serves it; a lock that
//!   EXISTS but CANNOT BE READ (`transport_cfg`'s typed
//!   [`LockReading::Unreadable`]) is a TYPED refusal NAMING THE CONFIGURED
//!   ADDRESS with NO SPAWN — the doc's rule is that an EXISTING lock means
//!   CONNECT-and-HANDSHAKE, and NOTHING here may declare its writer GONE;
//!   a port held by an unrelated process fails the handshake and is an error
//!   NAMING THE CONFIGURED ADDRESS and no command is ever sent to it;
//!   process-id liveness is never the test, and this module never inspects
//!   a pid: the handshake IS the test. THE HANDSHAKE PROVES THE STORE TOO
//!   (decision I5): the daemon's answer carries its store identity token
//!   (`transport_cfg::store_token`), and a live phin daemon of ANOTHER store
//!   — or one reporting no identity at all — is the typed FINAL
//!   [`SessionFailure::WrongStore`] naming the address and both tokens, with
//!   NO SPAWN, because the address IS held by a live phin daemon.
//! * **Sharing** (`architecture.md`, "Daemon transport and discovery"):
//!   several interfaces share one daemon and
//!   the core serializes commands. In this build the daemon serves ONE connection
//!   at a time, so the sharing rule holds BY CONSTRUCTION: one session's
//!   interpreter loop writes its command's whole event block to its own socket
//!   before the daemon reads another connection. See the deferred item below.
//! * **Shutdown** (`core-protocol.md`: "Shutdown" and the idle-timeout rule
//!   of "Transport"): the `shutdown` command exits the daemon and removes the
//!   lock; the idle timeout does the same. A RUNNING command is not idle time:
//!   the window re-arms when a command starts AND when its terminal event is
//!   read or written AND — while a command is IN FLIGHT — at every `progress`
//!   or `log` line the sink DELIVERS (streaming progress doubles as liveness,
//!   the amended idle row of `core-protocol.md` ("Transport")); the
//!   interface's read carries NO deadline while its command is in flight
//!   (`CommandClock`, user decision 8c and 14).
//! * **Unknown input** (`core-protocol.md`, "Unknown input"): an unparseable line is
//!   answered by the interpreter and the daemon stays alive; a partial line is
//!   never resynchronized — which is also why the pending text of a peer is kept
//!   pending here, and capped (see the bound below).
//!
//! # Decisions this module had to make (doc is silent, so they are RECORDED)
//!
//! * **Idle timeout is a typed parameter, not a bare config value.** The idle
//!   timeout of `core-protocol.md` ("Transport") is what `architecture.md`'s
//!   "Daemon transport and discovery"
//!   calls "configurable, default 15 minutes"; the key that spells it is
//!   `core.idle_timeout`, which the configuration key list of
//!   `data-files.md` ("Configuration (TOML)") names too (user decision 40
//!   closed the gap 3.6c left OPEN). It is
//!   [`DEFAULT_IDLE_SECONDS`] passed down as a value, and the daemon CHILD learns
//!   it through its own argv ([--idle-timeout=...]).
//! * **The address precedence.** `core.address` may be written as the `host:port`
//!   text the lock file uses; `core.port` then OVERRIDES the port inside it,
//!   because two keys cannot both be "the address" of `core-protocol.md`'s
//!   "Transport" address row.
//! * **The lock file is read for the nonce only** (`core-protocol.md`, "Lock
//!   file and discovery"):
//!   the address inside it is compared nowhere in this build — the doc's own rule
//!   is that a lock disagreeing with the configuration FAILS the handshake, and
//!   the handshake fails by itself when the configured address holds a daemon
//!   with another nonce. Carrying the lock address into the error text is left
//!   to a later item.
//! * **The daemon mints its own nonce** (`architecture.md`, "Interface
//!   start-up (connect or spawn)": the daemon writes
//!   the lock, the interface READS it), from its own pid, the endpoint and the
//!   lock path, hashed with this package's own [`crate::technical::id`]
//!   helpers — decision 33, which also dropped `proto`'s digest-to-nonce route
//!   (it implied an undocumented channel from the interface to the child it
//!   spawns). The 16-hex-char SHAPE rule stays in `proto::handshake` as a
//!   recorded invention matching the doc example.
//! * **The session id of a connection** is derived from the lock nonce
//!   (`proto::handshake::session_id_of`) and handed to
//!   `interpret::run_session`, replacing `interpret::DEFAULT_SESSION` — decision
//!   28. `core-protocol.md` ("Handshake") fixes the value as `core-<nonce>` of
//!   the lock nonce (the `core-1` of its example is literal text kept short on
//!   purpose), which is what `proto::handshake::session_id_of` writes (the same
//!   is recorded in `proto/src/handshake.rs`).
//! * **The transport owns the handshake-before-commands obligation** (decision
//!   29/30): the interpreter cannot see ordering across a session boundary, so
//!   [`open_session`] writes the handshake frame, reads exactly ONE answer line,
//!   and hands out the connection ONLY if `proto::handshake::check_handshake_answer`
//!   answers [`proto::handshake::HandshakeCheck::Echoed`]. Nothing else is ever
//!   written to a peer that failed that check, which is what makes
//!   "never sends commands to an unknown process" (`architecture.md`,
//!   "Interface start-up (connect or spawn)")
//!   observable in the tests. THE SAME OBLIGATION RUNS THE OTHER WAY, on the
//!   daemon's own side (GitHub issue #1, the user's option 1 of 2026-12-01):
//!   [`serve_one_connection`] reads the FIRST line of every connection it serves
//!   and refuses anything but a well-formed `version` request with the ONE
//!   `error` event of [`HANDSHAKE_REQUIRED`] before a line of it can run — the
//!   gate is inside the daemon, so no local process that reaches the socket can
//!   drive a data-changing verb without ever handshaking.
//! * **The pending line is bounded here.** `proto::codec::Framing.partial` is
//!   unbounded by design (the codec stays pure), so a peer streaming without `\n`
//!   would grow it forever: [`PENDING_MAX_BYTES`] is this transport's own
//!   resource limit and exceeding it DROPS the connection with a typed reason
//!   (an invented limit, recorded; the docs fix no maximum line length).
//! * **The executable of the daemon child is DATA** (`std::process::self_exe_path`
//!   does not exist): the caller hands in its own `argv[0]`, and the
//!   integration tests hand in `CARGO_BIN_EXE_phin-core`. The daemon mode is selected
//!   in `core/src/main.rs` by the flag `--serve` — an invented flag, recorded
//!   here and in `main.rs`, which plan 6.1's CLI will adopt; the pipe session of
//!   plan items 3.4/3.5 stays the DEFAULT and its tests are unchanged.
//! * **No stderr diagnostics in this module.** The failure reason travels as
//!   typed data; `core/src/main.rs`'s daemon branch decides what a user sees, and
//!   decision 20 keeps the event stream itself free of non-protocol output.
//! * **A daemon error is reported on stderr by `main.rs`** and the exit status is
//!   the pipe session's table, which already returns 1 for a broken stream.
//! * **The decode unit is the LINE, never the read (T15).** `StreamText` keeps the
//!   bytes received after the last line end as a `Vec<u8>` and calls
//!   `String::from_utf8` ONCE per complete line, terminator removed. The framing
//!   of `proto::codec` ends a frame at `\n` and refuses an embedded newline, so
//!   the terminator is always a character boundary and a multi-byte character the
//!   kernel's buffer split across two reads survives; a per-read decode broke
//!   every non-ASCII text on the wire (the GLS warning row of the real-store
//!   probe). Reads stay ONE BYTE AT A TIME on purpose: the two pinned
//!   [`PENDING_MAX_BYTES`] tests measure the limit byte-exactly, and the
//!   read-deadline semantics of decision 39 are the same for the accumulation as
//!   for the single read it replaces. Malformed bytes inside a COMPLETE line keep
//!   the SAME typed refusal (`NOT_UTF8`, the const both readers share), now
//!   naming the line.
//!
//! # Deferred, and who owes it
//!
//! * Concurrent serving of several open sessions (threads and daemon-wide shared
//!   state): see the sharing paragraph above — the interleaving test of
//!   `core/tests/transport_lifecycle.rs` pins the ORDER that is achievable HERE
//!   and records what is NOT.
//! * Cancelling a command of a shared session, `cancel` across sessions, and the
//!   wired verbs of plan 4.x.

use std::io::Read;
use std::io::Write;
use std::net::TcpListener;
use std::net::TcpStream;
use std::time::Duration;
use std::time::Instant;

use crate::protocol::interpret;
use crate::protocol::writer::EventSink;
use crate::technical::fs_atomic;
use proto::codec::error_text;
use proto::commands::PROTOCOL_VERSION;
use proto::handshake::HandshakeCheck;
use proto::handshake::LockRecord;
use proto::handshake::check_handshake_answer;
use proto::handshake::is_wellformed_nonce;
use proto::handshake::session_id_of;
use proto::handshake::version_request_frame;
// ONLY the TESTS of this module read JSON now (the production config reading
// moved to `transport_cfg`, sub-row 3.6b) — and the tests name `Map`
// QUALIFIED, so only `Value` is imported, TEST-ONLY:
#[cfg(test)]
use serde_json::Value;

// ---------------------------------------------------------------------------
// Sub-row 3.6b (the USER's split of plan item 3.6 into 3.6a/3.6b/3.6c, decision
// 38) moved the CONFIG/LOCK/ENDPOINT/NONCE half of this row — the address
// names, the `phin.toml` reading, the `state/core.lock` file and the nonce
// mint — into the sibling module `core/src/technical/transport_cfg.rs`, with
// its OWN tests there. Sub-row 3.6c (this module, now the split is finished)
// REWIRED the two callers that still named these types through `transport::`
// — `core/src/main.rs`'s daemon branch and `core/tests/transport_lifecycle.rs`
// — onto `core::technical::transport_cfg::` DIRECTLY and deleted the temporary
// re-export block: `transport_cfg` is the single source and this module merely
// CONSUMES it, by an ordinary `use` for the names its production code calls
// plus a TEST-ONLY `use` for the names only its own tests read.
// ---------------------------------------------------------------------------

#[cfg(test)]
use crate::technical::transport_cfg::{
    CONFIG_FILE_NAME, DEFAULT_ADDRESS, LOCK_FILE_NAME, STATE_DIR_NAME,
};
use crate::technical::transport_cfg::{
    ConfigIssue, DEFAULT_PORT, Endpoint, LockReading, Removal, endpoint_complaint,
    endpoint_from_config, endpoint_text, lock_path, mint_nonce, parse_endpoint, read_lock,
    remove_lock, store_token, write_lock,
};

// [`StreamText`]'s unit tests call the TRAIT METHOD `read_text` DIRECTLY
// (`interpret::TextInput`, plan 3.4's seam), which THIS toolchain only
// resolves with the TRAIT itself in scope — production hands the stream
// to `interpret::run_session`, which reaches the seam from ITS side:
#[cfg(test)]
use crate::protocol::interpret::TextInput;

/// The idle timeout this build DEFAULTS to: 15 MINUTES without commands, per
/// `core-protocol.md` ("Transport", the idle-timeout row); it is the FALLBACK of
/// the configuration key `core.idle_timeout` of `data-files.md`,
/// "Configuration (TOML)" (user decision 40, which closed the doc gap 3.6c
/// left OPEN), and named as a constant because the
/// value crosses a process boundary: [`spawn_arguments`] hands the RESOLVED
/// value to the daemon child, which the `--idle-timeout=` flag OVERRIDES
/// the key with (`daemon_settings` reads the flag FIRST).
pub const DEFAULT_IDLE_SECONDS: i64 = 15 * 60;

/// The argv flag that selects daemon mode in `core/src/main.rs`. Invented HERE
/// (decision 35): the row of plan item 3.6 has no CLI, plan 6.1 owns the
/// user-facing one, and the daemon CHILD of this row has to be told daemon mode,
/// the endpoint, the data directory and the idle timeout SOMEHOW.
pub const DAEMON_FLAG: &str = "--serve";

/// The argv flags carrying the daemon child's parameters (see [`DAEMON_FLAG`]).
pub const ADDRESS_FLAG: &str = "--address=";
pub const PORT_FLAG: &str = "--port=";
pub const DATA_DIR_FLAG: &str = "--data-dir=";
pub const IDLE_FLAG: &str = "--idle-timeout=";

/// The largest pending, still unterminated text one connection may hold
/// ([PENDING_MAX_BYTES] in the module doc): a resource limit of THIS transport,
/// not a protocol rule.
pub const PENDING_MAX_BYTES: usize = 65_536;

/// The ONE typed refusal for bytes that are not UTF-8, carried by BOTH readers
/// of this module ([`StreamText`] and [`read_answer_line`]) and spelled once on
/// purpose: the line a peer streamed, not a byte of it, is what this transport
/// decodes (T15), so the sentence is about the LINE. A test of either reader
/// compares the text verbatim.
const NOT_UTF8: &str = "the peer sent bytes that are not UTF-8";

/// The index of the terminator that ends the FIRST complete line of the raw
/// bytes accumulated so far, `None` while no line is complete. The framing of
/// `proto::codec` (`split_lines`/`feed`) splits on `'\n'`, so this is the same
/// byte the framing splits on: the ONE place a transport decode may start.
fn terminator_index(held: &Vec<u8>) -> Option<usize> {
    let bytes: &[u8] = &held[..];
    match bytes.iter().position(|byte| *byte == b'\n') {
        None => {
            return None;
        }
        Some(at) => {
            return Some(at);
        }
    }
}

/// The `code` of the ONE refusal the handshake gate of [`serve_one_connection`]
/// writes (GitHub issue #1, the user's option 1 of 2026-12-01: the DAEMON
/// enforces the handshake). `core-protocol.md` names the code in the list of its
/// "Events" section; a code carried verbatim by
/// [`proto::event::ErrorReason::Other`] — plan 3.3's escape hatch for codes an
/// older interface must still read — rather than by an invented variant of that
/// enum.
pub const HANDSHAKE_REQUIRED: &str = "handshake-required";

/// The `text` the gate of [`serve_one_connection`] shows along with
/// [`HANDSHAKE_REQUIRED`]: what a refused peer is told, and what the Handshake
/// section of `core-protocol.md` describes.
pub const HANDSHAKE_REQUIRED_TEXT: &str =
    "the first frame of a connection must be a version handshake with a 16-hex-char nonce";
// ---------------------------------------------------------------------------
// One connection: the pair the interpreter of plan 3.4 is fed
// ---------------------------------------------------------------------------

/// The idle clock of ONE connection, SHARED by its two halves
/// ([`StreamText`] reading and [`LatchSink`] writing). It exists as ONE value
/// because the rule of `core-protocol.md` ("Transport", user decision 8c) is
/// one clock: the idle window RE-ARMS when a command STARTS and when it is
/// DONE, and the two moments are observed on OPPOSITE halves of the
/// connection — a command line ARRIVES on the read side and DEPARTS on the
/// write side, and the command's TERMINAL event (`result`, `error`,
/// `cancelled`) DEPARTS on the daemon's write side and ARRIVES on the
/// interface's read side.
///
/// `Rc`, not `Arc`: the pair of one connection never leaves its own thread in
/// this build — the daemon serves ONE session at a time, and every interface
/// drives its own connection from its own thread.
#[derive(Debug)]
pub struct CommandClock {
    /// WHEN the last COMMAND EVENT of this connection was observed — a command
    /// line read, a command line written, or a command's TERMINAL event read
    /// or written — or, WHILE a command is IN FLIGHT, the last STREAMED
    /// `progress` or `log` line DELIVERED (the amended idle row of
    /// `core-protocol.md` ("Transport": streaming progress doubles as
    /// liveness) — and the ONLY moment the read deadline is measured from:
    /// the window RESTARTS at THAT moment.
    pub last_command: Instant,

    /// Whether a command is IN FLIGHT on this connection: set when a command
    /// line goes out over [`LatchSink`], cleared when that command's terminal
    /// event arrives over [`StreamText`]. While it is SET, the blocking read of
    /// the interface carries NO read deadline at all — a RUNNING command is not
    /// idle time (decision 8c), and ANY finite in-flight deadline would kill a
    /// command longer than the window (decision 14). The liveness of the daemon
    /// is STILL detected: a dead daemon closes the socket, and a closed peer
    /// ends the read exactly as [`interpret::TextRead::Done`].
    pub in_flight: bool,
}

/// The [`CommandClock`] one connection SHARES between its read half and its
/// write half.
pub type SharedClock = std::rc::Rc<std::cell::RefCell<CommandClock>>;

/// Give one connection its OWN [`CommandClock`], started at `started` with
/// NOTHING in flight. The handshake NEVER arms the in-flight flag: the 5-
/// second handshake bounds of this module stay untouched.
fn new_command_clock(started: Instant) -> SharedClock {
    return std::rc::Rc::new(std::cell::RefCell::new(CommandClock {
        last_command: started,
        in_flight: false,
    }));
}

/// Whether an event is the TERMINAL event of a command (`core-protocol.md`,
/// "Events": `result`, `error`, `cancelled`) — the moment the idle window
/// RESTARTS at command COMPLETION (decision 8c), seen on whichever half of the
/// connection the terminal event crosses.
fn is_terminal_event(event: &proto::event::Event) -> bool {
    return match event {
        proto::event::Event::Result(_, _) => true,
        proto::event::Event::Error(_, _, _) => true,
        proto::event::Event::Cancelled(_) => true,
        _other => false,
    };
}

/// The read side of one connection: the abstract command stream
/// [`interpret::run_session`] reads, over a socket instead of over stdin.
///
/// Its idle rule (`core-protocol.md`, "Transport", decision 8c): the read
/// deadline is the REMAINDER of this connection's window measured from the
/// last COMMAND EVENT of the shared [`CommandClock`] — while the connection's
/// command is IN FLIGHT the read carries NO deadline, and the window restarts
/// at command start AND at the command's terminal event.
#[derive(Debug)]
pub struct StreamText {
    /// The socket this side reads.
    pub reader: TcpStream,

    /// The RAW BYTES received after the last line end, kept exactly as `proto`'s
    /// framing keeps a partial line — "the stream never resynchronizes on a
    /// partial line" (`core-protocol.md`, "Unknown input") — and bounded by
    /// [`PENDING_MAX_BYTES`] (see the module doc).
    ///
    /// BYTES, never text: the framing of `proto::codec` ends a line at `\n`, so
    /// the line boundary is a BYTE boundary and nothing is decoded until the
    /// line is COMPLETE. Decoding per read would break every multi-byte
    /// character the kernel's buffer splits across two reads — the defect this
    /// field's type encodes (T15: a GLS warning text such as
    /// `Kontoführungsgebühr` reached the interface as bytes of ONE line and the
    /// session died on the first split byte).
    pub pending: Vec<u8>,

    /// Set once a read failed or the peer closed its side, so nothing more can
    /// arrive. "Ended" and "failed" stay DIFFERENT, exactly as `StdinText` of
    /// `core/src/main.rs` keeps them apart, because plan 3.4's exit-code table
    /// reads that difference: [`interpret::TextRead::Done`] versus
    /// [`interpret::TextRead::Unreadable`].
    pub ended: bool,

    /// Why the stream broke, when it broke rather than ended.
    pub unreadable: String,

    /// Set when a read reached the timeout this connection was given: for a
    /// connection that is the doc's idle condition (`core-protocol.md`, "Transport"), NOT
    /// a failure, and the serve loop of the daemon reads this field.
    pub timed_out: bool,

    /// Set when the pending text was flushed as a half line at the end of the
    /// stream, so the next read says "no more text" ([`interpret::Stop
    /// .HalfLineAtEnd`] is then what the interpreter reports).
    pub flushed: bool,

    /// The idle window this side ENFORCES, in SECONDS: on the interface side
    /// ([`open_session`]) the FULL timeout, since that session owns its own clock;
    /// on a connection ACCEPTED by the daemon ([`serve_one_connection`]) the
    /// REMAINDER of the daemon's ONE shared window (decision 39: the idle
    /// window of `core-protocol.md` ("Transport") — `core.idle_timeout`, default 15 minutes —
    /// "without commands", measured from the last COMMAND LINE
    /// read ANYWHERE, so 3.6d hands a connection what is LEFT, never a fresh
    /// window).
    pub window_seconds: i64,

    /// The idle clock this side shares with the paired [`LatchSink`] of the
    /// SAME connection (decision 8c: the window RE-ARMS at command START — the
    /// command line READ HERE restarts it, and the command the interface WRITES
    /// restarts it on the sink's half — AND at command COMPLETION — the
    /// terminal event the daemon WRITES restarts it on the sink's half, and the
    /// one the interface READS restarts it HERE). ARRIVAL of a connection sets
    /// NOTHING (decision 39: it never EXTENDS the shared window); only COMMAND
    /// EVENTS do.
    pub clock: SharedClock,

    /// How many COMMAND LINES this session has READ. The daemon needs the
    /// difference between "the silence SINCE the last line read HERE" and
    /// "NOTHING was ever read HERE", in which case the WHOLE session length
    /// is the silence the shared window must LOSE (see
    /// [`serve_one_connection`]'s doc).
    pub commands_read: i64,
}

/// Hand out the next text of the connection.
///
/// A read blocks until a line end arrives, the peer closes, or the timeout of
/// [`serve_one_connection`] fires; a chunk that ends mid-line is handed out
/// ONLY at the end of the stream, where nothing can complete it any more,
/// which is what keeps the half line PENDING in the interpreter's framing
/// rather than decoded.
///
/// The bytes BEFORE a line end are accumulated RAW ([`StreamText::pending`])
/// and the COMPLETE line — every byte up to the terminator, terminator removed
/// — is decoded in ONE [`String::from_utf8`] call. The framing of
/// `proto::codec` ends a frame at `'\n'` and refuses an embedded newline, so
/// the terminator is always a character boundary and a character the kernel's
/// buffer split across two reads is whole again at the decode point. Bytes that
/// are not UTF-8 inside a complete line are the SAME typed refusal this
/// transport always gave them, now naming the line instead of a byte.
impl interpret::TextInput for StreamText {
    fn read_text(&mut self) -> interpret::TextRead {
        if self.ended {
            if self.unreadable.len() > 0 {
                return interpret::TextRead::Unreadable(self.unreadable.to_string());
            }
            return interpret::TextRead::Done;
        }
        if self.flushed {
            // The half line was already handed out; the stream is over.
            self.ended = true;
            return interpret::TextRead::Done;
        }
        loop {
            // RE-ARM the socket read deadline BEFORE EVERY blocking read — with
            // the clock of the WHOLE connection, not just this half (decision
            // 8c). WHILE A COMMAND IS IN FLIGHT the read carries NO DEADLINE at
            // all: a running command is NOT idle time, and any finite deadline
            // would kill a command longer than the window (decision 14); a dead
            // daemon still closes the socket, and the closed peer ends the read
            // as `TextRead::Done` above. OTHERWISE the deadline is the
            // REMAINDER of the window from the last COMMAND EVENT (decision 39
            // for the connection the daemon handed a REMAINDER, decision 8c for
            // the restarts), NEVER below ONE SECOND — so a session that sits
            // silent LOSES the window it was GIVEN, and the NEXT connection is
            // handed only what is LEFT by [`serve_daemon`].
            if self.clock.borrow().in_flight {
                set_untimed_read(&self.reader);
            } else {
                let since_last_command =
                    millis_between(self.clock.borrow().last_command, Instant::now());
                set_read_deadline(
                    &self.reader,
                    remaining_window_seconds(self.window_seconds, since_last_command),
                );
            }
            let mut buffer = vec![0u8];
            match self.reader.read(&mut buffer) {
                Err(reason) => {
                    let kind = reason.kind();
                    if kind == std::io::ErrorKind::WouldBlock
                        || kind == std::io::ErrorKind::TimedOut
                    {
                        // The idle timeout of this connection: the session ends
                        // CLEANly, and the field says why.
                        self.timed_out = true;
                        return interpret::TextRead::Done;
                    }
                    let message = format!("{reason}");
                    self.ended = true;
                    self.unreadable = message.to_string();
                    return interpret::TextRead::Unreadable(message);
                }
                Ok(read) => {
                    if read == 0 {
                        // End of the peer's side: a half line is handed out, and
                        // only then does the stream end.
                        self.ended = true;
                        if self.pending.len() > 0 {
                            // The half line is NOT a line: NOTHING completed it,
                            // so its BYTES are decoded as a whole, and bytes that
                            // end inside a character are the SAME typed refusal
                            // this transport gives undecodable bytes of a
                            // COMPLETE line — the shape of the older, per-byte
                            // reading this fix replaced.
                            match std::string::String::from_utf8(self.pending.to_vec()) {
                                Err(_) => {
                                    self.unreadable = NOT_UTF8.to_string();
                                    return interpret::TextRead::Unreadable(
                                        self.unreadable.to_string(),
                                    );
                                }
                                Ok(half) => {
                                    self.pending = Vec::new();
                                    self.flushed = true;
                                    return interpret::TextRead::Text(half);
                                }
                            }
                        }
                        return interpret::TextRead::Done;
                    }
                    // The bytes of one read are APPENDED, never decoded: the
                    // decode point is the line end the framing of `proto::codec`
                    // fixes for one frame, so a read that cuts a multi-byte
                    // character in half is NOTHING to this transport and the
                    // WHOLE line is decoded when its terminator arrives.
                    let held = &buffer[..read];
                    self.pending.extend_from_slice(held);
                    if self.pending.len() > PENDING_MAX_BYTES {
                        // This transport's own resource limit: a peer that
                        // streams without a line end is DROPPED rather than
                        // allowed to grow the pending text forever.
                        let shown = self.pending.len();
                        self.ended = true;
                        self.unreadable = format!(
                            "pending text exceeded {PENDING_MAX_BYTES} bytes without a line end ({shown} bytes)"
                        );
                        return interpret::TextRead::Unreadable(self.unreadable.to_string());
                    }
                    match terminator_index(&self.pending) {
                        None => {}
                        Some(at) => {
                            // The line THIS read completed, its terminator
                            // removed: the ONE decode point of this transport.
                            // `proto::codec` writes one frame per line and
                            // refuses an embedded newline, so the terminator IS
                            // the byte boundary of a character.
                            let line = &self.pending[..at];
                            match std::string::String::from_utf8(line.to_vec()) {
                                Err(_) => {
                                    // Malformed UTF-8 INSIDE a complete line: the
                                    // SAME typed refusal, now about the line
                                    // rather than about a byte (T15's pinned
                                    // taxonomy — nothing here changes).
                                    self.ended = true;
                                    self.unreadable = NOT_UTF8.to_string();
                                    return interpret::TextRead::Unreadable(
                                        self.unreadable.to_string(),
                                    );
                                }
                                Ok(decoded) => {
                                    // A COMMAND LINE HAS been read HERE: the doc's idle window
                                    // STARTS over at THIS moment (`core-protocol.md` ("Transport"): the
                                    // timeout is counted "WITHOUT commands", not "WITHOUT
                                    // interfaces"), for the read deadline of this session AND
                                    // for the daemon's shared clock (see
                                    // [`serve_one_connection`] and [`serve_daemon`]).
                                    self.clock.borrow_mut().last_command = Instant::now();
                                    self.commands_read = self.commands_read + 1;
                                    // When the line just read IS the command's TERMINAL event
                                    // (the interface's half of the connection reads the daemon's
                                    // events; on the daemon's half the line is a COMMAND, never a
                                    // terminal event, so this arm changes NOTHING), the command is
                                    // DONE: the clock ABOVE already restarted at this moment, and the
                                    // NEXT read is a BETWEEN-command read with the window's
                                    // remainder again — the read of this stream is NEVER left
                                    // untimeouted by a command that has answered (decision 8c/14).
                                    match proto::codec::decode_line(decoded.as_str()) {
                                        Ok(proto::codec::Message::Outbound(event)) => {
                                            if is_terminal_event(&event) {
                                                self.clock.borrow_mut().in_flight = false;
                                            }
                                        }
                                        _other => {}
                                    }
                                    // What the framing of `proto` is fed keeps its
                                    // terminator, exactly as the per-byte reading
                                    // handed it out, and anything AFTER this
                                    // terminator stays pending — as BYTES.
                                    let rest = self.pending[at + 1..].to_vec();
                                    self.pending = rest;
                                    let chunk = format!("{decoded}{terminator}", terminator = "\n");
                                    return interpret::TextRead::Text(chunk);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The write side of one connection: the event sink of plan 3.3 over a socket
/// instead of over stdout.
///
/// Its half of the idle rule (decision 8c): a line this sink DELIVERS is
/// observed against the shared [`CommandClock`] — an INBOUND command line
/// RE-ARMS the clock and sets the command IN FLIGHT (the interface's write
/// side), and a TERMINAL OUTBOUND event RE-ARMS the clock again and ends the
/// flight (the daemon's write side).
#[derive(Debug)]
pub struct LatchSink {
    /// The socket this side writes.
    pub writer: TcpStream,

    /// Set by the FIRST frame this sink failed to deliver, and kept, so that
    /// every later frame of the session is DROPPED: plan 3.3's writer has
    /// already counted that command as terminal and cannot observe the failure
    /// (`core/src/protocol/writer.rs` puts that obligation on the sink of plan
    /// 3.4, and states that the same obligation applies to the sink of plan 3.6).
    /// A failure of EITHER the write or the flush latches, exactly as
    /// `LatchLines` of `core/src/main.rs` does.
    pub broken: bool,

    /// The idle clock this sink SHARES with the paired [`StreamText`] of the
    /// SAME connection: the write-side moments of decision 8c (command OUT,
    /// terminal event OUT) move THIS clock, and the read side's next deadline
    /// is measured from it.
    pub clock: SharedClock,
}

impl LatchSink {
    /// Observe the line this sink JUST DELIVERED against the shared clock: an
    /// INBOUND command line (ONLY the interface writes one) RE-ARMS the window
    /// at command START and puts the command IN FLIGHT; a TERMINAL OUTBOUND
    /// event (ONLY the daemon writes one) RE-ARMS the window at command
    /// COMPLETION and ends the flight. A `progress` or `log` OUTBOUND line
    /// DELIVERED WHILE a command is IN FLIGHT RE-ARMS the window TOO —
    /// streaming progress doubles as liveness (`core-protocol.md`
    /// ("Transport"), the amended idle row) — but it ENDS NOTHING: the flight
    /// stays, and a streamed line is NEVER a command and NEVER a completion.
    /// Once the flight is OVER, a streamed line touches NOTHING: the window
    /// NEVER re-arms after the terminal event, and NEVER at the handshake
    /// either — `hello`, the handshake answer and a line the codec cannot read
    /// change no clock. An UNDECODABLE line is simply not a command event (the
    /// interpreter still RECEIVED or WROTE it, and the typed refusal for it is
    /// the interpreter's, not the clock's).
    fn note_delivered_line(&mut self, line: String) {
        let text = match line.strip_suffix("\n") {
            None => line.to_string(),
            Some(cut) => cut.to_string(),
        };
        if text.len() == 0 {
            return;
        }
        match proto::codec::decode_line(text.as_str()) {
            Err(_reason) => {}
            Ok(message) => {
                let mut clock = self.clock.borrow_mut();
                match message {
                    proto::codec::Message::Inbound(_command) => {
                        clock.last_command = Instant::now();
                        clock.in_flight = true;
                    }
                    proto::codec::Message::Outbound(event) => {
                        if is_terminal_event(&event) {
                            clock.last_command = Instant::now();
                            clock.in_flight = false;
                        } else {
                            // A STREAMED `progress` or `log` line DELIVERED
                            // WHILE the command is IN FLIGHT is activity for
                            // the window (the amended idle row of
                            // `core-protocol.md` ("Transport")): streaming
                            // progress doubles as liveness, so the window
                            // RE-ARMS at it. The flight is NOT ended — this is
                            // no completion — and NOTHING here counts as a
                            // COMMAND LINE: the session-silence accounting of
                            // the accept loop (a session's Restarted versus
                            // Silent length) stays exactly what it was. After
                            // the terminal event the flight is OVER, and the
                            // flag REFUSES the arm: a streamed line can NEVER
                            // restart a finished command's window.
                            let streamed = match &event {
                                proto::event::Event::Progress(_, _, _, _, _) => true,
                                proto::event::Event::Log(_, _) => true,
                                _other => false,
                            };
                            if streamed && clock.in_flight {
                                clock.last_command = Instant::now();
                            }
                        }
                    }
                };
            }
        }
    }
}

impl EventSink for LatchSink {
    fn write_line(&mut self, line: String) {
        if self.broken {
            // Dropped on purpose: this is the line after the stream broke.
        } else {
            match self.writer.write_all(line.as_bytes()) {
                Err(_) => {
                    self.broken = true;
                }
                Ok(_) => match self.writer.flush() {
                    Err(_) => {
                        self.broken = true;
                    }
                    Ok(_) => {
                        // The line DELIVERED moves the shared clock at its own
                        // half of decision 8c — only a line that LEFT this sink
                        // may start or finish a command.
                        self.note_delivered_line(line);
                    }
                },
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The connection of one session: handshake first, then the pair
// ---------------------------------------------------------------------------

/// The pair plan 3.4's loop is fed, plus what identifies the session it belongs
/// to. [`interpret::run_session`] takes the read side and the write side
/// SEPARATELY, which is what the doc means by "the socket pair": one socket,
/// two handles (`TcpStream::try_clone` shares the file descriptor, as a socket
/// pair of a local daemon does).
#[derive(Debug)]
pub struct Connection {
    /// The abstract command stream of [`interpret::run_session`].
    pub text: StreamText,

    /// The event sink of plan 3.3, over the same socket.
    pub sink: LatchSink,

    /// The endpoint this connection was made to, as the `address=` line of
    /// `core-protocol.md` ("Lock file and discovery") writes it.
    pub address: String,

    /// The session id `proto::handshake::session_id_of` derives from the nonce
    /// this connection announced (a rule of THIS BUILD, not of
    /// `core-protocol.md`): the id names one daemon INSTANCE, so every
    /// connection to ONE instance re-derives the SAME id from that instance's
    /// lock nonce (a session that ends at the socket loses only the socket),
    /// and only a NEW instance does — the fresh spawn mints a fresh nonce
    /// under decision 33. [`open_session`] derives the id fresh from the nonce
    /// that connection announces, and the tests of this module compare
    /// `connection.session` with `session_id_of` (two live interfaces on one
    /// daemon is a case of its own).
    pub session: String,
}

/// Why one attempt at an endpoint came down to what it came down to. One enum
/// serves BOTH the reuse question of `architecture.md` ("Interface start-up
/// (connect or spawn)") and the handshake
/// obligation of `core-protocol.md` ("Handshake"), because they are the SAME procedure
/// /// seen from two sides: what cannot be commanded is what must not be asked.
#[derive(Debug, Eq, PartialEq)]
pub enum Attempt {
    /// The endpoint was reached, the version answer was read and checked, and
    /// the session pair was handed out: the texts are the version the peer
    /// reports and the session id.
    Handshook(String, String),
    /// Nothing listens at the endpoint: the connection itself failed. The texts
    /// are the endpoint and the OS's own message.
    NothingListening(String, String),
    /// Something listens, but what answers the version request is NOT a core
    /// daemon (`core-protocol.md` ("Handshake"): a nonce that does not echo or
    /// a missing answer means the listener is not our daemon). Clause (d): this
    /// transport refuses
    /// rather than commanding a foreign listener. The texts are the endpoint
    /// and the complaint [`open_session`] builds from `proto::handshake`'s
    /// `HandshakeCheck::NotEchoed` and `HandshakeCheck::NotHello` outcomes.
    NotOurDaemon(String, String),
    /// The version the peer reports does not match the version this build
    /// speaks: `proto::handshake`'s `HandshakeCheck::VersionMismatch` carrying
    /// BOTH numbers, plus the endpoint. This build reaches NO session with such
    /// a peer: [`open_session`] answers the mismatch and `refuse` turns it into
    /// the typed [`SessionFailure::VersionSpoken`], so the pair is NEVER handed
    /// out and the daemon is NOT sent a command line; a version TRANSITION is
    /// plan 3.13's ("the upgrade story"), which is why this transport neither
    /// kills the older daemon nor starts a second one at the same endpoint.
    VersionProblem(i64, i64, String),
    /// The listener handshaked OUR nonce and version, but its `store` identity
    /// token (decision I5, `core-protocol.md` "Handshake") is NOT this data
    /// directory's token: the address holds a live phin daemon of ANOTHER
    /// store — the stale-lock cross-store case the NONCE ECHO alone could never
    /// tell apart. The texts are the CONFIGURED ADDRESS, the EXPECTED token and
    /// the token the listener REPORTED, so the refusal can name both; a
    /// MALFORMED reported token (not 64 lowercase hex chars) is this same
    /// reading, carried verbatim as the reported text.
    WrongStore(String, String, String),
    /// The listener handshooked our nonce and version but reports NO store
    /// identity at all (no `store` field on the answer line — an older build):
    /// WHICH store it serves cannot be told, and guessing is forbidden. The
    /// texts are the CONFIGURED ADDRESS and the EXPECTED token, for the refusal
    /// of the SAME family ([`SessionFailure::WrongStore`]) with the doc's
    /// wording "reports no store identity".
    NoStoreIdentity(String, String),
    /// The frame naming the version request could not be written: the texts are
    /// the endpoint and the OS's own message. NOTHING was ASKED of this
    /// endpoint, which is why this is not a handshake outcome at all.
    FrameUnwritten(String, String),
    /// The stream broke before an answer line ended: endpoint, OS message.
    Broke(String, String),
    /// The answer line is not decodable by plan 3.1's codec: endpoint and
    /// `proto`'s own message.
    Undecodable(String, String),
    /// The handshake answer carries no `version` field at all, so the version
    /// THIS BUILD SPEAKS is not substituted for it (`core-protocol.md`:
    /// "Versioning" compares the handshake versions and "Handshake" fixes the
    /// `hello` payload, but NEITHER says a missing `version` may be supplied).
    /// Endpoint and session id.
    NoVersionField(String, String),
    /// The peer streamed more than [`PENDING_MAX_BYTES`] bytes without a line
    /// end: the endpoint and the size seen.
    PendingFull(String, usize),
}

/// Why a session was not handed out. Clause (d) depends on the FIRST text naming
/// the configured address, so the complaint is assembled here rather than
/// left for a caller to invent.
// `Eq` is NOT derived: [`SessionFailure::ConfigRejected`] carries a list of
// [`ConfigIssue`] complaints, and that enum lost `Eq` to its `f64`-payload
// variant — see its own derive.
#[derive(Debug, PartialEq, Clone)]
pub enum SessionFailure {
    /// Something listens at the configured address but is NOT our daemon
    /// (`architecture.md`, "Interface start-up (connect or spawn)"): the
    /// texts are the CONFIGURED ADDRESS and
    /// `proto`'s complaint. No non-handshake line was ever sent to it —
    /// see [`open_session`], which reads and checks ONE answer line before
    /// a pair exists at all.
    /// (Variant order kept: the FIRST variant stays the FIRST variant so
    /// `refuse`'s mapping and every caller's `match` are unaffected.)
    /// The `state/core.lock` file EXISTS but this build could not READ it,
    /// and `architecture.md` ("Interface start-up (connect or spawn)") states
    /// the rule for exactly this case: "A lock file that exists but cannot be
    /// read is neither an absent one nor a failed handshake: the interface
    /// reports an error naming the configured address and starts no daemon,
    /// because the daemon that wrote the lock is not known to be gone." An
    /// UNREADABLE lock never lets that handshake even be ASKED, and NOTHING
    /// here may declare the
    /// daemon that wrote it GONE (process-id liveness is NEVER the test,
    /// `architecture.md`, "Daemon transport and discovery"), so this flow
    /// REFUSES with NO SPAWN of a
    /// SECOND daemon. The texts are the CONFIGURED ADDRESS and a message
    /// ASSEMBLED by `connect_or_spawn` that EMBEDDS `std::io`'s OWN complaint
    /// (`transport_cfg`'s typed [`LockReading::Unreadable`]), namely "the lock
    /// file of [..] exists but could not be read (kind): message" — so the
    /// SECOND text is that assembled message, never the bare complaint.
    LockUnreadable(String, String),
    NotAtEndpoint(String, String),
    /// The endpoint could not be read from the configuration file; the list
    /// is [`endpoint_from_config`]'s typed complaints.
    ConfigRejected(Vec<ConfigIssue>),
    /// The peer reports a protocol version this build does not speak; a
    /// version TRANSITION is plan 3.13's, so this transport starts no
    /// second daemon at the taken address. The texts are the version seen,
    /// the version this build speaks, and the configured address.
    VersionSpoken(i64, i64, String),
    /// The daemon child of this flow could not be started at all; the texts
    /// are the configured address and the reason (an executable path that
    /// does not exist, a data directory whose path is not text — the DATA
    /// the spawn seam needs, see [`Spawner`]).
    SpawnRefused(String, String),
    /// A daemon child WAS started and it never handed out a checked
    /// handshake at the configured address within
    /// [`DEFAULT_SPAWN_WAIT_SECONDS`] (or the caller-given wait); the texts
    /// are the configured address and why the last attempt failed.
    SpawnedUnreachable(String, String),
    /// The live phin daemon answering the CONFIGURED ADDRESS serves a
    /// DIFFERENT store — its handshake answer's store identity token is not
    /// this data directory's token, or it reports no identity at all (decision
    /// I5, `core-protocol.md` "Handshake"). This is a FINAL refusal, like
    /// [`SessionFailure::NotAtEndpoint`]: the address IS held by a live phin
    /// daemon, so NOTHING here spawns a second one. The texts are the
    /// CONFIGURED ADDRESS and a message ASSEMBLED by [`refuse`] that names
    /// BOTH TOKENS (the token this data directory expects and the token the
    /// daemon reported) or states that the daemon "reports no store identity"
    /// — the second text is that assembled message, never bare tokens left for
    /// a caller to arrange.
    WrongStore(String, String),
}

/// The seam that starts the daemon child, taking the executable path and the
/// argument list as DATA (`spawn_arguments` builds them from the endpoint,
/// the data directory and the idle timeout — the flags of
/// [`DAEMON_FLAG`] and friends). A SEAM, not a direct call, because clause
/// (a) of the row's tests — "no daemon -> the SPAWN path is taken" — must
/// be observable IN-PROCESS without a process: the tests hand in a recorder
/// that stores the argv it was given and starts nothing.
pub trait Spawner {
    /// Start `executable` with `args`, and say whether the START was made.
    fn start(&mut self, executable: String, args: Vec<String>) -> bool;
}

/// The PRODUCTION spawner: `std::process::Command`, and a DROPPED `Child`
/// detaches it (toolchain fact of this row's cycle-1 log), so the daemon
/// child outlives the interface process that started it, as
/// `architecture.md` ("Interface start-up (connect or spawn)") needs ("the
/// interface starts a core daemon
/// process, which ... performs the handshake" — the DAEMON then lives on
/// for the next interface).
///
/// The child's three standard streams are DETACHED (`Stdio::null()` on
/// stdin, stdout and stderr): the daemon is a BACKGROUND process and must
/// own none of the interface's descriptors. With INHERITED stdio the child
/// kept the interface's own pipes open — `phin import | grep` hung the
/// pipe's reader until the daemon's idle timeout, and a TUI/GUI inheriting
/// a terminal would be held by a daemon that long outlives it. The daemon
/// speaks ONLY through its socket and its events, so a nulled stream loses
/// nothing (GitHub issue #11's T10 row).
#[derive(Debug)]
pub struct SpawnByArgv {}

impl Spawner for SpawnByArgv {
    fn start(&mut self, executable: String, args: Vec<String>) -> bool {
        let mut command = std::process::Command::new(&executable);
        command
            .args(&args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        match command.spawn() {
            Err(_) => {
                return false;
            }
            // The child is DROPPED on purpose: holding it would make this
            // transport the parent that must WAIT, and the daemon must
            // outlive the session that started it.
            Ok(_) => {
                return true;
            }
        }
    }
}

/// The arguments of the daemon child, as DATA: the daemon mode flag and the
/// four parameter flags ([`DAEMON_FLAG`], [`ADDRESS_FLAG`], [`PORT_FLAG`],
/// [`DATA_DIR_FLAG`], [`IDLE_FLAG`]) carrying the endpoint, the data directory
/// and the idle timeout, each flag and its value as ONE argv entry. ([`Spawner::start`]
/// takes the EXECUTABLE path separately, as DATA: `std::process::self_exe_path`
/// does NOT exist in this toolchain — E0425, a toolchain fact of this row —
/// so the CALLER's `argv[0]` is what `core/src/main.rs` hands, and the
/// integration tests hand `CARGO_BIN_EXE_phin-core`.)
///
/// [`None`] is the ONE refusal this leaves the caller: a data directory whose
/// path cannot be handed over as text at all (`to_str`), which no argument
/// could carry faithfully; `connect_or_spawn` reports it as
/// [`SessionFailure::SpawnRefused`].
pub fn spawn_arguments(
    endpoint: &Endpoint,
    data_dir: &std::path::Path,
    idle_seconds: i64,
) -> Option<Vec<String>> {
    match data_dir.to_str() {
        None => {
            return None;
        }
        Some(held) => {
            let args = [
                DAEMON_FLAG.to_string(),
                format!("{flag}{value}", flag = ADDRESS_FLAG, value = endpoint.host),
                format!(
                    "{flag}{value}",
                    flag = PORT_FLAG,
                    value = endpoint.port.to_string()
                ),
                format!(
                    "{flag}{value}",
                    flag = DATA_DIR_FLAG,
                    value = held.to_string()
                ),
                format!(
                    "{flag}{value}",
                    flag = IDLE_FLAG,
                    value = idle_seconds.to_string()
                ),
            ]
            .to_vec();
            return Some(args);
        }
    }
}

/// The wait for a freshly SPAWNED daemon to write its lock file and answer
/// the handshake at the configured address: 5 SECONDS, a RECORDED INVENTION
/// (`architecture.md`, "Interface start-up (connect or spawn)", fixes THAT
/// the interface starts the daemon and
/// handshakes the daemon it started, never how long the daemon may take to
/// appear); [`connect_or_spawn`] lets a caller pass its own value, which is
/// how the tests stay quick.
pub const DEFAULT_SPAWN_WAIT_SECONDS: i64 = 5;

/// The interval of the discovery wait's polls, milliseconds: small next to
/// the 5 SECONDS above, and the same NON-BLOCKING-poll style as the daemon
/// accept-loop (no poll primitive, no channel in this toolchain).
const DISCOVERY_POLL_MILLIS: i64 = 50;

/// Turn a refused [`Attempt`] into the typed interface failure of
/// `architecture.md`, "Interface start-up (connect or spawn)" — every text
/// naming the CONFIGURED address, and the
/// pair NEVER handed out. Clause (d)'s "no command sent" is guaranteed
/// UPSTREAM by [`open_session`], which wrote the version request frame and
/// read ONE answer line and NOTHING else before this mapping runs.
fn refuse(attempt: Attempt, address: String) -> Vec<SessionFailure> {
    match attempt {
        Attempt::NotOurDaemon(at, complaint) => {
            return [SessionFailure::NotAtEndpoint(
                at.to_string(),
                complaint.to_string(),
            )]
            .to_vec();
        }
        Attempt::Undecodable(at, complaint) => {
            return [SessionFailure::NotAtEndpoint(
                at.to_string(),
                complaint.to_string(),
            )]
            .to_vec();
        }
        Attempt::Broke(at, complaint) => {
            return [SessionFailure::NotAtEndpoint(
                at.to_string(),
                complaint.to_string(),
            )]
            .to_vec();
        }
        Attempt::FrameUnwritten(at, complaint) => {
            return [SessionFailure::NotAtEndpoint(
                at.to_string(),
                complaint.to_string(),
            )]
            .to_vec();
        }
        Attempt::PendingFull(at, seen) => {
            return [SessionFailure::NotAtEndpoint(
                at.to_string(),
                format!(
                    "the peer streamed {seen} bytes without a line end",
                    seen = seen
                ),
            )]
            .to_vec();
        }
        Attempt::NoVersionField(at, _) => {
            return [SessionFailure::NotAtEndpoint(
                at.to_string(),
                "the handshake answer carried no version field".to_string(),
            )]
            .to_vec();
        }
        Attempt::VersionProblem(seen, spoken, at) => {
            return [SessionFailure::VersionSpoken(seen, spoken, at.to_string())].to_vec();
        }
        // The WRONG-STORE family (decision I5): the listener PROVED it is a
        // phin daemon echoing this lock's nonce at this build's version — the
        // question is now WHICH store it serves, and the answer makes the
        // refusal FINAL. [`connect_or_spawn`] never reaches the SPAWN path for
        // these readings (its fall-through is `Attempt::NothingListening`
        // ONLY), and the texts below name the address and BOTH tokens, one
        // wording for a token that names another store, one for a listener
        // that reports no identity at all.
        Attempt::WrongStore(at, expected, reported) => {
            return [SessionFailure::WrongStore(
                at.to_string(),
                format!(
                    "the live daemon reports store identity [{reported}], while this data directory's store identity is [{expected}]; it serves a different store, and no second daemon is started for a taken address"
                ),
            )]
            .to_vec();
        }
        Attempt::NoStoreIdentity(at, expected) => {
            return [SessionFailure::WrongStore(
                at.to_string(),
                format!(
                    "the live daemon reports no store identity, while this data directory's store identity is [{expected}]; no second daemon is started for a taken address"
                ),
            )]
            .to_vec();
        }
        Attempt::NothingListening(at, complaint) => {
            return [SessionFailure::SpawnedUnreachable(
                at.to_string(),
                complaint.to_string(),
            )]
            .to_vec();
        }
        Attempt::Handshook(_, _) => {
            return [SessionFailure::NotAtEndpoint(
                address,
                "a handshake answered without a session pair".to_string(),
            )]
            .to_vec();
        }
    }
}

/// The interface-side discovery of `architecture.md`, "Interface start-up
/// (connect or spawn)", in one call:
///
/// * the endpoint comes from the configuration ([`endpoint_from_config`]);
/// * a readable lock file means CONNECT to the CONFIGURED address and
///   HANDSHAKE ([`open_session`]) — success is REUSE, and the lock file is
///   NOT removed here (`architecture.md`, "Interface start-up (connect or
///   spawn)": nothing on the interface side
///   of this module removes a lock; see [`remove_lock`]'s doc);
/// * a MISSING lock, a lock whose readable text gives NO usable nonce
///   (clause (c): the handshake is IMPOSSIBLE, so it FAILED by construction
///   and the fresh daemon OVERWRITES the file) or a STALE lock (NOTHING
///   listens at the endpoint) means SPAWN ([`Spawner`] with [`spawn_arguments`]
///   -built flags) and then connect + HANDSHAKE with the nonce the
///   SPAWNED daemon itself wrote; a lock that EXISTS but CANNOT BE READ
///   is the typed [`SessionFailure::LockUnreadable`] REFUSAL —
///   `architecture.md` ("Interface start-up (connect or spawn)") states that
///   an unreadable lock is neither an absent one nor a failed handshake and
///   so starts NO daemon.
///   For the SPAWN path this call RE-READS the lock after the spawn and
///   NEVER re-uses the stale nonce (decision 33 — the DAEMON mints), which is
///   clause (c)'s "lock overwritten" seen from the interface;
/// * a listener that is NOT our daemon is an error NAMING THE CONFIGURED
///   ADDRESS and NO spawn happens (the address is TAKEN,
///   `architecture.md`, "Interface start-up (connect or spawn)"), with
///   clause (d)'s "no command sent" pinned by
///   [`open_session`] writing the version request frame and reading ONE
///   answer line and NOTHING else.
///
/// A successful pair is handed to the caller ONLY after the checked answer
/// of [`open_session`], so [`interpret::run_session`] CANNOT be entered
/// before a pair exists; what the caller feeds it is clause (e)'s business.
pub fn connect_or_spawn(
    executable: String,
    data_dir: &std::path::Path,
    idle_seconds: i64,
    handshake_seconds: i64,
    spawn_wait_seconds: i64,
    spawner: &mut dyn Spawner,
) -> (Option<Connection>, Vec<SessionFailure>) {
    let endpoint_read = endpoint_from_config(data_dir);
    match endpoint_read {
        (None, issues) => {
            return (None, [SessionFailure::ConfigRejected(issues)].to_vec());
        }
        (Some(endpoint), config_issues) => {
            if config_issues.len() > 0 {
                return (
                    None,
                    [SessionFailure::ConfigRejected(config_issues)].to_vec(),
                );
            }
            let address = endpoint_text(endpoint.host.to_string(), endpoint.port);
            // The store identity token of THIS data directory (decision I5):
            // the SAME rule the daemon applies to its own data directory and
            // reports on every handshake answer, so the store check of
            // [`open_session`] tells THIS store's daemon from another store's
            // one — the stale-lock cross-store hijack, closed: a WRONG token
            // makes the refusal FINAL (the address holds a live phin daemon,
            // never a second one), and this flow still only ever SPAWNS when
            // NOTHING listens there.
            let expected_store = store_token(data_dir);
            let lock_read = read_lock(data_dir);
            let mut stale_nonce = String::new();
            match lock_read {
                LockReading::Read(record) => {
                    stale_nonce = record.nonce.to_string();
                }
                LockReading::Unreadable(kind, complaint) => {
                    // THE LOCK FILE EXISTS but this build CANNOT READ IT.
                    // `architecture.md`, "Interface start-up (connect or
                    // spawn)": "If a lock file exists, the interface connects
                    // and sends the handshake" — with the contents unreadable
                    // NO handshake can even be ASKED of the endpoint, and the
                    // SAME section states the consequence: an unreadable lock
                    // is neither an absent one nor a failed handshake, so it
                    // starts NO daemon and is reported as an error NAMING THE
                    // CONFIGURED ADDRESS. NOTHING HERE may declare the daemon
                    // that WROTE the lock GONE (process-id liveness is NEVER
                    // the test, `architecture.md`, "Daemon transport and
                    // discovery", and this module never
                    // inspects a pid), so starting a SECOND daemon is
                    // FORBIDDEN: the flow REFUSES with a typed failure NAMING
                    // THE CONFIGURED ADDRESS and NO SPAWN happens. (The
                    // OLD tuple return read this exact state as ABSENT —
                    // the bug the review of plan item 3.6b recorded.)
                    let message = format!(
                        "the lock file of [{dir}] exists but could not be read ({why}): {seen}",
                        dir = lock_path(data_dir).display(),
                        why = kind.to_string(),
                        seen = complaint
                    );
                    return (
                        None,
                        [SessionFailure::LockUnreadable(address, message)].to_vec(),
                    );
                }
                LockReading::Malformed(partial, _) => {
                    // The TEXT was READ and `proto`'s parser REFUSED it
                    // (missing/malformed VALUE, unknown or repeated key). If
                    // it STILL carries a WELLFORMED NONCE the file says WHO
                    // the daemon is, so CONNECT and HANDSHAKE as usual — a
                    // PARSE complaint is NOT a failed handshake; otherwise
                    // NO handshake is possible, which IS a FAILED HANDSHAKE
                    // (`architecture.md`, "Interface start-up (connect or
                    // spawn)"), so the SPAWN path below runs
                    // and the daemon this flow starts OVERWRITES the file —
                    // clause (c)'s "lock OVERWRITTEN" reading.
                    match partial {
                        Some(record) => {
                            if is_wellformed_nonce(&record.nonce) {
                                stale_nonce = record.nonce.to_string();
                            }
                        }
                        None => {}
                    }
                }
                LockReading::Absent => {}
            }
            if stale_nonce.len() > 0 {
                // The lock is READABLE and names a nonce: CONNECT and
                // HANDSHAKE (`architecture.md`, "Interface start-up (connect
                // or spawn)"). Success is REUSE
                // and the lock file stays (nothing here removes it).
                let attempt = open_session(
                    &endpoint,
                    stale_nonce.to_string(),
                    expected_store.to_string(),
                    handshake_seconds,
                    idle_seconds,
                );
                match attempt {
                    (Some(connection), _) => {
                        return (Some(connection), Vec::<SessionFailure>::new());
                    }
                    (None, why) => {
                        // Clause (c): ONLY the "nothing listens there" reading
                        // of the stale lock falls through to the SPAWN below
                        // ("the daemon this flow starts OVERWRITES the file");
                        // every other refusal is FINAL, the address is TAKEN
                        // (`architecture.md`, "Interface start-up (connect
                        // or spawn)"), and NO SPAWN happens.
                        match why {
                            Attempt::NothingListening(_, _) => {}
                            _ => {
                                return (None, refuse(why, address.to_string()));
                            }
                        }
                    }
                }
            }
            // The SPAWN path: clauses (a) and (c).
            let built = spawn_arguments(&endpoint, data_dir, idle_seconds);
            match built {
                None => {
                    return (None, [SessionFailure::SpawnRefused(address.to_string(), "the data directory path could not be handed to the daemon child as text".to_string())].to_vec());
                }
                Some(args) => {
                    if spawner.start(executable.to_string(), args) != true {
                        return (
                            None,
                            [SessionFailure::SpawnRefused(
                                address.to_string(),
                                "the daemon child could not be started".to_string(),
                            )]
                            .to_vec(),
                        );
                    }
                    // Wait for the SPAWNED daemon: ITS OWN fresh lock file
                    // (the nonce of the daemon that wrote it, decision 33 —
                    // the STALE nonce above is NEVER handshaked a second
                    // time), and THEN the handshake with that nonce. Waiting
                    // on the lock CHANGING is what keeps "process-id
                    // liveness is NEVER the test" (`architecture.md`,
                    // "Daemon transport and discovery") true
                    // in code, not just in prose.
                    let total_millis = spawn_wait_seconds * 1000;
                    let mut waited: i64 = 0;
                    let mut last_complaint =
                        "the spawned daemon had written no usable lock file yet".to_string();
                    loop {
                        let mut fresh_nonce = String::new();
                        match read_lock(data_dir) {
                            LockReading::Read(record) => {
                                fresh_nonce = record.nonce.to_string();
                            }
                            LockReading::Malformed(partial, _) => {
                                // A partial-but-USABLE fresh lock (a
                                // repeated or unknown KEY the parser
                                // reported while the NONCE read FINE) counts:
                                // the nonce of the daemon that WROTE it is
                                // what the handshake asks for.
                                match partial {
                                    Some(record) => {
                                        if is_wellformed_nonce(&record.nonce) {
                                            fresh_nonce = record.nonce.to_string();
                                        }
                                    }
                                    None => {}
                                }
                            }
                            // ABSENT or UNREADABLE YET: the SPAWNED daemon
                            // has not written its lock READABLY (the
                            // BOUNDED budget below decides, never a pid
                            // check).
                            _ => {}
                        }
                        if fresh_nonce.len() > 0 && fresh_nonce != stale_nonce {
                            let attempt = open_session(
                                &endpoint,
                                fresh_nonce,
                                expected_store.to_string(),
                                handshake_seconds,
                                idle_seconds,
                            );
                            match attempt {
                                (Some(connection), _) => {
                                    return (Some(connection), Vec::<SessionFailure>::new());
                                }
                                (None, why) => match why {
                                    Attempt::NothingListening(_, complaint) => {
                                        last_complaint = complaint;
                                    }
                                    _ => {
                                        return (None, refuse(why, address.to_string()));
                                    }
                                },
                            }
                        }
                        if waited >= total_millis {
                            return (None, [SessionFailure::SpawnedUnreachable(address.to_string(), format!("the spawned daemon never answered a checked handshake at [{at}] within {waited} ms: {why}", at = address.to_string(), waited = waited, why = last_complaint))].to_vec());
                        }
                        std::thread::sleep(millis_pause(DISCOVERY_POLL_MILLIS));
                        waited += DISCOVERY_POLL_MILLIS;
                    }
                }
            }
        }
    }
}

// =============================================================================
// One connection of EITHER side: the handshake that gates the pair
// =============================================================================

/// Ask an endpoint for its version, and hand out the session pair when the
/// answer says it is a core daemon of THIS build's protocol version.
///
/// The order is fixed, and the tests of this module pin it:
///
/// 1. validate the nonce with `proto::handshake::is_wellformed_nonce` — the
///    obligation `proto::handshake::version_request_frame` states on its
///    CALLER (3.6a review finding 4; `transport_cfg` states the same
///    contract): a NONCE that is not a wellformed instance id is
///    refused BEFORE the socket is even opened, as a typed
///    [`Attempt::FrameUnwritten`], and NO frame is ever asked for;
/// 2. connect, with the idle timeout of `core-protocol.md` ("Transport") set
///    as the read timeout of the socket;
/// 3. write the frame `proto::handshake::version_request_frame` builds;
/// 4. read ONE line;
/// 5. check it with `proto`'s checker,
///    `proto::handshake::check_handshake_answer`;
/// 6. only then hand the pair to the caller, so that NO command of any kind
///    reaches this transport before a checked handshake answer — clause (d)
///    and finding 1.2 turn on this, and `interpret::run_session` of plan 3.4
///    CANNOT be entered before a pair exists.
pub fn open_session(
    endpoint: &Endpoint,
    nonce: String,
    expected_store: String,
    handshake_seconds: i64,
    idle_seconds: i64,
) -> (Option<Connection>, Attempt) {
    let address = endpoint_text(endpoint.host.to_string(), endpoint.port);
    // STEP 0 of the gate — `transport_cfg`'s `parse_endpoint` WIRED INTO
    // IT (it had NO production caller, dead surface the 0-warning gate
    // cannot flag): a hand-built endpoint with an EMPTY HOST or a port
    // outside `0..65_535` names NOTHING that could be asked, so the
    // refusal is typed `Attempt.FrameUnwritten` (NOTHING was asked of
    // this endpoint — this is NOT an outcome of any peer) and NO SOCKET
    // IS OPENED AT ALL. `endpoint_from_config` refuses such an endpoint
    // upstream already; this is the CALLER-SIDE half of the same
    // contract as the nonce validation below (3.6a review finding 4).
    match parse_endpoint(endpoint.host.to_string(), endpoint.port) {
        (None, issues) => {
            let mut complaints = String::new();
            for held in issues {
                if complaints.len() > 0 {
                    complaints.push_str("; ");
                }
                complaints.push_str(&endpoint_complaint(&held));
            }
            return (None, Attempt::FrameUnwritten(address, complaints));
        }
        (Some(_), _) => {}
    }
    // 3.6a review finding 4: `version_request_frame` SWALLOWS a codec refusal
    // into `String::new` (its doc states the obligation on the CALLER), so the
    // builder of a handshake request validates the nonce FIRST — BEFORE ANY
    // SOCKET IS OPENED, so nothing can reach a peer on this build's behalf with
    // a malformed instance id. A lock file that names a bad nonce never
    // arrives this way through [`connect_or_spawn`] (`parse_lock` refuses
    // such a record, and the daemon of THIS build mints a wellformed one
    // BY CONSTRUCTION — see `transport_cfg`'s mint and its shape test);
    // this check is the CALLER-SIDE half of the contract, whatever a
    // hand-started caller hands in.
    if !is_wellformed_nonce(&nonce) {
        return (
            None,
            Attempt::FrameUnwritten(
                address,
                format!(
                    "the nonce [{held_nonce}] is not a wellformed instance id, so no version request frame was built",
                    held_nonce = nonce
                ),
            ),
        );
    }
    let socket_attempt = open_socket(endpoint);
    match socket_attempt {
        Err(reason) => {
            let message = format!("{reason}");
            return (None, Attempt::NothingListening(address, message));
        }
        Ok(socket) => {
            // The read timeout of the handshake read.
            set_read_deadline(&socket, handshake_seconds);
            match socket.try_clone() {
                Err(reason) => {
                    let message = format!("{reason}");
                    return (None, Attempt::Broke(address, message));
                }
                Ok(mut writer) => {
                    let frame = version_request_frame(&nonce);
                    if frame.len() == 0 {
                        // `version_request_frame` writes the empty string
                        // when its codec refuses; a nonce this module validates
                        // cannot produce that, so this is a refusal of THIS side
                        // to ASK, not an outcome of the peer: NOTHING was asked.
                        return (
                            None,
                            Attempt::FrameUnwritten(
                                address,
                                "the codec refused the version request frame".to_string(),
                            ),
                        );
                    }
                    match writer.write_all(frame.as_bytes()) {
                        Err(reason) => {
                            let message = format!("{reason}");
                            return (None, Attempt::FrameUnwritten(address, message));
                        }
                        Ok(_) => {
                            let answer = read_answer_line(&writer, handshake_seconds);
                            match answer {
                                AnswerLine::Expired => {
                                    return (
                                        None,
                                        Attempt::Broke(
                                            address,
                                            format!(
                                                "the answer line never ended within {handshake_seconds} seconds",
                                                handshake_seconds = handshake_seconds
                                            ),
                                        ),
                                    );
                                }
                                AnswerLine::Broken(why) => {
                                    return (None, Attempt::Broke(address, why));
                                }
                                AnswerLine::TooLong(seen) => {
                                    return (None, Attempt::PendingFull(address, seen));
                                }
                                AnswerLine::Got(line) => {
                                    match check_handshake_answer(&nonce, &line, &expected_store) {
                                        HandshakeCheck::Echoed => {
                                            // The pair goes out ONLY here. The read
                                            // timeout is widened to the idle timeout
                                            // for the session itself
                                            // (`core-protocol.md`, "Transport"):
                                            // the idle timeout IS the connection's
                                            // read timeout).
                                            set_read_deadline(&socket, idle_seconds);
                                            let session = session_id_of(&nonce);
                                            // The connection's ONE clock — read half AND
                                            // write half see the same COMMAND events
                                            // (`CommandClock`, decision 8c).
                                            let clock = new_command_clock(Instant::now());
                                            let text = StreamText {
                                                reader: socket,
                                                pending: Vec::new(),
                                                ended: false,
                                                unreadable: String::new(),
                                                timed_out: false,
                                                flushed: false,
                                                window_seconds: idle_seconds,
                                                clock: clock.clone(),
                                                commands_read: 0,
                                            };
                                            let sink = LatchSink {
                                                writer: writer,
                                                broken: false,
                                                clock: clock,
                                            };
                                            return (
                                                Some(Connection {
                                                    text: text,
                                                    sink: sink,
                                                    address: address.to_string(),
                                                    session: session.to_string(),
                                                }),
                                                Attempt::Handshook(
                                                    PROTOCOL_VERSION.to_string(),
                                                    session,
                                                ),
                                            );
                                        }
                                        HandshakeCheck::NotEchoed(sent_back, announced) => {
                                            let complaint = format!(
                                                "the listener answered the version request with the nonce [{asked_back}], not the nonce [{announced}] of this lock file: it is not our daemon",
                                                asked_back = sent_back,
                                                announced = announced
                                            );
                                            return (
                                                None,
                                                Attempt::NotOurDaemon(address, complaint),
                                            );
                                        }
                                        HandshakeCheck::NotHello(name) => {
                                            let complaint = format!(
                                                "the listener answered the version request with a [{name}] line, not a hello: it is not our daemon",
                                                name = name
                                            );
                                            return (
                                                None,
                                                Attempt::NotOurDaemon(address, complaint),
                                            );
                                        }
                                        HandshakeCheck::UnreadableAnswer(reason) => {
                                            return (
                                                None,
                                                Attempt::Undecodable(address, error_text(&reason)),
                                            );
                                        }
                                        HandshakeCheck::VersionMismatch(spoken, this_build) => {
                                            return (
                                                None,
                                                Attempt::VersionProblem(
                                                    spoken, this_build, address,
                                                ),
                                            );
                                        }
                                        // The WRONG-STORE family of decision I5:
                                        // the echo and the versions passed, so the
                                        // listener IS a phin daemon — the tokens
                                        // say it is NOT THIS STORE's one (a wrong
                                        // token, whatever its shape, and a missing
                                        // token alike). The pair stays un handed
                                        // and [`connect_or_spawn`] makes the
                                        // refusal FINAL: the address is held, a
                                        // second daemon is never spawned.
                                        HandshakeCheck::WrongStore(expected, reported) => {
                                            return (
                                                None,
                                                Attempt::WrongStore(address, expected, reported),
                                            );
                                        }
                                        HandshakeCheck::NoStoreIdentity => {
                                            return (
                                                None,
                                                Attempt::NoStoreIdentity(address, expected_store),
                                            );
                                        }
                                    }
                                }
                            }
                            // Every arm of [`AnswerLine`] returns, and every
                            // arm of the [`HandshakeCheck`] switch returns, so
                            // the scope DIVERGES without a tail: the
                            // "no version field" reading of
                            // [`Attempt::NoVersionField`] is NOT produced by
                            // `proto::handshake::check_handshake_answer` (an
                            // absent `v` means THIS build's version there, see
                            // `proto::codec::read_version`), and this module
                            // keeps that variant for a checker that GROWS such a
                            // reading rather than inventing an outcome now.
                        }
                    }
                }
            }
        }
    }
}

/// The text ONE line of the peer's stream, read for the handshake of
/// [`open_session`]: exactly one line ends the read, and the peer's timeout
/// and [`PENDING_MAX_BYTES`] bound it from both sides.
#[derive(Debug, Eq, PartialEq)]
enum AnswerLine {
    /// The one line, WITHOUT its `\\n`; anything the peer sent after the line
    /// end is NOT read here (the handshake reads ONE line and nothing else,
    /// and a peer that answered twice before being asked a second question
    /// is not this build's peer to begin with).
    Got(String),
    /// The read reached the timeout before a line end arrived.
    Expired,
    /// The stream broke (an OS failure, the peer closing its side before the
    /// line ended, or non-UTF-8 bytes): the text is the OS's complaint or a
    /// fixed sentence.
    Broken(String),
    /// The peer streamed more than [`PENDING_MAX_BYTES`] bytes without a line
    /// end: the size seen, the same bound [`StreamText`] applies to a session.
    TooLong(usize),
}

fn read_answer_line(mut reader: &TcpStream, timeout_seconds: i64) -> AnswerLine {
    set_read_deadline(&reader, timeout_seconds);
    // RAW BYTES, decoded when the line is complete (see [`StreamText`]'s
    // `read_text` and the T15 finding): the handshake answer line carries the
    // store identity token and the nonce, both ASCII today, but the reader MUST
    // NOT decode a byte that the kernel's buffer may cut in half.
    let mut pending = Vec::<u8>::new();
    loop {
        let mut buffer = vec![0u8];
        match reader.read(&mut buffer) {
            Err(reason) => {
                let kind = reason.kind();
                if kind == std::io::ErrorKind::WouldBlock || kind == std::io::ErrorKind::TimedOut {
                    return AnswerLine::Expired;
                }
                let message = format!("{reason}");
                return AnswerLine::Broken(message);
            }
            Ok(read) => {
                if read == 0 {
                    return AnswerLine::Broken(
                        "the peer closed its side before an answer line ended".to_string(),
                    );
                }
                let held = &buffer[..read];
                pending.extend_from_slice(held);
                if pending.len() > PENDING_MAX_BYTES {
                    return AnswerLine::TooLong(pending.len());
                }
                match terminator_index(&pending) {
                    None => {}
                    Some(index) => {
                        let line = &pending[..index];
                        match String::from_utf8(line.to_vec()) {
                            Err(_) => {
                                return AnswerLine::Broken(NOT_UTF8.to_string());
                            }
                            Ok(decoded) => {
                                return AnswerLine::Got(decoded);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The `Duration` of a timeout given in SECONDS (every timeout of this module
/// is an [`i64`] of seconds, the type the flags and the config carry): the
/// NON-CASTING `try_into` conversion, and a NEGATIVE value — which no caller
/// of this module may pass, the flags validate their numbers — clamps to an
/// INSTANT timeout rather than silently switching the timeout OFF.
fn timeout_value(seconds: i64) -> Option<Duration> {
    match seconds.try_into() {
        Err(_) => {
            return Some(Duration::from_secs(0));
        }
        Ok(unsigned) => {
            return Some(Duration::from_secs(unsigned));
        }
    }
}

/// The `Duration` of a pause given in MILLISECONDS (the poll intervals of
/// this module): same NON-CASTING route as [`timeout_value`].
fn millis_pause(value: i64) -> Duration {
    return match value.try_into() {
        Err(_) => Duration::from_millis(0),
        Ok(millis) => Duration::from_millis(millis),
    };
}

/// Set the read timeout of a socket, keeping the toolchain's own REPORT of
/// whether the socket accepted it: a REFUSED deadline would mean the read
/// blocks forever, which no caller of this module wants, but nothing this
/// build can DO about a refusal except let the read behave as the socket
/// chooses — the failure reason is not a protocol event, and the doc fixes
/// no error for it (`core-protocol.md` ("Transport") fixes the idle timeout,
/// not the socket's own deadline).
fn set_read_deadline(socket: &TcpStream, seconds: i64) {
    match socket.set_read_timeout(timeout_value(seconds)) {
        Err(_) => {}
        Ok(_) => {}
    }
}

/// Give a socket's read NO TIMEOUT at all: while a command is IN FLIGHT on the
/// connection, its read blocks until the peer CLOSES the socket or an answer
/// LINE completes (`core-protocol.md`, "Transport", decision 8c: a RUNNING
/// command is not idle time; decision 14: no finite in-flight deadline can
/// exist, and the CLOSE of a dead daemon is the liveness signal that ends the
/// read as `interpret::TextRead::Done`). Keeping the toolchain's REPORT of a
/// refusal is the same deal as [`set_read_deadline`]'s: this is the DEFAULT of
/// a socket anyway, so a refusal to ACCEPT the untimeouted read leaves the read
/// behaving as the socket chooses.
fn set_untimed_read(socket: &TcpStream) {
    match socket.set_read_timeout(None) {
        Err(_) => {}
        Ok(_) => {}
    }
}

/// The MILLISECONDS between two instants, SATURATED rather than WRAPPED. NO
/// `as` cast anywhere (the conversion of this toolchain's `Duration::as_millis`;
/// the facts PROVEN in the cycle-1 probe: `Instant::now()`, `Instant - Instant`
/// and `as_millis()` returning a `u128` all WORK, while
/// `Duration::milliseconds`/`as_milliseconds`/`std::time::milliseconds` DO NOT
/// EXIST, so `i64::try_from` is the ONLY total route). A duration too long for
/// an `i64` of milliseconds can only mean "far beyond any documented timeout",
/// which is exactly what the saturation reports to the two helpers below.
fn millis_between(then: Instant, now: Instant) -> i64 {
    let passed = (now - then).as_millis();
    return match i64::try_from(passed) {
        Err(_) => i64::MAX,
        Ok(held) => held,
    };
}

/// The SECONDS of an idle window LEFT, GIVEN the milliseconds ELAPSED since
/// the last COMMAND LINE: NEVER below ONE SECOND, so a window already spent
/// still produces a blocking read that REPORTS the timeout instead of a read
/// that returns instantly and looks like an end of input.
fn remaining_window_seconds(window_seconds: i64, elapsed_ms: i64) -> i64 {
    let consumed_seconds = elapsed_ms / 1000;
    if window_seconds - consumed_seconds < 1 {
        return 1;
    }
    return window_seconds - consumed_seconds;
}

/// The WHOLE SECONDS of a shared window LEFT: what [`serve_daemon`] hands
/// the NEXT connection (`(idle_millis - since_command_ms) / 1000`), with the
/// same NEVER-below-ONE-SECOND floor as [`remaining_window_seconds`].
fn whole_seconds_left(millis: i64) -> i64 {
    let seconds = millis / 1000;
    if seconds < 1 {
        return 1;
    }
    return seconds;
}

/// The length of the handshake read timeout this transport sets by default
/// ([`open_session`] takes the value; production callers pass this constant):
/// `core-protocol.md` ("Handshake") bounds the reading of the `hello` answer at
/// 5 seconds, so THIS length is the doc's, not an invention — and it stays far
/// too small to confuse the idle timeout (15 MINUTES) that "Transport" fixes.
pub const HANDSHAKE_TIMEOUT_SECONDS: i64 = 5;

/// Open the socket of an endpoint: the port of an [`Endpoint`] is an [`i64`]
/// (TOML reads integers as i64), while the toolchain binds ports as `u16`, so
/// the NON-CASTING `try_into` conversion decides whether the configured port
/// is bindable AT ALL — a port out of `0..65535` never reaches a peer, which
/// `parse_endpoint` and `endpoint_from_config` refuse upstream as well.
fn open_socket(endpoint: &Endpoint) -> Result<TcpStream, std::io::Error> {
    match bind_port(endpoint) {
        None => {
            return Err::<TcpStream, std::io::Error>(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "the configured port cannot be bound by this toolchain",
            ));
        }
        Some(short) => {
            return TcpStream::connect((endpoint.host.to_string(), short));
        }
    }
}

/// The port of an endpoint as the value the toolchain binds and connects
/// with: see [`open_socket`] and [`bind_listener`].
fn bind_port(endpoint: &Endpoint) -> Option<u16> {
    return match endpoint.port.try_into() {
        Err(_) => None,
        Ok(short) => Some(short),
    };
}

// =============================================================================
// The daemon side: start-up, serving, idle exit, lock removal
// =============================================================================

/// The text of plan 2.5's [`crate::technical::fs_atomic::WriteError`]: it is a
/// typed error WITHOUT a `Display` (its data is the path, the
/// [`std::io::ErrorKind`] and the OS text of the failed step), so the transport
/// renders it itself rather than let the lock's failure reason be lost.
fn write_failure_text(reason: &fs_atomic::WriteError) -> String {
    match reason {
        fs_atomic::WriteError::DirectoryRejected(path, kind, text) => {
            return format!(
                "the directory of [{at}] was refused ({why}): {text}",
                at = path.display(),
                why = kind.to_string(),
                text = text
            );
        }
        fs_atomic::WriteError::PreviousUnreadable(path, kind, text) => {
            return format!(
                "the previous lock at [{at}] could not be read ({why}): {text}",
                at = path.display(),
                why = kind.to_string(),
                text = text
            );
        }
        fs_atomic::WriteError::TempWriteFailed(path, kind, text) => {
            return format!(
                "the temporary lock file next to [{at}] could not be written ({why}): {text}",
                at = path.display(),
                why = kind.to_string(),
                text = text
            );
        }
        fs_atomic::WriteError::BackupWriteFailed(path, kind, text) => {
            return format!(
                "the backup of the previous lock at [{at}] could not be written ({why}): {text}",
                at = path.display(),
                why = kind.to_string(),
                text = text
            );
        }
        fs_atomic::WriteError::RenameFailed(path, kind, text) => {
            return format!(
                "the lock file could not be renamed into place at [{at}] ({why}): {text}",
                at = path.display(),
                why = kind.to_string(),
                text = text
            );
        }
    }
}

/// The daemon's own half of this transport: the listener it bound on the
/// configured address, the address as the lock file writes it, and the nonce
/// it minted (`architecture.md`, "Interface start-up (connect or spawn)":
/// the DAEMON writes the lock, the interface
/// READS it — decision 33, so no interface ever knows a nonce before the
/// daemon that wrote it exists). The session id every connection of THIS
/// daemon answers the handshake with is `proto::handshake::session_id_of` of
/// that nonce (decision 28: this is the per-instance id plan 3.5's
/// `DEFAULT_SESSION` placeholder waits for).
#[derive(Debug)]
pub struct DaemonHandle {
    /// The listener bound on the configured address.
    pub listener: TcpListener,
    /// The `host:port` text, the `address=` value of the lock file.
    pub address: String,
    /// The minted nonce, the `nonce=` value of the lock file.
    pub nonce: String,
    /// `session_id_of(nonce)`, handed to `interpret::run_session` per connection.
    pub session: String,
}

/// What daemon start-up came down to.
#[derive(Debug)]
pub enum DaemonStart {
    /// The listener is bound and the lock file is written: the handle carries
    /// both (the lock file is the daemon's from this moment on,
    /// `data-files.md` ("`state/`")).
    Ready(DaemonHandle),
    /// The configured address could not be bound — a port held by an unrelated
    /// process, `architecture.md`, "Interface start-up (connect or spawn)".
    /// The texts are the CONFIGURED ADDRESS
    /// and the OS's own message, and NO lock file was written, so no
    /// interface reads a daemon that is not there.
    AddressTaken(String, String),
    /// The address is bound but the lock file could not be written; the
    /// daemon cannot let interfaces discover it, so it must not serve (the
    /// texts are the address and [`write_failure_text`] of `fs_atomic`'s
    /// typed complaint).
    LockUnwritten(String, String),
}

/// The bind of the daemon's listener on the configured address
/// (`core-protocol.md`, "Transport": the carrier row, TCP on `127.0.0.1`).
fn bind_listener(endpoint: &Endpoint) -> Result<TcpListener, std::io::Error> {
    match bind_port(endpoint) {
        None => {
            return Err::<TcpListener, std::io::Error>(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "the configured port cannot be bound by this toolchain",
            ));
        }
        Some(short) => {
            return TcpListener::bind((endpoint.host.to_string(), short));
        }
    }
}

/// The seed of the daemon's nonce: its process id (`std::process::id`, the
/// toolchain's pid call), the endpoint it was told to bind, and the path of
/// the lock file it writes — see [`mint_nonce`]'s doc for why the DAEMON
/// mints from its own identity (decision 33).
pub fn daemon_nonce_seed(address: String, data_dir: &std::path::Path) -> String {
    let seed = format!(
        "{pid}:{at}:{lock}",
        pid = std::process::id().to_string(),
        at = address,
        lock = lock_path(data_dir).display()
    );
    return seed;
}

/// Start the daemon: bind, then write `state/core.lock`
/// (`core-protocol.md`'s "Lock file and discovery" and `data-files.md`'s
/// "`state/`" section), and only then serve.
///
/// The order is fixed by the docs: the lock file appears WITH the daemon,
/// never before it, so a discovery that reads a lock always finds a listener
/// behind it — until the daemon EXITS, which is exactly the stale-lock case
/// of clause (c) ([`remove_lock`] is the other half, see [`serve_daemon`]).
pub fn daemon_start(endpoint: &Endpoint, data_dir: &std::path::Path) -> DaemonStart {
    let address = endpoint_text(endpoint.host.to_string(), endpoint.port);
    let bind_attempt = bind_listener(endpoint);
    match bind_attempt {
        Err(reason) => {
            let message = format!("{reason}");
            return DaemonStart::AddressTaken(address, message);
        }
        Ok(listener) => {
            let nonce = mint_nonce(&daemon_nonce_seed(address.to_string(), data_dir));
            let session = session_id_of(&nonce.to_string());
            let record = LockRecord {
                address: address.to_string(),
                nonce: nonce.to_string(),
            };
            match write_lock(data_dir, &record) {
                Err(reason) => {
                    return DaemonStart::LockUnwritten(address, write_failure_text(&reason));
                }
                Ok(_) => {
                    // `idle_seconds` is THIS daemon's own idle timeout: it
                    // arrives through the daemon's argv from
                    // [`spawn_arguments`] (decision 34: an interface-spawned child
                    // ALWAYS gets `--idle-timeout=`, so for THIS child argv
                    // carries the value and it is not read from the child's own
                    // configuration; a `--serve` child WITHOUT the flag falls
                    // back to the `core.idle_timeout` key user decision 40
                    // added, which `data-files.md` ("Configuration (TOML)")
                    // names), and it becomes the
                    // read timeout of every connection and the accept-loop's
                    // clock in [`serve_daemon`].
                    return DaemonStart::Ready(DaemonHandle {
                        listener: listener,
                        address: address,
                        nonce: nonce.to_string(),
                        session: session,
                    });
                }
            }
        }
    }
}

/// What one served connection left the daemon to do. The TWO outcomes that
/// end the daemon are exactly the doc's two (`core-protocol.md`: "Shutdown"
/// plus the idle-timeout rule of "Transport"): the idle timeout, and the
/// `shutdown` command whose answer IS the closed stream; everything else is
/// "this interface went away, another may come".
#[derive(Debug, Eq, PartialEq)]
pub enum SessionEnd {
    /// The peer closed its side (end of stream): the session is over and the
    /// daemon stays for the next connection — which is what the live test
    /// of clause (e) turns on.
    PeerClosed,
    /// The connection's read reached the idle timeout: the 15 minutes
    /// "without commands" of `core-protocol.md` ("Transport"), seen from the
    /// socket — the daemon EXITS.
    IdleTimeout,
    /// The connection sent `shutdown`: the daemon EXITS and removes the lock
    /// (`core-protocol.md`, "Shutdown").
    ShutDown,
    /// The connection's stream broke mid-session ([`interpret::Stop::StreamBroken`]
    /// of the connection); the doc's "Unknown input ... the daemon stays
    /// alive" answers an unreadable line by ending THIS session only.
    Unreadable(String),
    /// The peer closed with a half line pending: clean as
    /// [`SessionEnd::PeerClosed`] — "the stream never resynchronizes on a
    /// partial line" and at the end of the input NOTHING can complete it; the
    /// text is that tail.
    HalfLine(String),
    /// The event sink latched: an event line could not be written (plan 3.3's
    /// obligation on the sink, see [`LatchSink`]); the session is over like
    /// a peer that vanished.
    SinkBroken,
    /// The handshake gate of GitHub issue #1 refused the connection: its FIRST
    /// line was not a well-formed `version` handshake, so exactly one `error`
    /// event carrying [`HANDSHAKE_REQUIRED`] went out and NOTHING else was read
    /// or run on that connection (`core-protocol.md` "Handshake": the handshake
    /// comes before any other command). Like [`SessionEnd::PeerClosed`] it ends
    /// THIS connection only: the daemon stays, its lock file and its idle window
    /// untouched.
    HandshakeRefused,
}

/// What one SERVED session left of the daemon's ONE shared idle window
/// (decision 39): the second half of what [`serve_one_connection`] reports,
/// and the ONLY thing the accept loop of [`serve_daemon`] advances its clock
/// with. The DISTINCTION the doc forces: `core-protocol.md` ("Transport") counts
/// timeout "WITHOUT commands", so a session that READ a command line RESETS
/// the count from THAT line — and RESETS it again at the TERMINAL event of a
/// command that completed later (decision 8c) — while a session that read
/// NOTHING AT ALL CONSUMES its whole length.
#[derive(Debug, Eq, PartialEq)]
pub enum SessionSilence {
    /// The session READ at least one COMMAND LINE: the milliseconds are the
    /// silence SINCE the last COMMAND EVENT of its clock — that line, or the
    /// terminal event of a command that completed AFTER it — which is what the
    /// shared clock BECOMES.
    Restarted(i64),
    /// The session read NO command line whatsoever: the milliseconds are the
    /// WHOLE length of the session, which the shared clock ADDS UP.
    Silent(i64),
}

/// What the handshake gate of [`serve_one_connection`] consumed at the start of
/// a connection: the raw text it read — which the interpreter is handed back
/// VERBATIM, so the session continues exactly as it did before the gate existed
/// — the FIRST complete line of that text, `None` when the stream ended before
/// one arrived, and the way the read ENDED if it ended at all (the
/// [`interpret::TextRead::Done`] or [`interpret::TextRead::Unreadable`] the gate
/// reached, handed to the loop AFTER the replay so that the END of the session
/// stays the interpreter's answer, never the gate's).
struct FirstRead {
    /// Every chunk of text the gate read, in the order it read them.
    pub raw: Option<String>,

    /// The first complete line of the connection without its `\n`, or `None`
    /// when the stream ended before a line was complete.
    pub line: Option<String>,

    /// How the read ended, when it ended at all.
    pub end: Option<interpret::TextRead>,
}

/// Read as far as the FIRST COMPLETE LINE of a served connection, through
/// [`StreamText`] itself: the read deadline, its re-arm and the idle
/// bookkeeping of decision 39 belong to the reading of a COMMAND LINE, so they
/// run on the handshake line HERE exactly as they ran when the interpreter read
/// it. [`proto::codec::Framing`] frames the chunks — the SAME framing plan 3.4's
/// loop uses — and the raw text is kept so the loop re-reads every line of what
/// was consumed, never one fewer than arrived.
fn read_first_line(text: &mut StreamText) -> FirstRead {
    let mut raw = String::new();
    let mut framing = proto::codec::Framing {
        partial: String::new(),
    };
    let mut line: Option<String> = None;
    let mut end: Option<interpret::TextRead> = None;
    loop {
        match interpret::TextInput::read_text(text) {
            interpret::TextRead::Text(chunk) => {
                raw.push_str(&chunk);
                let lines = proto::codec::feed(&mut framing, &chunk);
                // `framing` is ONLY the gate's device for finding the first
                // line; whatever else the chunk held, and any half line after
                // it, goes to the interpreter inside `raw`.
                match lines.into_iter().next() {
                    None => {}
                    Some(held) => {
                        line = Some(held.to_string());
                        break;
                    }
                }
            }
            interpret::TextRead::Done => {
                end = Some(interpret::TextRead::Done);
                break;
            }
            interpret::TextRead::Unreadable(why) => {
                end = Some(interpret::TextRead::Unreadable(why.to_string()));
                break;
            }
        }
    }
    return FirstRead {
        raw: if raw.len() > 0 { Some(raw) } else { None },
        line: line,
        end: end,
    };
}

/// Whether the FIRST line of a served connection IS the documented handshake:
/// a `version` request of the command table whose nonce
/// [`is_wellformed_nonce`] accepts. The line is read by `proto`'s codec and
/// NOTHING else, so the gate and the interpreter can never disagree about what
/// the line IS — the gate only says whether it is a handshake.
fn accepts_as_handshake(line: String) -> bool {
    match proto::codec::decode_line(&line) {
        Err(_) => {
            return false;
        }
        Ok(message) => match message {
            proto::codec::Message::Inbound(proto::command::Command::Version(nonce)) => {
                return is_wellformed_nonce(&nonce);
            }
            _ => {
                return false;
            }
        },
    }
}

/// The read side the handshake gate hands plan 3.4's loop: the text the gate
/// already consumed first, then the end of read the gate reached (if it reached
/// one), then the socket itself. NOTHING is invented — the interpreter reads the
/// bytes of the connection, framed by its own loop, and nothing a peer never
/// sent can be answered for it.
struct Replayed<'a> {
    /// The connection itself, read on after the replay is spent.
    pub inner: &'a mut StreamText,

    /// The text the gate read, handed out ONCE.
    pub replay: Option<String>,

    /// The end of read the gate reached, handed out ONCE after the replay.
    pub inner_end: Option<interpret::TextRead>,
}

impl interpret::TextInput for Replayed<'_> {
    fn read_text(&mut self) -> interpret::TextRead {
        match self.replay.take() {
            None => {}
            Some(held) => {
                return interpret::TextRead::Text(held);
            }
        }
        match self.inner_end.take() {
            None => {}
            Some(held) => {
                return held;
            }
        }
        return interpret::TextInput::read_text(self.inner);
    }
}

/// Serve ONE accepted connection: gate its FIRST line on the handshake, then
/// hand the socket pair to plan 3.4's interpreter loop —
/// [`interpret::run_session`] with the daemon's lock-DERIVED session id and its
/// OWN store identity token (decision I5: every handshake answer this daemon
/// gives carries it, so an interface can refuse a daemon of another store)
/// — exactly as [`open_session`] hands a pair to the same loop on the interface
/// side. THE HANDSHAKE IS ENFORCED HERE (GitHub issue #1, the user's option 1 of
/// 2026-12-01): `core-protocol.md`'s Handshake section says the `version`
/// handshake is performed "before any other command", and until this gate that
/// rule lived ONLY on the interface side (`open_session`), so ANY local process
/// that reached the socket could drive a data-changing verb without ever proving
/// it was talking to OUR daemon. The gate reads the first LINE of the
/// connection: a well-formed `version` request is handed to the interpreter
/// UNCHANGED (which answers it with the `hello` line exactly as before),
/// anything else is refused with the ONE `error` event of
/// [`HANDSHAKE_REQUIRED`] and the connection closes. A connection that asked
/// for NOTHING but a half line is refused by NOTHING — it asked nothing, so the
/// session ends the ordinary way with no event at all.
pub fn serve_one_connection(
    stream: TcpStream,
    window_seconds: i64,
    session: &str,
    store: &str,
    work: &mut dyn interpret::Work,
) -> (SessionEnd, SessionSilence) {
    // The listener of [`serve_daemon`] is NON-BLOCKING, and on this platform
    // the accepted socket INHERITS that, which would turn every read into an
    // instant `WouldBlock`: the accepted stream is put back to BLOCKING and
    // the read timeout of the socket IS the idle timeout of `core-protocol.md`
    // ("Transport"). It
    // is the REMAINDER `window_seconds` the daemon hands out (decision 39),
    // NOT the full timeout, and [`StreamText::read_text`] RE-ARMS it from
    // there on, so the arrival of an interface NEVER extends anything.
    match stream.set_nonblocking(false) {
        Err(_) => {}
        Ok(_) => {}
    }
    let started = Instant::now();
    set_read_deadline(&stream, window_seconds);
    match stream.try_clone() {
        Err(_) => {
            return (
                SessionEnd::Unreadable(
                    "the socket pair of the connection could not be made".to_string(),
                ),
                SessionSilence::Silent(millis_between(started, Instant::now())),
            );
        }
        Ok(writer) => {
            let clock = new_command_clock(started);
            let mut text = StreamText {
                reader: stream,
                pending: Vec::new(),
                ended: false,
                unreadable: String::new(),
                timed_out: false,
                flushed: false,
                window_seconds: window_seconds,
                clock: clock.clone(),
                commands_read: 0,
            };
            let mut sink = LatchSink {
                writer: writer,
                broken: false,
                clock: clock,
            };
            // THE GATE, ahead of EVERYTHING: the first line of the connection is
            // read here and nowhere else can an unhandshaked peer get a word in
            // (GitHub issue #1). The read goes through [`StreamText`] itself, so
            // the read deadline, the re-arm and the idle bookkeeping of decision
            // 39 run on that line EXACTLY as they did when the interpreter read
            // it; [`Replayed`] hands what was read back to the loop.
            let gate = read_first_line(&mut text);
            // A connection that completed NO line at all is NOT refused: it asked
            // for nothing, so nothing is answered and the loop ends the session as
            // it always did. A completed line must BE the handshake.
            let refused = match gate.line {
                Some(line) => !accepts_as_handshake(line),
                None => false,
            };
            if refused {
                // EXACTLY ONE event, then the socket closes: no interpreter, and
                // therefore no verb — data-changing or otherwise — ran on this
                // connection. No lock file and no store file was touched.
                match proto::codec::encode_frame(&proto::codec::Message::Outbound(
                    proto::event::Event::Error(
                        None,
                        proto::event::ErrorReason::Other(HANDSHAKE_REQUIRED.to_string()),
                        HANDSHAKE_REQUIRED_TEXT.to_string(),
                    ),
                )) {
                    Err(_) => {}
                    Ok(frame) => {
                        sink.write_line(frame);
                    }
                }
                let left = if text.commands_read > 0 {
                    SessionSilence::Restarted(millis_between(
                        text.clock.borrow().last_command,
                        Instant::now(),
                    ))
                } else {
                    SessionSilence::Silent(millis_between(started, Instant::now()))
                };
                return (SessionEnd::HandshakeRefused, left);
            }
            let stop = {
                let mut input = Replayed {
                    inner: &mut text,
                    replay: gate.raw,
                    inner_end: gate.end,
                };
                interpret::run_session(
                    &mut input,
                    &mut sink,
                    work,
                    session.to_string(),
                    Some(store.to_string()),
                )
            };
            // What the session LEFT of the SHARED window, measured FROM the
            // last COMMAND EVENT of the session's own clock — the last command
            // line it READ, or the TERMINAL event of a command that completed
            // AFTER it (decision 8c: the window restarts at completion too, so
            // the silence of a session whose command JUST completed is measured
            // from THAT completion) — or, when it read NONE, its WHOLE length,
            // because then the doc's "WITHOUT commands" ran uninterrupted
            // through this session (decision 39).
            let elapsed = millis_between(started, Instant::now());
            let left = if text.commands_read > 0 {
                SessionSilence::Restarted(millis_between(
                    text.clock.borrow().last_command,
                    Instant::now(),
                ))
            } else {
                SessionSilence::Silent(elapsed)
            };
            // The idle condition is read from the TEXT side, not from `stop`:
            // a timed-out read hands the interpreter [`interpret::TextRead::Done`]
            // (see [`StreamText`]'s `read_text`), which ends the session as
            // `EndOfInput` — the FLAG says WHICH end of input it was.
            if text.timed_out {
                return (SessionEnd::IdleTimeout, left);
            }
            match stop {
                interpret::Stop::ShutdownRequested => {
                    return (SessionEnd::ShutDown, left);
                }
                interpret::Stop::StreamBroken(why) => {
                    return (SessionEnd::Unreadable(why), left);
                }
                interpret::Stop::HalfLineAtEnd(tail) => {
                    return (SessionEnd::HalfLine(tail), left);
                }
                interpret::Stop::EndOfInput => {
                    if sink.broken {
                        return (SessionEnd::SinkBroken, left);
                    }
                    return (SessionEnd::PeerClosed, left);
                }
            }
        }
    }
}

/// What the daemon's whole life came down to; EVERY variant carries the
/// [`Removal`] of the lock file (`core-protocol.md`, "Transport", and the
/// "`state/`" rule of `data-files.md`: the lock file is removed on exit, on
/// EVERY exit path OF THE DAEMON — reuse on the interface side never removes it, see
/// [`connect_or_spawn`] and [`remove_lock`]'s docs).
#[derive(Debug, Eq, PartialEq)]
pub enum DaemonExit {
    /// The idle window ran out with no command seen: exit, as
    /// `core-protocol.md` ("Transport") orders.
    IdleExit(Removal),
    /// A connection sent `shutdown`: exit.
    ShutdownExit(Removal),
    /// The listener itself broke; the texts are the complaint and the removal.
    ListenerBroken(String, Removal),
}

/// The accept-loop's pause as a WAIT: 250 ms BEFORE the next look at the
/// NON-BLOCKING listener — small next to an idle timeout of MINUTES, so the
/// timeout's own LENGTH stays honoured while the wait needs no thread, no
/// channel and no second socket (this toolchain has no poll primitive and
/// no stdlib channel, the toolchain facts of this row's cycle-1 log). THIS is
/// ONLY the LENGTH OF THE WAIT, NEVER the clock: the WINDOW of
/// `core-protocol.md`'s "Transport" window is measured in REAL time by
/// [`millis_between`],
/// because `std::thread::sleep` OVERSHOOTS — a `Duration` is a FLOOR, so every
/// poll costs 250 ms PLUS the scheduler's overshoot. Summing the constant
/// instead of reading the clock would UNDER-count the wall time by Σ(overshoot)
/// per poll (~4-70 s over the 3600 sleeps of a 900 s idle window under normal
/// load, MINUTES under pathological load) and a purely idle daemon would OUTLIVE
/// the documented window by exactly that drift.
const ACCEPT_POLL_MILLIS: i64 = 250;

/// Serve the daemon: accept connections ONE AT A TIME and serve each
/// through [`serve_one_connection`], exiting — and REMOVING the lock file —
/// on the idle timeout or on `shutdown`.
///
/// ONE CONNECTION AT A TIME is this build's reading of the sharing rule
/// (`core-protocol.md`, "Transport", the sharing row: "the core serializes
/// commands, so commands from
/// different interfaces interleave WHOLE-COMMAND-BY-WHOLE-COMMAND, never line
/// by line"): the daemon finishes one session's event blocks — EVERY line
/// of one command's block — before it reads the next connection, so no line
/// of one interface can EVER land inside a command's block on another's
/// socket. True CONCURRENT serving of several OPEN sessions is DEFERRED
/// (see the module doc); the tests pin the interleaving THIS build DELIVERS.
pub fn serve_daemon(
    listener: &TcpListener,
    data_dir: &std::path::Path,
    idle_seconds: i64,
    work: &mut dyn interpret::Work,
    session: String,
    store: String,
) -> DaemonExit {
    match listener.set_nonblocking(true) {
        Err(_) => {}
        Ok(_) => {}
    }
    // The idle clock is ONE WINDOW (decision 39, `core-protocol.md`
    // ("Transport"), 15 minutes counted "without commands" — commands
    // ANYWHERE, in a
    // session or between them), measured in MILLISECONDS SINCE the last
    // COMMAND LINE READ. An interface merely being ACCEPTED extends NOTHING:
    // the `waited = 0;` reset 3.6c put on every accepted connection is GONE,
    // and a session's own silence is what [`serve_one_connection`] reports back
    // and this clock spends.
    let idle_millis = idle_seconds * 1000;
    let mut since_command_ms: i64 = 0;
    // The end of the PREVIOUS POLL, so each poll can ADD the milliseconds it
    // ACTUALLY TOOK (`Instant`/[`millis_between`], the same instrument the
    // session-silence half of this ONE window uses) rather than a SUM of the
    // 250 ms WAITS, which OVER-counts nothing but UNDER-counts by Σ of the
    // sleep's overshoot — see [`ACCEPT_POLL_MILLIS`]. MEASURED ON THIS BOX (the
    // reverse mutant, the sleep SUM, run 15 times at the DEFAULT thread count and
    // 5 times with `RUST_TEST_THREADS=12`): 0 runs FAILED, and the exit times of
    // the 6 SECOND-window tests moved by AT MOST 30 ms in EITHER direction (about
    // 1.3 ms per poll at 12 threads), while every margin in those tests is AT
    // LEAST 550 ms — so NO existing test can SEE the drift, whose real cost is
    // Σ(overshoot) over the 3600 polls of the documented 900 SECOND window (~4-70
    // s under normal load, MINUTES under pathological load). The bound is NOT
    // pinned by a test; the clock is fixed here because the DOC fixes the WINDOW
    // in WALL TIME.
    let mut last_poll = Instant::now();
    loop {
        match listener.accept() {
            Ok(pair) => {
                let stream = pair.0;
                // The window handed to this connection is the REMAINDER of
                // the shared one, NEVER the full timeout: after the last
                // command the daemon can outlive it by AT MOST one window,
                // so the ~2x tail 3.6c could produce (15 MINUTES in the
                // accept loop PLUS a FRESH 15 MINUTES on the socket, ~30
                // MINUTES holding `state/core.lock`) is IMPOSSIBLE.
                let window_seconds = whole_seconds_left(idle_millis - since_command_ms);
                let served = serve_one_connection(stream, window_seconds, &session, &store, work);
                match served.0 {
                    SessionEnd::IdleTimeout => {
                        return DaemonExit::IdleExit(remove_lock(data_dir));
                    }
                    SessionEnd::ShutDown => {
                        return DaemonExit::ShutdownExit(remove_lock(data_dir));
                    }
                    SessionEnd::PeerClosed => {}
                    SessionEnd::HalfLine(_) => {}
                    SessionEnd::SinkBroken => {}
                    // A refused connection ran NOTHING and ended at once: like
                    // [`SessionEnd::PeerClosed`] it leaves the daemon standing.
                    SessionEnd::HandshakeRefused => {}
                    SessionEnd::Unreadable(_) => {}
                }
                match served.1 {
                    // A COMMAND LINE WAS read inside the session: the window
                    // RESTARTS from THAT line, so the clock BECOMES the
                    // silence the session left after it.
                    SessionSilence::Restarted(held) => {
                        since_command_ms = held;
                    }
                    // NO command line at all: the WHOLE session length is
                    // silence the shared window must LOSE — ARRIVING was
                    // NEVER activity for it.
                    SessionSilence::Silent(held) => {
                        since_command_ms = since_command_ms.saturating_add(held);
                    }
                }
                // The session's own REAL time arrived in `held`, so this
                // POLL is OVER by THAT much and the NEXT one must not count
                // it twice.
                last_poll = Instant::now();
                if since_command_ms >= idle_millis {
                    // The window ran out while a session was in hand, so the
                    // daemon does NOT wait for another interface to notice:
                    // `core-protocol.md`: "Shutdown" and the idle-timeout rule
                    // of "Transport" — exit and remove the lock.
                    return DaemonExit::IdleExit(remove_lock(data_dir));
                }
            }
            Err(reason) => {
                let kind = reason.kind();
                if kind != std::io::ErrorKind::WouldBlock && kind != std::io::ErrorKind::TimedOut {
                    return DaemonExit::ListenerBroken(format!("{reason}"), remove_lock(data_dir));
                }
                std::thread::sleep(millis_pause(ACCEPT_POLL_MILLIS));
                // REAL ELAPSED TIME, not the length of the WAIT: the WINDOW of
                // `core-protocol.md` ("Transport") counts the window "without
                // commands" in
                // WALL TIME, so the clock spends what this poll ACTUALLY took
                // (the 250 ms WAIT plus the sleep's overshoot).
                let now = Instant::now();
                since_command_ms = since_command_ms.saturating_add(millis_between(last_poll, now));
                last_poll = now;
                if since_command_ms >= idle_millis {
                    return DaemonExit::IdleExit(remove_lock(data_dir));
                }
            }
        }
    }
}

/// The argv of the daemon mode of `core/src/main.rs`, as DATA: the
/// [`Spawner`] seam takes the executable path and this argument list, and
/// `main.rs` parses the SAME flags back with [`daemon_settings`] — one flag
/// table for the child and its own process, no hidden channel.
pub struct DaemonSettings {
    /// The host to bind (the `--address=` flag, else the configuration).
    pub host: String,
    /// The port to bind (the `--port=` flag, else the configuration).
    pub port: i64,
    /// The data directory (the `--data-dir=` flag, else the CURRENT
    /// DIRECTORY — `data-files.md` ("Configuration (TOML)"): "data directory
    /// (default: current directory)").
    pub data_dir: std::path::PathBuf,
    /// The idle timeout in seconds: the `--idle-timeout=` flag of THIS argv
    /// OVERRIDES the CONFIGURATION, and what the flag leaves unset falls back
    /// to the key `core.idle_timeout` of `data-files.md`
    /// ("Configuration (TOML)") (user decision 40),
    /// which itself falls back to [`DEFAULT_IDLE_SECONDS`] = the 15 MINUTES
    /// without commands of `core-protocol.md` ("Transport"). The value is
    /// EXACTLY what
    /// [`spawn_arguments`] hands the daemon child, so parent and child agree.
    pub idle_seconds: i64,
}

/// Why the daemon flags could not be read.
// `Eq` is NOT derived: [`DaemonFlagIssue::ConfigRejected`] carries a list of
// [`ConfigIssue`] complaints, and that enum lost `Eq` to its `f64`-payload
// variant — see its own derive.
#[derive(Debug, PartialEq, Clone)]
pub enum DaemonFlagIssue {
    /// A `--port=`/`--idle-timeout=` value that is not an integer; the texts
    /// are the flag and the value seen.
    NotANumber(String, String),
    /// A `--port=` outside `0..65535`.
    PortOutOfRange(i64),
    /// A `--idle-timeout=` that is ZERO or NEGATIVE: an instant idle is a
    /// daemon that exits before any interface can connect, which no documented
    /// rule asks for (RECORDED EDGE).
    IdleTooSmall(i64),
    /// The `--address=`/`--port=` flags left the address UNSET and the
    /// CONFIGURATION of `core-protocol.md` ("Transport") could not be read
    /// either; the
    /// list is [`endpoint_from_config`]'s typed complaints. (The daemon this
    /// flow SPAWNS always gets BOTH flags EXPLICITLY from [`spawn_arguments`],
    /// so this refusal only bites a hand-started daemon.)
    ConfigRejected(Vec<ConfigIssue>),
}

/// Read the daemon flags of `argv` (see [`spawn_arguments`]: the SAME
/// constants build and read the flags). A flag GIVEN TWICE: the LAST value
/// wins, the same recorded edge as a repeated lock-file key.
pub fn daemon_settings(args: Vec<String>) -> (Option<DaemonSettings>, Vec<DaemonFlagIssue>) {
    let mut host = String::new();
    let mut port = DEFAULT_PORT;
    let mut port_given = false;
    let mut idle_flag_seconds: Option<i64> = None;
    let mut data_dir = std::path::PathBuf::new();
    match std::env::current_dir() {
        Err(_) => {}
        Ok(held) => {
            data_dir = held;
        }
    }
    let mut issues = Vec::<DaemonFlagIssue>::new();
    for held in args {
        if held.starts_with(ADDRESS_FLAG) {
            match held.find("=") {
                Some(index) => {
                    host = held[index + 1..].to_string();
                }
                None => {}
            }
        }
        if held.starts_with(PORT_FLAG) {
            match held.find("=") {
                Some(index) => match held[index + 1..].to_string().parse::<i64>() {
                    Err(_) => {
                        issues.push(DaemonFlagIssue::NotANumber(
                            PORT_FLAG.to_string(),
                            held[index + 1..].to_string(),
                        ));
                    }
                    Ok(value) => {
                        if value < 0 || value > 65_535 {
                            issues.push(DaemonFlagIssue::PortOutOfRange(value));
                        } else {
                            port = value;
                            port_given = true;
                        }
                    }
                },
                None => {}
            }
        }
        if held.starts_with(DATA_DIR_FLAG) {
            match held.find("=") {
                Some(index) => {
                    data_dir = std::path::PathBuf::from(held[index + 1..].to_string());
                }
                None => {}
            }
        }
        if held.starts_with(IDLE_FLAG) {
            match held.find("=") {
                Some(index) => match held[index + 1..].to_string().parse::<i64>() {
                    Err(_) => {
                        issues.push(DaemonFlagIssue::NotANumber(
                            IDLE_FLAG.to_string(),
                            held[index + 1..].to_string(),
                        ));
                    }
                    Ok(value) => {
                        if value <= 0 {
                            issues.push(DaemonFlagIssue::IdleTooSmall(value));
                        } else {
                            idle_flag_seconds = Some(value);
                        }
                    }
                },
                None => {}
            }
        }
    }
    if issues.len() > 0 {
        return (None, issues);
    }
    // The ADDRESS precedence of the module doc: an explicit `--address=`/
    // `--port=` flag is EXPLICIT; what a flag leaves unset falls back to
    // the CONFIGURATION of `core-protocol.md` ("Transport", where the daemon
    // the interface starts wins a given flag over the matching key), which
    // falls back to the documented DEFAULT itself.
    let host_given = host.len() > 0;
    if !(host_given && port_given) {
        match endpoint_from_config(&data_dir) {
            (None, issues) => {
                return (None, [DaemonFlagIssue::ConfigRejected(issues)].to_vec());
            }
            (Some(config_endpoint), _) => {
                if !host_given {
                    host = config_endpoint.host;
                }
                if !port_given {
                    port = config_endpoint.port;
                }
            }
        }
    }
    // THE IDLE WINDOW precedence (user decision 40): an explicit
    // `--idle-timeout=` flag is EXPLICIT and WINS; what the flag leaves unset
    // falls back to the CONFIGURATION KEY `core.idle_timeout`
    // (`data-files.md`, "Configuration (TOML)", integer SECONDS), whose own
    // ABSENT case is [`DEFAULT_IDLE_SECONDS`]. A key of the WRONG type, ZERO or NEGATIVE is
    // a typed [`ConfigIssue`] list, NEVER a default.
    match idle_flag_seconds {
        Some(held) => {
            return (
                Some(DaemonSettings {
                    host: host,
                    port: port,
                    data_dir: data_dir,
                    idle_seconds: held,
                }),
                Vec::<DaemonFlagIssue>::new(),
            );
        }
        None => {}
    }
    match crate::technical::transport_cfg::idle_timeout_or_default(&data_dir) {
        (held_seconds, held_issues) => {
            if held_issues.len() > 0 {
                return (
                    None,
                    [DaemonFlagIssue::ConfigRejected(held_issues)].to_vec(),
                );
            }
            return (
                Some(DaemonSettings {
                    host: host,
                    port: port,
                    data_dir: data_dir,
                    idle_seconds: held_seconds,
                }),
                Vec::<DaemonFlagIssue>::new(),
            );
        }
    }
}

// ============================================================================
// Tests
// ============================================================================

/// A CWD-relative scratch directory under `test-scratch-transport/<process id>/<name>`, REMOVED
/// FIRST if left behind by a FAILED run, CREATED for this run WITH A BOUNDED
/// RETRY (the race documented by the review of plan item 3.6b: a SIBLING
/// test's cleanup removes the shared scratch PARENT while this test is INSIDE
/// `create_dir_all` — the creation is ATTEMPTED AT MOST FIVE TIMES so a
/// transient ENOENT under the concurrent best-effort parent removal cannot
/// fail a test), and REMOVED again at the end by [`cleanup_scratch`] — which
/// also drops the scratch parent of THIS MODULE ONLY (`test-scratch-transport`,
/// not the scratch parents of `fs_atomic`/`view`: the NEW modules of this
/// row own their OWN scratch parents, once the hygiene gate is
/// EMPTY after a test run `find . -name 'test-scratch*'` reads EMPTY). Every
/// test of this module uses a name of its OWN — `cargo test` runs the tests of
/// one binary on PARALLEL threads, so DISTINCT directories (and DISTINCT FREE
/// PORTS, see [`free_port`]) make the tests unable to collide.
///
/// THE PROCESS SEGMENT (GitHub issue #11): `cargo test` runs a test binary with
/// the PACKAGE directory as its working directory, so TWO concurrent
/// `cargo test` runs of this workspace land on the SAME
/// `test-scratch-transport/<test name>` — a lock file one run WRITES and the
/// other REMOVES, which is what made the shared-window tests below report "the
/// idle exit did not report the removal of the lock". The PROCESS ID segment is
/// what no other run can name, and it sits BELOW the module's own parent, so
/// the module-private-parent rule and the hygiene gate both still hold.
#[cfg(test)]
fn scratch_dir(name: String) -> std::path::PathBuf {
    let dir = scratch_root().join(name).to_path_buf();
    match std::fs::exists(&dir) {
        Ok(true) => match std::fs::remove_dir_all(&dir) {
            Err(_) => {}
            Ok(_) => {}
        },
        Ok(false) => {}
        Err(_) => {}
    }
    // The BOUNDED RETRY of the race the review of plan item 3.6b documented,
    // now with the leaf VERIFICATION after every attempt and the FAIL-LOUD the
    // cycle-2 review of GitHub issue #11 asked for — see [`create_scratch_dir`].
    create_scratch_dir(&dir);
    return dir;
}

#[cfg(test)]
fn cleanup_scratch(dir: &std::path::PathBuf) {
    match std::fs::remove_dir_all(&dir) {
        Err(_) => {}
        Ok(_) => {}
    }
    // This run's OWN process segment of the parent, then the parent itself:
    // both EMPTY, both best effort (a sibling test of the same run is still
    // RUNNING inside the segment, so the removal is simply REFUSED).
    match std::fs::remove_dir(scratch_root()) {
        Err(_) => {}
        Ok(_) => {}
    }
    // The EMPTY parent goes too, best effort: a sibling test still RUNNING
    // keeps the directory non-empty and this removal is simply REFUSED.
    match std::fs::remove_dir(std::path::PathBuf::from("test-scratch-transport")) {
        Err(_) => {}
        Ok(_) => {}
    }
}

/// The scratch ROOT of one test process: `test-scratch-transport/p<process id>`
/// — see [`scratch_dir`] for WHY the process segment exists (GitHub issue #11).
#[cfg(test)]
fn scratch_root() -> std::path::PathBuf {
    return std::path::PathBuf::from("test-scratch-transport")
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
        match std::fs::read_dir(std::path::PathBuf::from("test-scratch-transport")) {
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
        "cannot create the scratch directory of a transport row test after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
        dir.display()
    );
}

/// A port NO listener holds. GitHub issue #11 recorded the probe's flaw: a
/// `free_port(base)` probe BINDS, releases, and every OTHER run of the same
/// suite can be holding that very port by the time the caller binds it (the
/// base ranges of two concurrent runs are the SAME numbers). So the probe now
/// asks the OS for a port (`bind` on the ephemeral port `0`) and reads back
/// what it chose — `TcpListener::local_addr`, the accessor of this toolchain;
/// the port is then the CALLER's to bind, and the OS never hands the same one
/// to a second concurrent probe. `DEFAULT_PORT` (the documented 47623) is
/// skipped, so no test can land on the port `data-files.md` fixes.
///
/// DEVIATION recorded for the reviewer: the port is now OS-chosen rather than
/// taken from a per-test BASE range, so a failing test's log names a port that
/// is not predictable from its source — it prints the port it used.
#[cfg(test)]
fn free_port(base: i64) -> i64 {
    let mut tries: i64 = 0;
    while tries < 20 {
        let probe: Option<TcpListener> = match TcpListener::bind(("127.0.0.1", 0)) {
            Err(_) => None,
            Ok(listener) => Some(listener),
        };
        match probe {
            None => {}
            Some(listener) => {
                let held = match listener.local_addr() {
                    Err(_) => None,
                    Ok(address) => Some(address.port()),
                };
                match held {
                    None => {}
                    Some(short) => {
                        let port = short as i64;
                        if port != DEFAULT_PORT && port != base {
                            // The probe listener DROPS here, releasing the
                            // port for the caller's own bind. The TOCTOU of
                            // the fixed base range (two runs starting from
                            // the SAME base, GitHub issue #11) is gone; what
                            // REMAINS is the tiny window this drop leaves —
                            // a concurrent probe can still be handed the
                            // same number (RESIDUAL race, recorded for the
                            // follow-up issue of the daemon-bind-retry).
                            drop(listener);
                            return port;
                        }
                    }
                }
            }
        }
        tries += 1;
    }
    // The probe route gave nothing usable: the caller's own bind reports the
    // failure, and a distinct base is what its test asserts on anyway.
    return base;
}

/// The `phin.toml` of a scratch data directory, carrying the DOTTED spelling
/// of the keys `data-files.md` ("Configuration (TOML)") names, and a FREE
/// port: EVERY test of this module WRITES a configuration, so "the endpoint
/// comes from the configuration" is
/// EXERCISED rather than defaulted (planning decision 7 again).
#[cfg(test)]
fn write_config(dir: &std::path::PathBuf, port: i64) {
    let text = format!("core.address = \"127.0.0.1:{at}\"\n", at = port.to_string());
    match std::fs::write(&dir.join(CONFIG_FILE_NAME.to_string()), text) {
        Err(_) => {}
        Ok(_) => {}
    }
}

#[cfg(test)]
fn contains_string(held: &Vec<String>, needle: String) -> bool {
    for item in held {
        if item.to_string() == needle {
            return true;
        }
    }
    return false;
}

/// The ONE line a socket's peer streamed, as text (used by the fake listeners
/// below to SEE what the interface wrote BEFORE anything else).
#[cfg(test)]
fn read_all_text(mut socket: &TcpStream) -> String {
    // EVERY byte this reader saw, decoded ONCE at the END: a decode per read
    // DROPS every multi-byte character the kernel's buffer splits across two
    // reads (the T15 defect), and this reader reads the EVENT LINES of a
    // session, whose text is NOT all ASCII.
    set_read_deadline(socket, 5);
    let mut collected = Vec::<u8>::new();
    loop {
        let mut buffer = vec![0u8];
        match socket.read(&mut buffer) {
            Err(_) => {
                return String::from_utf8_lossy(&collected).into_owned();
            }
            Ok(read) => {
                if read == 0 {
                    return String::from_utf8_lossy(&collected).into_owned();
                }
                let held = &buffer[..read];
                collected.extend_from_slice(held);
            }
        }
    }
}

/// What a FAKE listener thread (the clause (b)/(c) fake daemon answering
/// `hello`, and the clause (d) FOREIGN listener answering NONCE garbage)
/// needs: bundled in a STRUCT because `std::thread::spawn` takes a ZERO-
/// ARGUMENT closure, and this toolchain's closures capture by COPY only
/// a struct argument (the `port: i64` and `answer_session: String` free-
/// variable forms E0373-borrow — probe fact).
#[cfg(test)]
struct ListenerSpec {
    pub host: String,
    pub port: i64,
    /// The `session` value the `hello` answer carries (HELLO's session is
    /// informational, so the fake answers with the session the REAL
    /// daemon of that nonce would carry).
    pub session: String,
    /// Where the FOREIGN listener writes EVERY byte it received, so the
    /// test can prove the interface sent NOTHING but the handshake line.
    pub log_path: String,
    /// `hello` answering fake vs FOREIGN garbage answering listener.
    pub answers_hello: bool,

    /// When NON-EMPTY the fake answers with THIS nonce instead of the one
    /// it was ASKED with: the peer that speaks a perfect `hello` for ANOTHER
    /// daemon (route 1 of the review findings — the NONCE ECHO of
    /// `proto::handshake::check_handshake_answer`, the comparison that answers
    /// `HandshakeCheck::NotEchoed`). EMPTY keeps the echo of the nonce
    /// received, which is what every fake of this module already does.
    pub reply_nonce: String,

    /// When POSITIVE the fake's hello CLAIMS THIS protocol version instead of
    /// [`PROTOCOL_VERSION`]: the peer that speaks a version this build does
    /// NOT (route 2 of the review findings). ZERO or NEGATIVE keeps this
    /// build's version.
    pub hello_version: i64,

    /// The `store` IDENTITY token the fake's hello carries (decision I5). When
    /// NON-EMPTY the fake answers with THIS token; EMPTY is the shape of an
    /// OLDER daemon whose answer line carries no `store` field at all — the
    /// interface then refuses with the typed wrong-store/"reports no store
    /// identity" reading rather than reusing the listener.
    pub store: String,
}

/// What a FAKE listener THREAD (the clause (b)/(c) fake daemon answering
/// `hello`, and the clause (d) FOREIGN listener answering NONCE garbage)
/// answers ON: its [`ListenerSpec`] PLUS the listener ALREADY BOUND BY THE
/// CALLING THREAD. The bind used to live INSIDE the spawned thread, so on a
/// loaded box a test could exhaust the 2 SECOND budget of
/// [`wait_for_handshake`] BEFORE that thread had bound its port and the
/// attempt came down as [`Attempt::NothingListening`]; bound HERE the port is
/// LISTENING when the starter returns, so NO wait budget can be lost to
/// thread-start latency. `None` keeps the old behaviour of a fake that got
/// NO listener at all: its thread returns at once.
#[cfg(test)]
struct BoundFakeListener {
    pub listener: Option<TcpListener>,
    pub spec: ListenerSpec,
}

/// Bind the fake's listener IN THE CALLING THREAD with the SAME port logic
/// production [`bind_listener`] uses ([`bind_port`] then `TcpListener::bind`),
/// so the fake daemon and the FOREIGN listener BEHAVE EXACTLY as before.
#[cfg(test)]
fn bind_fake_listener(spec: &ListenerSpec) -> Option<TcpListener> {
    let endpoint = Endpoint {
        host: spec.host.to_string(),
        port: spec.port,
    };
    return match bind_port(&endpoint) {
        None => {
            println!(
                "the fake listener port [{at}] is not one this toolchain can bind",
                at = spec.port.to_string()
            );
            None
        }
        Some(short) => match TcpListener::bind((spec.host.to_string(), short)) {
            Err(_) => {
                println!(
                    "the fake listener could not be bound at [{at}]",
                    at = spec.port.to_string()
                );
                None
            }
            Ok(listener) => Some(listener),
        },
    };
}

#[cfg(test)]
fn fake_listener_work(work: BoundFakeListener) {
    let spec = work.spec;
    match work.listener {
        None => {
            return;
        }
        Some(listener) => {
            loop {
                match listener.accept() {
                    Err(_) => {
                        return;
                    }
                    Ok(held) => {
                        let mut socket = held.0;
                        // EVERY byte received, RAW: the clause (d) PROOF writes
                        // the log as BYTES, so a multi-byte character the kernel
                        // split across two reads is NOT lost here (T15 — the same
                        // per-read decode defect the transport had).
                        let mut received = Vec::<u8>::new();
                        match read_answer_line(&socket, 5) {
                            AnswerLine::Got(line) => {
                                received.extend_from_slice(line.as_bytes());
                                received.push(b'\n');
                                if spec.answers_hello {
                                    let mut seen = String::new();
                                    match serde_json::from_str::<Value>(&line) {
                                        Err(_) => {}
                                        Ok(held) => match held.as_object() {
                                            None => {}
                                            Some(fields) => match fields.get("nonce") {
                                                None => {}
                                                Some(nonce_value) => match nonce_value.as_str() {
                                                    None => {}
                                                    Some(held_nonce) => {
                                                        seen = held_nonce.to_string();
                                                    }
                                                },
                                            },
                                        },
                                    }
                                    let mut asked_back = seen;
                                    if spec.reply_nonce.len() > 0 {
                                        asked_back = spec.reply_nonce.to_string();
                                    }
                                    let mut claimed_version = PROTOCOL_VERSION;
                                    if spec.hello_version > 0 {
                                        claimed_version = spec.hello_version;
                                    }
                                    // The `store` identity token of the answer:
                                    // EMPTY is the older daemon's line with NO
                                    // `store` key at all (decision I5).
                                    let answer_store = if spec.store.len() > 0 {
                                        Some(spec.store.to_string())
                                    } else {
                                        None
                                    };
                                    match proto::codec::encode_frame(
                                        &proto::codec::Message::Outbound(
                                            proto::event::Event::Hello(
                                                asked_back.to_string(),
                                                spec.session.to_string(),
                                                claimed_version,
                                                answer_store,
                                            ),
                                        ),
                                    ) {
                                        Err(_) => {}
                                        Ok(frame) => match socket.write_all(frame.as_bytes()) {
                                            Err(_) => {}
                                            Ok(_) => {}
                                        },
                                    }
                                } else {
                                    // FOREIGN: an `event` line this build
                                    // can DECODE (a `result` with its
                                    // `cmd`) but which is NOT a
                                    // `hello` — the checker's `NotHello`
                                    // reading, clause (d)'s "not our
                                    // daemon". A line this build cannot
                                    // decode at all would land on the
                                    // transport's `Undecodable` ATTEMPT
                                    // instead; BOTH readings REFUSE, and
                                    // the one here pins the
                                    // `HandshakeCheck::NotHello` path of
                                    // `proto::handshake::check_handshake_answer`.
                                    match socket.write_all(
                                        "{\"v\":1,\"event\":\"result\",\"cmd\":\"list-pending\"}\n"
                                            .to_string()
                                            .as_bytes(),
                                    ) {
                                        Err(_) => {}
                                        Ok(_) => {}
                                    }
                                }
                            }
                            _ => {
                                return;
                            }
                        }
                        if !spec.answers_hello {
                            // Drain the REST of the interface's stream
                            // (NOTHING is there when the transport
                            // behaved, and the CLOSED stream ends this
                            // loop), then write EVERY byte received to
                            // the log — the clause (d) PROOF.
                            loop {
                                let mut buffer = vec![0u8];
                                match socket.read(&mut buffer) {
                                    Err(_) => {
                                        break;
                                    }
                                    Ok(read) => {
                                        if read == 0 {
                                            break;
                                        }
                                        let held_bytes = &buffer[..read];
                                        received.extend_from_slice(held_bytes);
                                    }
                                }
                            }
                            match std::fs::write(
                                &std::path::PathBuf::from(spec.log_path.to_string()),
                                received,
                            ) {
                                Err(_) => {}
                                Ok(_) => {}
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Start a FAKE listener whose port is ALREADY LISTENING when this returns:
/// the listener is BOUND IN THE CALLING THREAD and MOVED into the thread that
/// answers on it (see [`BoundFakeListener`]).
#[cfg(test)]
fn start_listening_fake(spec: ListenerSpec) {
    let bound = bind_fake_listener(&spec);
    let work = BoundFakeListener {
        listener: bound,
        spec: spec,
    };
    std::thread::spawn(|| -> () { fake_listener_work(work) });
}

#[cfg(test)]
fn start_fake_daemon(host: String, port: i64, session: String, store: String) {
    let spec = ListenerSpec {
        host: host.to_string(),
        port: port,
        session: session.to_string(),
        log_path: String::new(),
        answers_hello: true,
        reply_nonce: String::new(),
        hello_version: 0,
        store: store.to_string(),
    };
    start_listening_fake(spec);
}

#[cfg(test)]
fn start_foreign_listener(host: String, port: i64, log_path: String) {
    let spec = ListenerSpec {
        host: host.to_string(),
        port: port,
        session: String::new(),
        log_path: log_path.to_string(),
        answers_hello: false,
        reply_nonce: String::new(),
        hello_version: 0,
        store: String::new(),
    };
    start_listening_fake(spec);
}

/// The fake interface of the DAEMON-side tests: it shows up at the listener
/// ONLY AFTER `wait_before_millis` (the accept clock has counted THAT much
/// when it arrives, which is what route 3 pins). It asks the version request
/// ONLY when told to, it may send the documented `shutdown` command line, it
/// either CLOSES its write end (the session ENDS at end-of-input) or keeps it
/// OPEN SILENTLY for `hold_millis` (the connection's READ deadline is what
/// ends it), and with `closes_read` it shuts down its OWN read end so the
/// DAEMON's writes to it DIE — the shape [`LatchSink`] breaks on. Bundled in
/// a STRUCT because `std::thread::spawn` takes a ZERO-ARGUMENT closure (the
/// toolchain fact of this row, see [`ListenerSpec`]).
#[cfg(test)]
struct QuietPeerSpec {
    pub host: String,
    pub port: i64,
    /// The nonce the version request announces, when one is sent at all.
    pub nonce: String,
    /// How long the peer waits BEFORE connecting at all, milliseconds.
    pub wait_before_millis: i64,
    /// Whether the peer asks for the version of the daemon.
    pub sends_version_request: bool,
    /// Whether the peer also sends `shutdown`.
    pub sends_shutdown: bool,
    /// Whether the peer half-closes its write end after what it sends.
    pub closes_write: bool,
    /// Whether the peer shuts down its OWN read end, so the daemon's writes
    /// to it fail: the broken pipe [`LatchSink`] latches on.
    pub closes_read: bool,
    /// How long the peer HOLDS its socket OPEN after what it writes, milliseconds.
    pub hold_millis: i64,
    /// How long the peer waits AFTER CONNECTING, BEFORE it writes anything:
    /// the accept loop has ACCEPTED it and its session's READ DEADLINE is
    /// already running, so this is the ONLY way to make a COMMAND LINE ARRIVE
    /// in the MIDDLE of a session (what 3.6d's re-arm is about).
    pub write_after_connect_millis: i64,
}

/// What the fake INTERFACE THREAD needs: its [`QuietPeerSpec`] PLUS what its
/// socket ALREADY IS — CONNECTED BY THE CALLING THREAD when the shape
/// ARRIVES IMMEDIATELY (so thread-start latency can NEVER delay the interface
/// the test is WAITING for: the connect completes into the listener's backlog,
/// the probe fact of [`socket_pair`] the two [`streamer_work`] tests below
/// already rely on), or `None` for a LATE ARRIVAL, whose connect still happens
/// IN THE THREAD because an EARLY connect would park the interface in the
/// backlog and DESTROY the arrival time these tests pin; for THAT shape
/// `anchor` is the CALLER's INSTANT at which the peer was started, so the
/// wait is measured against the CALLER's clock and thread-start latency can
/// only SHORTEN the sleep, NEVER move the arrival.
#[cfg(test)]
struct QuietPeerJob {
    pub spec: QuietPeerSpec,
    pub socket: Option<TcpStream>,
    pub anchor: Instant,
}

/// The socket this fake interface answers ON, arriving WHEN the shape says
/// it does.
#[cfg(test)]
fn peer_socket(
    connected: Option<TcpStream>,
    anchor: Instant,
    spec: &QuietPeerSpec,
) -> Option<TcpStream> {
    match connected {
        Some(socket) => {
            return Some(socket);
        }
        None => {}
    }
    let waited = millis_between(anchor, Instant::now());
    let remaining = spec.wait_before_millis - waited;
    if remaining > 0 {
        std::thread::sleep(millis_pause(remaining));
    }
    let short: u16 = spec.port.try_into().unwrap_or(0);
    match TcpStream::connect((spec.host.to_string(), short)) {
        Err(_) => {
            println!(
                "the fake interface never connected at [{at}]",
                at = spec.port.to_string()
            );
            return None;
        }
        Ok(socket) => {
            return Some(socket);
        }
    }
}

#[cfg(test)]
fn quiet_peer_work(job: QuietPeerJob) {
    let spec = job.spec;
    match peer_socket(job.socket, job.anchor, &spec) {
        None => {
            return;
        }
        Some(mut socket) => {
            if spec.closes_read {
                // Shut down FIRST: the probe fact of the sink test below is
                // that the FIRST write of the daemon is still ACCEPTED into
                // the socket buffer, its FLUSH reports OK, and the failure
                // shows up on a LATER write (`Broken pipe`).
                match socket.shutdown(std::net::Shutdown::Read) {
                    Err(_) => {}
                    Ok(_) => {}
                }
                let mut buffer = vec![0u8];
                loop {
                    match socket.read(&mut buffer) {
                        Err(_) => {
                            break;
                        }
                        Ok(held) => {
                            if held == 0 {
                                break;
                            }
                        }
                    }
                }
            }
            // The peer was ACCEPTED at connect time; this is the silence its
            // session sits through BEFORE a COMMAND LINE reaches it.
            std::thread::sleep(millis_pause(spec.write_after_connect_millis));
            if spec.sends_version_request {
                let asked_nonce = spec.nonce.to_string();
                match socket.write_all(version_request_frame(&asked_nonce).as_bytes()) {
                    Err(_) => {}
                    Ok(_) => {}
                }
            }
            if spec.sends_shutdown {
                match proto::codec::encode_frame(&proto::codec::Message::Inbound(
                    proto::command::Command::Shutdown,
                )) {
                    Err(_) => {}
                    Ok(frame) => match socket.write_all(frame.as_bytes()) {
                        Err(_) => {}
                        Ok(_) => {}
                    },
                }
            }
            if spec.closes_write {
                match socket.shutdown(std::net::Shutdown::Write) {
                    Err(_) => {}
                    Ok(_) => {}
                }
            }
            // The socket STAYS OPEN for the hold: dropping it here would
            // end the DAEMON's session at end-of-input, not at its READ
            // deadline.
            std::thread::sleep(millis_pause(spec.hold_millis));
        }
    }
}

#[cfg(test)]
fn start_quiet_peer(spec: QuietPeerSpec) {
    // The socket this interface needs is ESTABLISHED HERE whenever the shape
    // arrives at once (`wait_before_millis` ZERO), so no test can be waiting
    // on a peer thread the OS has not started; a LATE shape keeps its connect
    // IN THE THREAD, anchored to the INSTANT below, because arriving EARLIER
    // than the shape says would change WHAT the test is pinning (see
    // [`QuietPeerJob`]).
    let anchor = Instant::now();
    let mut connected: Option<TcpStream> = None;
    if spec.wait_before_millis <= 0 {
        let short: u16 = spec.port.try_into().unwrap_or(0);
        match TcpStream::connect((spec.host.to_string(), short)) {
            Err(_) => {
                println!(
                    "the fake interface could not be connected at [{at}] in the calling thread",
                    at = spec.port.to_string()
                );
            }
            Ok(socket) => {
                connected = Some(socket);
            }
        }
    }
    let job = QuietPeerJob {
        spec: spec,
        socket: connected,
        anchor: anchor,
    };
    std::thread::spawn(|| -> () { quiet_peer_work(job) });
}

/// The recorder-spawner of the SPAWN-path tests: it records the EXECUTABLE
/// path and the argument list it was HANDED (the DATA of the [`Spawner`]
/// seam) and starts NOTHING — or, for clause (c), it plays the freshly
/// STARTED daemon: it writes the new lock file and starts the
/// [`fake_daemon_work`] thread.
#[cfg(test)]
struct FakeSpawner {
    pub starts: Vec<Vec<String>>,
    pub succeed_start: bool,
    pub plays_daemon: bool,
    pub host: String,
    pub port: i64,
    pub data_dir_text: String,
    pub new_nonce: String,
    pub new_session: String,
}

#[cfg(test)]
impl Spawner for FakeSpawner {
    fn start(&mut self, executable: String, args: Vec<String>) -> bool {
        let mut recorded = [executable.to_string()].to_vec();
        for held in args {
            recorded.push(held.to_string());
        }
        self.starts.push(recorded);
        if self.plays_daemon {
            let record = LockRecord {
                address: endpoint_text(self.host.to_string(), self.port),
                nonce: self.new_nonce.to_string(),
            };
            let new_dir = std::path::PathBuf::from(self.data_dir_text.to_string());
            match write_lock(&new_dir, &record) {
                Err(_) => {}
                Ok(_) => {}
            }
            start_fake_daemon(
                self.host.to_string(),
                self.port,
                self.new_session.to_string(),
                // The fake daemon plays a REAL one: its hello carries the
                // store identity token of the data directory the spawn flow
                // hands it (`--data-dir=`), which is exactly the token the
                // interface expects from its OWN `store_token(data_dir)`
                // (decision I5) — so the reuse past the spawn stays green.
                store_token(&std::path::PathBuf::from(self.data_dir_text.to_string())),
            );
        }
        return self.succeed_start;
    }
}

// ----------------------------------------------------------------------------
// The clauses of the row, IN-PROCESS: (a) spawn path, (b) reuse, (c) stale
// lock, (d) foreign listener — (e) the in-process HALF, and (f)/(g)'s
// process-level halves live in `core/tests/transport_lifecycle.rs`.
// ----------------------------------------------------------------------------

/// A WELLFORMED store identity token the tests of this module use wherever a
/// token VALUE does not matter — the same 64-lowercase-hex shape
/// `proto::handshake::is_wellformed_store_token` fixes. Where the VALUE
/// matters (the reuse/stale clauses through `connect_or_spawn`), the token is
/// the one `store_token` computes over the test's own scratch directory, which
/// the fake daemon of [`FakeSpawner`] and the direct `start_fake_daemon` of the
/// reuse clauses both answer with.
#[cfg(test)]
const TEST_STORE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// Wait until an open session at the endpoint can be handshaked. Every fake
/// listener of this module is BOUND BY THE CALLING THREAD (see
/// [`BoundFakeListener`]), so the listener is THERE before the first attempt;
/// this loop still covers the SPAWN path of [`FakeSpawner`], whose fake daemon
/// is started by ANOTHER thread. Only `NothingListening` RETRIES; every other
/// outcome — INCLUDING a REFUSAL — means the listener is there.
#[cfg(test)]
fn wait_for_handshake(endpoint: &Endpoint, nonce: String, expected_store: String) -> Attempt {
    let mut last =
        Attempt::NothingListening(endpoint.host.to_string(), "wait exhausted".to_string());
    let mut tries: i64 = 0;
    while tries < 40 {
        let attempt = open_session(
            endpoint,
            nonce.to_string(),
            expected_store.to_string(),
            HANDSHAKE_TIMEOUT_SECONDS,
            DEFAULT_IDLE_SECONDS,
        );
        match attempt {
            (Some(_), why) => {
                return why;
            }
            (None, why) => {
                match why {
                    Attempt::NothingListening(_, _) => {}
                    _ => {
                        return why;
                    }
                }
                last = why;
            }
        }
        std::thread::sleep(millis_pause(50));
        tries += 1;
    }
    return last;
}

#[test]
fn no_daemon_and_no_lock_take_the_spawn_path_and_hand_the_child_its_flags_as_data() {
    // Clause (a): NO daemon and NO lock -> the SPAWN path is taken, and
    // the SEAM is HANDED the executable path plus the documented flag
    // list as DATA ([`spawn_arguments`]: `--serve`,
    // `--address=`, `--port=`, `--data-dir=`, `--idle-timeout=`).
    // The recorder starts NOTHING and REFUSES the START, so the typed
    // [`SessionFailure::SpawnRefused`] naming the CONFIGURED ADDRESS closes
    // the test — the spawn HAVING BEEN ATTEMPTED is what clause (a) asserts.
    let dir = scratch_dir(
        "no_daemon_and_no_lock_take_the_spawn_path_and_hand_the_child_its_flags_as_data"
            .to_string(),
    );
    let port = free_port(40201);
    write_config(&dir, port);
    let mut spawner = FakeSpawner {
        starts: Vec::<Vec<String>>::new(),
        succeed_start: false,
        plays_daemon: false,
        host: DEFAULT_ADDRESS.to_string(),
        port: port,
        data_dir_text: dir.to_string_lossy().to_string(),
        new_nonce: "aaaaaaaaaaaaaaaa".to_string(),
        new_session: String::new(),
    };
    let held = connect_or_spawn(
        "/marker/executable/handed/as/data".to_string(),
        &dir,
        DEFAULT_IDLE_SECONDS,
        HANDSHAKE_TIMEOUT_SECONDS,
        1,
        &mut spawner,
    );
    match held.0 {
        Some(_) => {
            assert!(false);
        }
        None => {}
    }
    assert!(held.1.len() == 1);
    let expected_at = endpoint_text(DEFAULT_ADDRESS.to_string(), port);
    match &held.1[0] {
        SessionFailure::SpawnRefused(at, _) => {
            assert!(at == &expected_at);
        }
        _ => {
            assert!(false);
        }
    }
    assert!(spawner.starts.len() == 1);
    let recorded = &spawner.starts[0];
    assert!(recorded[0] == "/marker/executable/handed/as/data");
    assert!(contains_string(recorded, DAEMON_FLAG.to_string()));
    assert!(contains_string(
        recorded,
        format!(
            "{flag}{host}",
            flag = ADDRESS_FLAG,
            host = DEFAULT_ADDRESS.to_string()
        )
    ));
    assert!(contains_string(
        recorded,
        format!("{flag}{value}", flag = PORT_FLAG, value = port.to_string())
    ));
    assert!(contains_string(
        recorded,
        format!(
            "{flag}{value}",
            flag = DATA_DIR_FLAG,
            value = dir.to_string_lossy().to_string()
        )
    ));
    assert!(contains_string(
        recorded,
        format!(
            "{flag}{value}",
            flag = IDLE_FLAG,
            value = DEFAULT_IDLE_SECONDS.to_string()
        )
    ));
    cleanup_scratch(&dir);
}

#[test]
fn a_spawned_daemon_that_never_answers_hands_back_a_typed_unreachable() {
    // The other half of clause (a)'s machinery: the START SUCCEEDED
    // (recorder) and NOTHING ever wrote a fresh lock nor answered at the
    // endpoint -> typed [`SessionFailure::SpawnedUnreachable`] naming the
    // CONFIGURED ADDRESS, and the STALE NONCE was never handshaked.
    let dir = scratch_dir(
        "a_spawned_daemon_that_never_answers_hands_back_a_typed_unreachable".to_string(),
    );
    let port = free_port(40251);
    write_config(&dir, port);
    let mut spawner = FakeSpawner {
        starts: Vec::<Vec<String>>::new(),
        succeed_start: true,
        plays_daemon: false,
        host: DEFAULT_ADDRESS.to_string(),
        port: port,
        data_dir_text: dir.to_string_lossy().to_string(),
        new_nonce: "aaaaaaaaaaaaaaaa".to_string(),
        new_session: String::new(),
    };
    let held = connect_or_spawn(
        "/marker/executable".to_string(),
        &dir,
        DEFAULT_IDLE_SECONDS,
        HANDSHAKE_TIMEOUT_SECONDS,
        0,
        &mut spawner,
    );
    match held.0 {
        Some(_) => {
            assert!(false);
        }
        None => {}
    }
    assert!(held.1.len() == 1);
    let expected_at = endpoint_text(DEFAULT_ADDRESS.to_string(), port);
    match &held.1[0] {
        SessionFailure::SpawnedUnreachable(at, _) => {
            assert!(at == &expected_at);
        }
        _ => {
            assert!(false);
        }
    }
    assert!(spawner.starts.len() == 1);
    cleanup_scratch(&dir);
}

#[test]
fn an_existing_daemon_is_reused_starts_no_second_core_and_keeps_the_lock_file() {
    // Clause (b): lock file present + a listener answering the handshake
    // -> REUSE. NO SECOND CORE: the recorder-spawner was never called.
    // The lock file is NOT removed on the reuse path
    // (`architecture.md`, "Interface start-up (connect or spawn)").
    let dir = scratch_dir(
        "an_existing_daemon_is_reused_starts_no_second_core_and_keeps_the_lock_file".to_string(),
    );
    let port = free_port(40301);
    write_config(&dir, port);
    let nonce = "6f2c1a48e0b7d9c3".to_string();
    let record = LockRecord {
        address: endpoint_text(DEFAULT_ADDRESS.to_string(), port),
        nonce: nonce.to_string(),
    };
    match write_lock(&dir, &record) {
        Err(_) => {}
        Ok(_) => {}
    }
    start_fake_daemon(
        DEFAULT_ADDRESS.to_string(),
        port,
        session_id_of(&nonce),
        store_token(&dir),
    );
    let endpoint = Endpoint {
        host: DEFAULT_ADDRESS.to_string(),
        port: port,
    };
    match wait_for_handshake(&endpoint, nonce.to_string(), store_token(&dir)) {
        Attempt::Handshook(_, _) => {}
        _ => {
            assert!(false);
        }
    }
    let mut spawner = FakeSpawner {
        starts: Vec::<Vec<String>>::new(),
        succeed_start: true,
        plays_daemon: false,
        host: DEFAULT_ADDRESS.to_string(),
        port: port,
        data_dir_text: dir.to_string_lossy().to_string(),
        new_nonce: "bbbbbbbbbbbbbbbb".to_string(),
        new_session: String::new(),
    };
    let held = connect_or_spawn(
        "/marker/executable".to_string(),
        &dir,
        DEFAULT_IDLE_SECONDS,
        HANDSHAKE_TIMEOUT_SECONDS,
        0,
        &mut spawner,
    );
    match held.0 {
        Some(connection) => {
            assert!(connection.session == session_id_of(&nonce));
            assert!(connection.address == endpoint_text(DEFAULT_ADDRESS.to_string(), port));
        }
        None => {
            assert!(false);
        }
    }
    assert!(held.1.len() == 0);
    assert!(spawner.starts.len() == 0);
    // The lock file is STILL there with the SAME nonce: reuse never removes
    // it.
    match read_lock(&dir) {
        LockReading::Read(fresh) => {
            assert!(fresh.nonce == nonce);
        }
        _ => {
            assert!(false);
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn a_stale_lock_gives_a_new_daemon_and_the_lock_file_is_overwritten() {
    // Clause (c): a readable lock whose endpoint holds NOTHING
    // (a daemon that has since EXITED left it) -> the flow SPAWNS,
    // the NEW daemon's OWN fresh nonce (written by the recorder playing
    // the daemon, as `daemon_start` does) is the one handshaked, and
    // the lock file now holds THAT fresh nonce: OVERWRITTEN.
    let dir =
        scratch_dir("a_stale_lock_gives_a_new_daemon_and_the_lock_file_is_overwritten".to_string());
    let port = free_port(40401);
    write_config(&dir, port);
    let stale = "6f2c1a48e0b7d9c3".to_string();
    let record = LockRecord {
        address: endpoint_text(DEFAULT_ADDRESS.to_string(), port),
        nonce: stale.to_string(),
    };
    match write_lock(&dir, &record) {
        Err(_) => {}
        Ok(_) => {}
    }
    let fresh = "bbbbbbbbbbbbbbbb".to_string();
    let mut spawner = FakeSpawner {
        starts: Vec::<Vec<String>>::new(),
        succeed_start: true,
        plays_daemon: true,
        host: DEFAULT_ADDRESS.to_string(),
        port: port,
        data_dir_text: dir.to_string_lossy().to_string(),
        new_nonce: fresh.to_string(),
        new_session: session_id_of(&fresh),
    };
    let held = connect_or_spawn(
        "/marker/executable".to_string(),
        &dir,
        DEFAULT_IDLE_SECONDS,
        HANDSHAKE_TIMEOUT_SECONDS,
        2,
        &mut spawner,
    );
    assert!(spawner.starts.len() == 1);
    match held.0 {
        Some(connection) => {
            assert!(connection.session == session_id_of(&fresh));
        }
        None => {
            assert!(false);
        }
    }
    assert!(held.1.len() == 0);
    match read_lock(&dir) {
        // OVERWRITTEN: the lock NOW holds the fresh nonce — clause (c) seen
        // from the FILE.
        LockReading::Read(now) => {
            assert!(now.nonce == fresh);
        }
        _ => {
            assert!(false);
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn an_unrelated_listener_is_refused_naming_the_configured_address_and_only_the_handshake_line_reached_it()
 {
    // Clause (d): a listener at the configured address answers the
    // version request with a line that is NOT a `hello`:
    // `architecture.md`, "Interface start-up (connect or spawn)" — an error
    // NAMING THE CONFIGURED ADDRESS,
    // NO spawn (the address is TAKEN), and the peer's log shows it
    // received NOTHING but the handshake line: no command of ANY kind
    // was ever sent, which is what "the interface never sends commands
    // to an unknown process" MEANS observable.
    let dir = scratch_dir("an_unrelated_listener_is_refused_naming_the_configured_address_and_only_the_handshake_line_reached_it".to_string());
    let port = free_port(40501);
    write_config(&dir, port);
    let nonce = "6f2c1a48e0b7d9c3".to_string();
    let record = LockRecord {
        address: endpoint_text(DEFAULT_ADDRESS.to_string(), port),
        nonce: nonce.to_string(),
    };
    match write_lock(&dir, &record) {
        Err(_) => {}
        Ok(_) => {}
    }
    let log_path = dir.join("peer_saw.log".to_string()).to_path_buf();
    start_foreign_listener(
        DEFAULT_ADDRESS.to_string(),
        port,
        log_path.to_string_lossy().to_string(),
    );
    let endpoint = Endpoint {
        host: DEFAULT_ADDRESS.to_string(),
        port: port,
    };
    // Make sure the FOREIGN listener is up BEFORE the DISCOVERY runs
    // (else the test would read the port EMPTY and take the spawn path
    // of clause (c) instead):
    match wait_for_handshake(&endpoint, nonce.to_string(), TEST_STORE.to_string()) {
        Attempt::NotOurDaemon(_, _) => {}
        _ => {
            assert!(false);
        }
    }
    let mut spawner = FakeSpawner {
        starts: Vec::<Vec<String>>::new(),
        succeed_start: true,
        plays_daemon: false,
        host: DEFAULT_ADDRESS.to_string(),
        port: port,
        data_dir_text: dir.to_string_lossy().to_string(),
        new_nonce: "bbbbbbbbbbbbbbbb".to_string(),
        new_session: String::new(),
    };
    let held = connect_or_spawn(
        "/marker/executable".to_string(),
        &dir,
        DEFAULT_IDLE_SECONDS,
        HANDSHAKE_TIMEOUT_SECONDS,
        1,
        &mut spawner,
    );
    match held.0 {
        Some(_) => {
            assert!(false);
        }
        None => {}
    }
    assert!(held.1.len() == 1);
    let expected_at = endpoint_text(DEFAULT_ADDRESS.to_string(), port);
    match &held.1[0] {
        SessionFailure::NotAtEndpoint(at, _) => {
            assert!(at == &expected_at);
        }
        _ => {
            assert!(false);
        }
    }
    // NO SPAWN: the address is TAKEN.
    assert!(spawner.starts.len() == 0);
    // The peer's log: exactly the ONE handshake frame, and NOTHING else.
    let mut seen_text = String::new();
    let mut tries: i64 = 0;
    while tries < 40 {
        match std::fs::read_to_string(&log_path) {
            Err(_) => {}
            Ok(held_text) => {
                seen_text = held_text.to_string();
            }
        }
        if seen_text.len() > 0 {
            break;
        }
        std::thread::sleep(millis_pause(50));
        tries += 1;
    }
    assert!(seen_text == version_request_frame(&nonce));
    // THE SAME FACT SEEN TYPED, which is the amended row's exact wording
    // ("the peer demonstrably received NOTHING but the handshake line"):
    // the bytes DECODE via plan 3.1's codec to EXACTLY the `version`
    // COMMAND carrying THIS test's nonce — the handshake request of
    // `core-protocol.md` ("Handshake") — and NO verb of plan 3.2's table
    // except `version` occurs ANYWHERE in them, so no command of any kind
    // ("the interface never sends commands to an unknown process",
    // `architecture.md`, "Interface start-up (connect or spawn)")) can have
    // crossed this socket.
    let mut asked = false;
    match proto::codec::decode_line(&seen_text) {
        Err(_) => {
            assert!(false);
        }
        Ok(held) => match held {
            proto::codec::Message::Inbound(proto::command::Command::Version(given)) => {
                asked = true;
                assert!(given == nonce);
            }
            _ => {
                assert!(false);
            }
        },
    }
    assert!(asked);
    let rows = proto::commands::command_rows();
    for name in proto::commands::command_names(&rows) {
        if name != "version".to_string() {
            assert!(!seen_text.contains(&name));
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn an_unreadable_lock_file_refuses_the_session_naming_the_address_and_starts_no_second_daemon() {
    // THE FINDING OF THE REVIEW OF PLAN ITEM 3.6b, closed on the INTERFACE
    // side: an EXISTING-but-UNREADABLE lock file used to read as ABSENT, and
    // ABSENT means SPAWN — which `architecture.md` ("Interface start-up
    // (connect or spawn)") FORBIDS ("If a lock
    // file exists, the interface connects and sends the handshake"): the
    // daemon that WROTE the unreadable lock may STILL be listening, and NO
    // SECOND daemon may be started at a CONFIGURED address a lock EXISTS
    // for. Here `state/core.lock` is a DIRECTORY (the file EXISTS, `std::io`
    // refuses the READ with something that is NOT `NotFound`), so
    // [`connect_or_spawn`] REFUSES with the typed
    // [`SessionFailure::LockUnreadable`] NAMING THE CONFIGURED ADDRESS, and
    // the recorder-spawner shows NO SPAWN HAPPENED.
    let dir = scratch_dir("an_unreadable_lock_file_refuses_the_session_naming_the_address_and_starts_no_second_daemon".to_string());
    let port = free_port(40901);
    write_config(&dir, port);
    match std::fs::create_dir(&dir.join(STATE_DIR_NAME.to_string())) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match std::fs::create_dir(
        &dir.join(STATE_DIR_NAME.to_string())
            .join(LOCK_FILE_NAME.to_string()),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    let mut spawner = FakeSpawner {
        starts: Vec::<Vec<String>>::new(),
        succeed_start: true,
        plays_daemon: false,
        host: DEFAULT_ADDRESS.to_string(),
        port: port,
        data_dir_text: dir.to_string_lossy().to_string(),
        new_nonce: "bbbbbbbbbbbbbbbb".to_string(),
        new_session: String::new(),
    };
    let held = connect_or_spawn(
        "/marker/executable".to_string(),
        &dir,
        DEFAULT_IDLE_SECONDS,
        HANDSHAKE_TIMEOUT_SECONDS,
        1,
        &mut spawner,
    );
    match held.0 {
        Some(_) => {
            assert!(false);
        }
        None => {}
    }
    assert!(held.1.len() == 1);
    match &held.1[0] {
        SessionFailure::LockUnreadable(at, text) => {
            assert!(at == &endpoint_text(DEFAULT_ADDRESS.to_string(), port));
            // THE SECOND TEXT IS THE ASSEMBLED MESSAGE, and THIS is what the
            // variant's own doc quotes — the doc would rot silently if the
            // `format!` changed under it, so the shape is pinned here.
            assert!(text.starts_with("the lock file of ["));
            assert!(text.contains(" exists but could not be read ("));
            let dir_text = dir.to_string_lossy().to_string();
            assert!(text.contains(dir_text.as_str()));
        }
        _ => {
            assert!(false);
        }
    }
    // NO SECOND DAEMON: the seam was NEVER asked.
    assert!(spawner.starts.len() == 0);
    cleanup_scratch(&dir);
}

#[test]
fn a_malformed_lock_naming_a_wellformed_nonce_handshakes_through_and_starts_no_daemon() {
    // THE HALF OF THE MALFORMED READING THE UNREADABLE-LOCK TEST ABOVE DOES NOT
    // COVER: `proto`'s parser REFUSED the text (here an UNKNOWN KEY of the
    // "a newer core may write keys this build does not know" shape
    // `parse_lock` records) BUT the text STILL NAMES A WELLFORMED NONCE, so the
    // file says WHO the daemon is and `connect_or_spawn` CONNECTS AND HANDSHAKES
    // through the complaint. `architecture.md`, "Interface start-up (connect or
    // spawn)" says "If a lock file exists, the interface connects and sends the
    // handshake" and says NOTHING about a text `proto`'s parser refused, so
    // HANDSHAKING THROUGH A PARSE COMPLAINT RATHER THAN SPAWNING BLINDLY IS AN
    // INFERENCE OF THIS BUILD, not a doc quote — and the test below on the same
    // text opposite a FOREIGN listener is what pins that the handshake really was
    // ASKED.
    // REUSE therefore: the recorder-spawner was NEVER asked (`spawner.starts`
    // EMPTY), and the lock file STAYS EXACTLY AS IT WAS, malformed text and all
    // (nothing on the reuse path removes or rewrites a lock).
    let dir = scratch_dir(
        "a_malformed_lock_naming_a_wellformed_nonce_handshakes_through_and_starts_no_daemon"
            .to_string(),
    );
    let port = free_port(41001);
    write_config(&dir, port);
    let nonce = "6f2c1a48e0b7d9c3".to_string();
    // THE TEXT IS WRITTEN BY HAND, NOT VIA `write_lock`: `render_lock` writes
    // only the two keys of `core-protocol.md` ("Lock file and discovery") and
    // can therefore never produce the PARSED-REFUSED-BUT-USABLE shape. The
    // unknown `pid=` key is what makes `proto` REFUSE the text while the record
    // SURVIVES (`parse_lock`: an unknown key is REPORTED, and the record the
    // GOOD lines carry is handed out next to the issue list).
    let malformed = format!(
        "address={at}\nnonce={held_nonce}\npid=4242\n",
        at = endpoint_text(DEFAULT_ADDRESS.to_string(), port),
        held_nonce = nonce.to_string()
    );
    // THE `state/` SEGMENT FIRST: `lock_path` names `state/core.lock` below the
    // data directory (`data-files.md`, "`state/`"), and unlike `write_lock`
    // (which goes through `fs_atomic` and creates what it needs) a HAND-WRITTEN
    // text needs the segment to EXIST.
    match std::fs::create_dir_all(dir.join(STATE_DIR_NAME.to_string())) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match std::fs::write(&lock_path(&dir), malformed.to_string()) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    // THE SEAM FIRST, THE SHAPE IT PINES: the parser DID refuse and the partial
    // record DID survive — otherwise this test would be testing the READ path.
    match read_lock(&dir) {
        LockReading::Malformed(partial, issues) => {
            match partial {
                Some(record) => {
                    assert!(record.nonce == nonce.to_string());
                }
                None => {
                    assert!(false);
                }
            }
            assert!(issues.contains(&proto::handshake::LockIssue::UnknownKey("pid".to_string())));
        }
        _ => {
            assert!(false);
        }
    }
    start_fake_daemon(
        DEFAULT_ADDRESS.to_string(),
        port,
        session_id_of(&nonce),
        store_token(&dir),
    );
    let endpoint = Endpoint {
        host: DEFAULT_ADDRESS.to_string(),
        port: port,
    };
    // The listener is UP before the discovery runs (else the test would read an
    // EMPTY port and take the spawn path of the stale lock instead).
    match wait_for_handshake(&endpoint, nonce.to_string(), store_token(&dir)) {
        Attempt::Handshook(_, _) => {}
        _ => {
            assert!(false);
        }
    }
    let mut spawner = FakeSpawner {
        starts: Vec::<Vec<String>>::new(),
        succeed_start: true,
        plays_daemon: false,
        host: DEFAULT_ADDRESS.to_string(),
        port: port,
        data_dir_text: dir.to_string_lossy().to_string(),
        new_nonce: "bbbbbbbbbbbbbbbb".to_string(),
        new_session: String::new(),
    };
    let held = connect_or_spawn(
        "/marker/executable".to_string(),
        &dir,
        DEFAULT_IDLE_SECONDS,
        HANDSHAKE_TIMEOUT_SECONDS,
        1,
        &mut spawner,
    );
    match held.0 {
        Some(connection) => {
            assert!(connection.session == session_id_of(&nonce));
            assert!(connection.address == endpoint_text(DEFAULT_ADDRESS.to_string(), port));
        }
        None => {
            assert!(false);
        }
    }
    assert!(held.1.len() == 0);
    // NO SECOND DAEMON: the parse complaint talked the flow INTO the handshake,
    // not into a spawn.
    assert!(spawner.starts.len() == 0);
    // THE LOCK FILE IS LEFT IN PLACE, BYTE FOR BYTE: reuse removes nothing, and a
    // flow that REUSED the daemon has no right to rewrite a lock it did not write.
    let seen_text = match std::fs::read_to_string(&lock_path(&dir)) {
        Err(_) => {
            assert!(false);
            String::new()
        }
        Ok(text) => text,
    };
    assert!(seen_text == malformed);
    cleanup_scratch(&dir);
}

#[test]
fn a_malformed_lock_naming_no_usable_nonce_takes_the_spawn_path_and_the_child_overwrites_it() {
    // THE OTHER HALF OF THE MALFORMED READING: the text is PARSED-REFUSED and
    // names NO USABLE NONCE (here a `nonce=` value that is not 16 lowercase hex
    // characters, next to a line HOLDING NO `=` SIGN AT ALL, which is no
    // `key=value` pair in any part), so NO HANDSHAKE IS EVEN POSSIBLE — and the
    // flow takes the SPAWN path. `architecture.md`, "Interface start-up (connect
    // or spawn)" starts a daemon "On a failed or missing handshake"; READING AN
    // IMPOSSIBLE HANDSHAKE AS A FAILED ONE IS AN INFERENCE OF THIS BUILD, the doc
    // never naming the refused-text case. The recorder PLAYS the freshly started
    // daemon (it
    // writes the lock as `daemon_start` does), so the test pins BOTH halves of
    // clause (c): the SEAM was handed the executable path and the documented
    // flag list as DATA, and the malformed file is OVERWRITTEN by the NEW
    // daemon's OWN fresh nonce — never the stale unusable one.
    let dir = scratch_dir(
        "a_malformed_lock_naming_no_usable_nonce_takes_the_spawn_path_and_the_child_overwrites_it"
            .to_string(),
    );
    let port = free_port(41051);
    write_config(&dir, port);
    let malformed = format!(
        "a junk line holding no equals sign at all\naddress={at}\nnonce={held_nonce}\n",
        at = endpoint_text(DEFAULT_ADDRESS.to_string(), port),
        held_nonce = "NOT_A_NONCE".to_string()
    );
    // The `state/` SEGMENT of `lock_path` (see the same step of the test above).
    match std::fs::create_dir_all(dir.join(STATE_DIR_NAME.to_string())) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match std::fs::write(&lock_path(&dir), malformed.to_string()) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    // THE SHAPE THE SPAWN PATH RUNS ON: refused, and with NO partial record at
    // all (`parse_lock` hands out NO record whose nonce is not a nonce).
    match read_lock(&dir) {
        LockReading::Malformed(partial, issues) => {
            assert!(partial == None);
            assert!(issues.contains(&proto::handshake::LockIssue::BadNonce(
                "NOT_A_NONCE".to_string()
            )));
            assert!(issues.contains(&proto::handshake::LockIssue::MalformedLine(
                "a junk line holding no equals sign at all".to_string()
            )));
        }
        _ => {
            assert!(false);
        }
    }
    let fresh = "bbbbbbbbbbbbbbbb".to_string();
    let mut spawner = FakeSpawner {
        starts: Vec::<Vec<String>>::new(),
        succeed_start: true,
        plays_daemon: true,
        host: DEFAULT_ADDRESS.to_string(),
        port: port,
        data_dir_text: dir.to_string_lossy().to_string(),
        new_nonce: fresh.to_string(),
        new_session: session_id_of(&fresh),
    };
    let held = connect_or_spawn(
        "/marker/executable".to_string(),
        &dir,
        DEFAULT_IDLE_SECONDS,
        HANDSHAKE_TIMEOUT_SECONDS,
        2,
        &mut spawner,
    );
    // THE SPAWN HAPPENED — once, and with the documented flags.
    assert!(spawner.starts.len() == 1);
    let recorded = &spawner.starts[0];
    assert!(recorded[0] == "/marker/executable");
    assert!(contains_string(recorded, DAEMON_FLAG.to_string()));
    assert!(contains_string(
        recorded,
        format!(
            "{flag}{host}",
            flag = ADDRESS_FLAG,
            host = DEFAULT_ADDRESS.to_string()
        )
    ));
    assert!(contains_string(
        recorded,
        format!("{flag}{value}", flag = PORT_FLAG, value = port.to_string())
    ));
    assert!(contains_string(
        recorded,
        format!(
            "{flag}{value}",
            flag = DATA_DIR_FLAG,
            value = dir.to_string_lossy().to_string()
        )
    ));
    assert!(contains_string(
        recorded,
        format!(
            "{flag}{value}",
            flag = IDLE_FLAG,
            value = DEFAULT_IDLE_SECONDS.to_string()
        )
    ));
    // The handshake of the fresh daemon answered, so the session is there.
    match held.0 {
        Some(connection) => {
            assert!(connection.session == session_id_of(&fresh));
        }
        None => {
            assert!(false);
        }
    }
    assert!(held.1.len() == 0);
    // CLAUSE (c)'S "LOCK OVERWRITTEN" SEEN FROM THE FILE: the refused text is
    // GONE and the lock now READS, holding the FRESH nonce the daemon minted.
    match read_lock(&dir) {
        LockReading::Read(now) => {
            assert!(now.nonce == fresh.to_string());
            assert!(now.address == endpoint_text(DEFAULT_ADDRESS.to_string(), port));
        }
        _ => {
            assert!(false);
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn a_malformed_lock_naming_a_wellformed_nonce_behind_a_dead_endpoint_falls_through_to_spawn() {
    // WHAT THIS TEST PINS, AND ONLY THIS: a PARSED-REFUSED lock text is NOT the
    // UNREADABLE refusal (the file WAS read, so the flow does NOT stop at the
    // typed [`SessionFailure::LockUnreadable`] the test above pins), and of the
    // handshake refusals [`Attempt::NothingListening`] is the ONE that is NOT
    // final: at an endpoint that holds NOTHING the daemon that wrote the lock is
    // not there, and the SPAWN path below runs. The test does NOT claim the
    // handshake was ASKED of this peer — that is what the foreign-listener test
    // below pins — it claims the FALL-THROUGH, and the recorder REFUSING the
    // START hands back the typed [`SessionFailure::SpawnRefused`] NAMING THE
    // CONFIGURED ADDRESS: the spawn HAVING BEEN ATTEMPTED, exactly once.
    let dir = scratch_dir(
        "a_malformed_lock_naming_a_wellformed_nonce_behind_a_dead_endpoint_falls_through_to_spawn"
            .to_string(),
    );
    let port = free_port(41101);
    write_config(&dir, port);
    let nonce = "6f2c1a48e0b7d9c3".to_string();
    // The `state/` SEGMENT of `lock_path` (see the same step of the first test).
    match std::fs::create_dir_all(dir.join(STATE_DIR_NAME.to_string())) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    let malformed = format!(
        "address={at}\nnonce={held_nonce}\npid=4242\n",
        at = endpoint_text(DEFAULT_ADDRESS.to_string(), port),
        held_nonce = nonce.to_string()
    );
    match std::fs::write(&lock_path(&dir), malformed.to_string()) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    // NO LISTENER AT ALL on this port: `free_port` released its probe, and this
    // test starts NOTHING on it.
    match read_lock(&dir) {
        LockReading::Malformed(partial, _) => {
            // THE PARTIAL RECORD STILL NAMES THE NONCE the handshake will ask for.
            match partial {
                Some(record) => {
                    assert!(record.nonce == nonce.to_string());
                }
                None => {
                    assert!(false);
                }
            }
        }
        _ => {
            assert!(false);
        }
    }
    let mut spawner = FakeSpawner {
        starts: Vec::<Vec<String>>::new(),
        succeed_start: false,
        plays_daemon: false,
        host: DEFAULT_ADDRESS.to_string(),
        port: port,
        data_dir_text: dir.to_string_lossy().to_string(),
        new_nonce: "bbbbbbbbbbbbbbbb".to_string(),
        new_session: String::new(),
    };
    let held = connect_or_spawn(
        "/marker/executable".to_string(),
        &dir,
        DEFAULT_IDLE_SECONDS,
        HANDSHAKE_TIMEOUT_SECONDS,
        1,
        &mut spawner,
    );
    match held.0 {
        Some(_) => {
            assert!(false);
        }
        None => {}
    }
    assert!(held.1.len() == 1);
    let expected_at = endpoint_text(DEFAULT_ADDRESS.to_string(), port);
    match &held.1[0] {
        SessionFailure::SpawnRefused(at, _) => {
            assert!(at == &expected_at);
        }
        _ => {
            assert!(false);
        }
    }
    // THE SPAWN PATH WAS TAKEN, EXACTLY ONCE: the failed handshake of a lock
    // whose endpoint is EMPTY is NOT final.
    assert!(spawner.starts.len() == 1);
    // And the handshake attempt REMOVED NOTHING: no daemon was started, so the
    // stale text is STILL there for the NEXT reader.
    let seen_text = match std::fs::read_to_string(&lock_path(&dir)) {
        Err(_) => {
            assert!(false);
            String::new()
        }
        Ok(text) => text,
    };
    assert!(seen_text == malformed);
    cleanup_scratch(&dir);
}

#[test]
fn a_malformed_lock_naming_a_wellformed_nonce_opposite_a_foreign_listener_refuses_without_spawning()
{
    // THE TEST THAT PINS THE HANDSHAKE WAS ACTUALLY ASKED OF A PARSED-REFUSED
    // LOCK: the SAME malformed-but-USABLE text as the two tests above (an unknown
    // key next to a WELLFORMED NONCE), but the CONFIGURED ADDRESS is held by a
    // FOREIGN listener that answers our version request with something that is NOT
    // a `hello`. The refusal is then the typed [`SessionFailure::NotAtEndpoint`]
    // NAMING THE CONFIGURED ADDRESS and NO SPAWN HAPPENS — `architecture.md`,
    // "Interface start-up (connect or spawn)": "A port occupied by an unrelated
    // process fails the handshake and is reported as an error naming the
    // configured address; the interface never sends commands to an unknown
    // process."
    // WHY THIS IS THE DISCRIMINATING SHAPE, and the test above is not: a flow that
    // IGNORED the partial record the parser still hands back would never ask this
    // peer anything, would read an EMPTY-looking attempt, and would spawn; a flow
    // that treated the refused text as ABSENT would spawn into an address that is
    // TAKEN. The `NotAtEndpoint` failure COMBINED WITH an empty seam list is
    // therefore reachable ONLY by handshaking the nonce the refused text names.
    // So the SEAM COUNT here, and not the failure text alone, is the proof.
    let dir = scratch_dir("a_malformed_lock_naming_a_wellformed_nonce_opposite_a_foreign_listener_refuses_without_spawning".to_string());
    let port = free_port(41201);
    write_config(&dir, port);
    let nonce = "6f2c1a48e0b7d9c3".to_string();
    // The `state/` SEGMENT of `lock_path` (see the same step of the first test).
    match std::fs::create_dir_all(dir.join(STATE_DIR_NAME.to_string())) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    let malformed = format!(
        "address={at}\nnonce={held_nonce}\npid=4242\n",
        at = endpoint_text(DEFAULT_ADDRESS.to_string(), port),
        held_nonce = nonce.to_string()
    );
    match std::fs::write(&lock_path(&dir), malformed.to_string()) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    // THE SEAM OF THE FIXTURE: the refused text, and a partial record that STILL
    // names the nonce this flow will shake hands with (`LockIssue::UnknownKey` is
    // the ONLY complaint, and it is a complaint, NOT a bad value).
    match read_lock(&dir) {
        LockReading::Malformed(partial, issues) => {
            assert!(issues.contains(&proto::handshake::LockIssue::UnknownKey("pid".to_string())));
            match partial {
                Some(record) => {
                    assert!(record.nonce == nonce.to_string());
                }
                None => {
                    assert!(false);
                }
            }
        }
        _ => {
            assert!(false);
        }
    }
    // A FOREIGN listener AT THE CONFIGURED ADDRESS: it answers the version request
    // with a line this build can DECODE but that is NOT a `hello`.
    let log_path = dir.join("peer_saw.log".to_string()).to_path_buf();
    start_foreign_listener(
        DEFAULT_ADDRESS.to_string(),
        port,
        log_path.to_string_lossy().to_string(),
    );
    let endpoint = Endpoint {
        host: DEFAULT_ADDRESS.to_string(),
        port: port,
    };
    // The FOREIGN peer is up BEFORE the discovery runs, else this test would read
    // an EMPTY port and fall through to the spawn path of the test above.
    match wait_for_handshake(&endpoint, nonce.to_string(), TEST_STORE.to_string()) {
        Attempt::NotOurDaemon(_, _) => {}
        _ => {
            assert!(false);
        }
    }
    let mut spawner = FakeSpawner {
        starts: Vec::<Vec<String>>::new(),
        succeed_start: true,
        plays_daemon: false,
        host: DEFAULT_ADDRESS.to_string(),
        port: port,
        data_dir_text: dir.to_string_lossy().to_string(),
        new_nonce: "bbbbbbbbbbbbbbbb".to_string(),
        new_session: String::new(),
    };
    let held = connect_or_spawn(
        "/marker/executable".to_string(),
        &dir,
        DEFAULT_IDLE_SECONDS,
        HANDSHAKE_TIMEOUT_SECONDS,
        1,
        &mut spawner,
    );
    match held.0 {
        Some(_) => {
            assert!(false);
        }
        None => {}
    }
    assert!(held.1.len() == 1);
    let expected_at = endpoint_text(DEFAULT_ADDRESS.to_string(), port);
    match &held.1[0] {
        SessionFailure::NotAtEndpoint(at, _) => {
            assert!(at == &expected_at);
        }
        _ => {
            assert!(false);
        }
    }
    // NO SPAWN — THE PROOF ITSELF: the refused text NAMED a daemon, the handshake
    // named the address as TAKEN, and a TAKEN address forbids starting a SECOND
    // core whatever the parse complaint is. A flow that skipped the handshake
    // could NOT hand back this pair of facts.
    assert!(spawner.starts.len() == 0);
    // The lock file is STILL the refused text, byte for byte: nothing on a refused
    // handshake REMOVES it or REWRITES it.
    let seen_text = match std::fs::read_to_string(&lock_path(&dir)) {
        Err(_) => {
            assert!(false);
            String::new()
        }
        Ok(text) => text,
    };
    assert!(seen_text == malformed);
    cleanup_scratch(&dir);
}

#[test]
fn the_connection_gate_refuses_a_hand_built_endpoint_the_configuration_would_refuse() {
    // `parse_endpoint` (transport_cfg) WIRED into the connection gate by
    // this sub-row — it had NO production caller, dead surface the 0-warning
    // gate cannot flag for a `pub mod` of a bin crate. A HAND-BUILT
    // [`Endpoint`] with a port OUTSIDE `0..65_535` or an EMPTY HOST names
    // NOTHING that could answer a version request, so [`open_session`]
    // REFUSES with the typed [`Attempt::FrameUnwritten`] NAMING THE ENDPOINT
    // TEXT THE CALLER GAVE and opens NO SOCKET: on the EMPTY-host case the
    // port is FREE, so the ABSENCE of the `NothingListening` reading IS the
    // PROOF the connect never happened (same proof style as the
    // illformed-nonce refusal below).
    let wide = Endpoint {
        host: DEFAULT_ADDRESS.to_string(),
        port: 70_000,
    };
    match open_session(
        &wide,
        "aaaaaaaaaaaaaaaa".to_string(),
        TEST_STORE.to_string(),
        HANDSHAKE_TIMEOUT_SECONDS,
        DEFAULT_IDLE_SECONDS,
    ) {
        (Some(_), _) => {
            assert!(false);
        }
        (None, why) => match why {
            Attempt::FrameUnwritten(at, complaint) => {
                assert!(at == endpoint_text(DEFAULT_ADDRESS.to_string(), 70_000));
                assert!(complaint.len() > 0);
            }
            _ => {
                assert!(false);
            }
        },
    }
    let blank = Endpoint {
        host: String::new(),
        port: free_port(40951),
    };
    match open_session(
        &blank,
        "aaaaaaaaaaaaaaaa".to_string(),
        TEST_STORE.to_string(),
        HANDSHAKE_TIMEOUT_SECONDS,
        DEFAULT_IDLE_SECONDS,
    ) {
        (Some(_), _) => {
            assert!(false);
        }
        (None, why) => match why {
            Attempt::FrameUnwritten(at, complaint) => {
                assert!(complaint.len() > 0);
                assert!(at == endpoint_text(String::new(), blank.port));
            }
            _ => {
                assert!(false);
            }
        },
    }
}

#[cfg(test)]
struct StreamerSpec {
    pub host: String,
    pub port: i64,
    /// How many bytes the peer streams WITHOUT EVER SENDING A line
    /// end, in 4 KiB WRITES: BELOW, AT THE EDGE of and OVER
    /// [`PENDING_MAX_BYTES`] across the two tests that use this.
    pub bytes: i64,
}

/// The peer of the two limit tests ALREADY CONNECTED BY THE CALLING THREAD
/// (see [`QuietPeerJob`] for the same reasoning on the QUIET peers): the
/// caller's listener then ACCEPTS the connect that is sitting in its BACKLOG
/// the moment its own `accept` runs, and the WRITE is what the thread does.
#[cfg(test)]
struct StreamingPeerJob {
    pub socket: Option<TcpStream>,
    pub spec: StreamerSpec,
}

#[cfg(test)]
fn streamer_work(job: StreamingPeerJob) {
    // THE PEER THAT STREAMS WITH NO line end: CONNECT (the backlog
    // trick of [`socket_pair`]'s probe fact — the caller's listener
    // needs NO accept for this connect to COMPLETE) and push `bytes`
    // BYTES; its OWN send buffer BACK-pressures it EXACTLY as a REAL
    // hostile peer, and when the CALLER's end DIES the pending WRITE
    // ENDS WITH AN ERROR the loop ignores. `close_after` is a probe
    // fact about the KERNEL'S OWN buffer, pinned as an ASSERTION BY
    // THE CALLER (the over-limit test below): a peer whose every byte
    // ARRIVES is INDISTINGUISHABLE from one still writing — the limit
    // check fires on the READ side, ONE byte at a time.
    // THE PEER'S bytes ARRIVE at the socket the CALLER's LISTENER
    // ACCEPTS — the caller ACCEPTS this very connection below, which
    // is ALSO the REAL shape: the DAEMON reads sessions from an
    // ACCEPTED socket (`core-protocol.md`, "Transport" — the carrier row),
    // never from the
    // interface's own handle.
    let spec = job.spec;
    match job.socket {
        None => {
            return;
        }
        Some(mut socket) => {
            let mut chunk = String::new();
            while chunk.len() < 4096 {
                chunk += "aaaaaaaa";
            }
            let mut written = 0;
            while written < spec.bytes {
                match socket.write_all(chunk.as_bytes()) {
                    Err(_) => {
                        return;
                    }
                    Ok(_) => {}
                }
                match socket.flush() {
                    Err(_) => {
                        return;
                    }
                    Ok(_) => {}
                }
                written += 4096;
            }
        }
    }
}

#[cfg(test)]
fn start_streaming_peer(spec: StreamerSpec) {
    let short: u16 = spec.port.try_into().unwrap_or(0);
    match TcpStream::connect((spec.host.to_string(), short)) {
        Err(_) => {
            println!(
                "the streaming peer could not connect at [{at}] in the calling thread",
                at = spec.port.to_string()
            );
            return;
        }
        Ok(socket) => {
            let job = StreamingPeerJob {
                socket: Some(socket),
                spec: spec,
            };
            std::thread::spawn(|| -> () {
                streamer_work(job);
            });
        }
    }
}

#[test]
fn a_peer_just_under_the_pending_limit_with_no_line_end_ends_as_the_half_line_flush_never_a_complaint()
 {
    // THE LOW SIDE of the SAME BOUNDARY ([`PENDING_MAX_BYTES`], the
    // transport's OWN RECORDED INVENTION — NOT plan 3.4's 65_536-LINE
    // pending BUDGET, which `interpret` pins in ITS OWN unit tests):
    // 61440 bytes withOUT A line end, then the peer's socket DIES.
    // NEVER a limit complaint — the bytes are ALL handed out, the
    // framing rule holds to the end ("the stream never resynchronizes
    // on a partial line", `core-protocol.md` ("Unknown input"): at the END of
    // the input the HALF line is handed out and NOTHING completes it)
    // — read through the DAEMON's OWN [`StreamText`]. The reads run
    // BOUNDED against the deadline (the peer's thread AND its socket
    // end on their own), and the test ACCEPTS BOTH ROUTEs the kernel
    // takes (mid-stream WouldBlock → IDLE `Done`, or the peer finishing
    // first) — the ASSERTION is on the TEXT EVENTUALLY handed out:
    // EXACTLY the 61440 bytes ONCE, and the limit NEVER complains.
    let port = free_port(41501);
    match TcpListener::bind(("127.0.0.1".to_string(), port.try_into().unwrap_or(0))) {
        Err(_) => {
            assert!(false);
        }
        Ok(_listener) => {
            let spec = StreamerSpec {
                host: "127.0.0.1".to_string(),
                port: port,
                bytes: 61_440,
            };
            start_streaming_peer(spec);
            // THE CALLER ACCEPTS THE PEER'S OWN CONNECTION — blocking
            // here is BOUNDED by the peer thread's connect, and the
            // accepted socket is EXACTLY what the DAEMON reads:
            match _listener.accept() {
                Err(_) => {
                    assert!(false);
                }
                Ok(held) => {
                    let interface_end = held.0;
                    set_read_deadline(&interface_end, 1);
                    let mut stream = StreamText {
                        reader: interface_end,
                        pending: Vec::new(),
                        ended: false,
                        unreadable: String::new(),
                        timed_out: false,
                        flushed: false,
                        window_seconds: 1,
                        clock: new_command_clock(Instant::now()),
                        commands_read: 0,
                    };
                    let mut handed = String::new();
                    let mut tries = 0;
                    while tries < 20 {
                        match stream.read_text() {
                            interpret::TextRead::Text(half) => {
                                handed = half;
                                break;
                            }
                            interpret::TextRead::Done => {}
                            interpret::TextRead::Unreadable(why) => {
                                println!("limit complained UNDER the limit: {why}", why = why);
                                assert!(false);
                            }
                        }
                        tries += 1;
                    }
                    if handed.len() != 61_440 {
                        assert!(false);
                    }
                }
            }
        }
    }
}

#[test]
fn the_pending_limit_refuses_a_peer_streaming_without_a_line_end_and_the_buffer_never_grows() {
    // THE HIGH SIDE: the peer streams 4096 OVER the limit. The check
    // fires ONE BYTE AT A TIME (`StreamText` reads a single byte and
    // checks AFTER EVERY read), so the FIRST complaint is CERTAIN to
    // carry EXACTLY `PENDING_MAX_BYTES + 1` seen bytes WHATEVER the
    // kernel's buffer sizes — and after the drop the SAME complaint
    // repeats VERBATIM: the pending buffer was DROPPED, it NEVER
    // grew. Seen from the reader side this is the 65 536-bound paragraph of
    // `core-protocol.md` ("Unknown input") — "the connection ends as an
    // unreadable stream instead": the SESSION ends,
    // the STREAM is dropped, NOTHING hangs — the read loop below is
    // BOUNDED by the deadline of EVERY read.
    let port = free_port(41601);
    match TcpListener::bind(("127.0.0.1".to_string(), port.try_into().unwrap_or(0))) {
        Err(_) => {
            assert!(false);
        }
        Ok(_listener) => {
            let spec = StreamerSpec {
                host: "127.0.0.1".to_string(),
                port: port,
                bytes: 73_728,
            };
            start_streaming_peer(spec);
            // THE CALLER ACCEPTS THE PEER'S OWN CONNECTION — blocking
            // here is BOUNDED by the peer thread's connect, and the
            // accepted socket is EXACTLY what the DAEMON reads:
            match _listener.accept() {
                Err(_) => {
                    assert!(false);
                }
                Ok(held) => {
                    let interface_end = held.0;
                    set_read_deadline(&interface_end, 1);
                    let mut stream = StreamText {
                        reader: interface_end,
                        pending: Vec::new(),
                        ended: false,
                        unreadable: String::new(),
                        timed_out: false,
                        flushed: false,
                        window_seconds: 1,
                        clock: new_command_clock(Instant::now()),
                        commands_read: 0,
                    };
                    let mut first = String::new();
                    let mut tries = 0;
                    while tries < 30 {
                        match stream.read_text() {
                            interpret::TextRead::Unreadable(why) => {
                                first = why;
                                break;
                            }
                            interpret::TextRead::Done => {}
                            interpret::TextRead::Text(_half) => {}
                        }
                        tries += 1;
                    }
                    if first.len() == 0 {
                        assert!(false);
                    }
                    assert!(first.contains("65536"));
                    assert!(first.contains("65537"));
                    match stream.read_text() {
                        interpret::TextRead::Unreadable(again) => {
                            assert!(again == first);
                        }
                        _ => {
                            assert!(false);
                        }
                    }
                }
            }
        }
    }
}

// ----------------------------------------------------------------------------
// T15 (plan `2026-12-15_gui-missing-categories`, the fourth follow-up): the
// transport decodes WHOLE LINES, never single bytes. The reviewer reproduced
// this 4/4 on a REAL GLS statement: `read_text` decoded EVERY read, so the
// first multi-byte character the kernel's buffer split across two reads (the
// `ü` of a `log` warning such as `Kontoführungsgebühr`) killed the session with
// "the peer sent bytes that are not UTF-8" — AFTER the store operation had
// succeeded. The Bank A/B fixtures are pure ASCII, which is why no earlier
// feature ever reached this path.
// ----------------------------------------------------------------------------

/// The peer of the two byte-level tests: ONE line written IN TWO PARTS whose
/// boundary falls INSIDE a multi-byte character, the shape the kernel's buffer
/// gives a real socket. The connect happens IN THE CALLING THREAD (the backlog
/// trick of [`start_streaming_peer`]), so the caller's `accept` hands out the
/// very connection this peer writes at.
#[cfg(test)]
struct SplitLinePeerJob {
    pub socket: Option<TcpStream>,
    /// The WRITES the peer makes, in order.
    pub parts: Vec<Vec<u8>>,
    /// How long the peer sits between two writes, milliseconds: the kernel then
    /// holds ONE part at a time, which is what makes the split OBSERVABLE.
    pub pause_millis: i64,
}

#[cfg(test)]
fn split_line_peer_work(job: SplitLinePeerJob) {
    match job.socket {
        None => {
            return;
        }
        Some(mut socket) => {
            let parts = job.parts.to_vec();
            for index in 0..parts.len() {
                match socket.write_all(&parts[index]) {
                    Err(_) => {
                        return;
                    }
                    Ok(_) => {}
                }
                match socket.flush() {
                    Err(_) => {
                        return;
                    }
                    Ok(_) => {}
                }
                if index + 1 < parts.len() {
                    std::thread::sleep(millis_pause(job.pause_millis));
                }
            }
        }
    }
}

#[cfg(test)]
fn start_split_line_peer(port: i64, parts: Vec<Vec<u8>>) {
    let short: u16 = port.try_into().unwrap_or(0);
    match TcpStream::connect(("127.0.0.1".to_string(), short)) {
        Err(_) => {
            println!(
                "the split-line peer could not connect at [{at}] in the calling thread",
                at = port.to_string()
            );
            return;
        }
        Ok(socket) => {
            let job = SplitLinePeerJob {
                socket: Some(socket),
                parts: parts,
                pause_millis: 40,
            };
            std::thread::spawn(|| -> () {
                split_line_peer_work(job);
            });
        }
    }
}

/// A [`StreamText`] over the socket the peer wrote at: the SAME construction the
/// two limit tests of this module make, so the reader under test is the reader
/// the daemon and the interface use.
#[cfg(test)]
fn reader_over(peer_end: TcpStream) -> StreamText {
    set_read_deadline(&peer_end, 5);
    return StreamText {
        reader: peer_end,
        pending: Vec::new(),
        ended: false,
        unreadable: String::new(),
        timed_out: false,
        flushed: false,
        window_seconds: 5,
        clock: new_command_clock(Instant::now()),
        commands_read: 0,
    };
}

#[test]
fn a_multibyte_character_split_across_the_reads_arrives_as_one_decoded_line() {
    // THE DEFECT, in its smallest form: ONE line whose `ü` crosses the boundary
    // between two WRITES (and therefore between the reader's reads). The byte
    // BEFORE the decode point is the first byte of the character, so a per-read
    // decode would hand the framing a broken half character — this transport
    // appends BYTES and decodes the COMPLETE line, so the character arrives.
    let line = "warn Kontoführungsgebühr 3,90 EUR\n".to_string();
    let found = match line.find('ü') {
        None => {
            println!("the test line carries no umlaut");
            assert!(false);
            return;
        }
        Some(at) => at,
    };
    // INSIDE the two bytes of `ü`: part one ends with 0xC3, part two starts with
    // the 0xBC that completes it.
    let head = found + 1;
    let parts = [
        line.as_bytes()[..head].to_vec(),
        line.as_bytes()[head..].to_vec(),
    ]
    .to_vec();
    let port = free_port(41801);
    match TcpListener::bind(("127.0.0.1".to_string(), port.try_into().unwrap_or(0))) {
        Err(_) => {
            assert!(false);
        }
        Ok(listener) => {
            start_split_line_peer(port, parts);
            match listener.accept() {
                Err(_) => {
                    assert!(false);
                }
                Ok(held) => {
                    let mut stream = reader_over(held.0);
                    match stream.read_text() {
                        interpret::TextRead::Text(chunk) => {
                            // The terminator stays, exactly as an ASCII line
                            // keeps it (the framing of `proto` splits on it).
                            if chunk != line.to_string() {
                                println!("the split line did not arrive whole: [{chunk}]");
                                assert!(false);
                            }
                        }
                        interpret::TextRead::Done => {
                            println!("the split line ended the stream");
                            assert!(false);
                        }
                        interpret::TextRead::Unreadable(why) => {
                            println!("the split line refused as unreadable: {why}");
                            assert!(false);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_complete_line_of_bytes_that_are_not_utf8_keeps_the_same_typed_refusal() {
    // The error TAXONOMY is unchanged: bytes that are not UTF-8 inside a
    // COMPLETE line are the SAME typed refusal, and it is repeated verbatim on
    // the next read (the stream stays ended). `0xFF` starts no character, split
    // or not, so the line can never decode.
    let port = free_port(41901);
    let parts = [vec![0x46u8, 0xC3, 0x0A], vec![0xFFu8, 0x45u8]].to_vec();
    match TcpListener::bind(("127.0.0.1".to_string(), port.try_into().unwrap_or(0))) {
        Err(_) => {
            assert!(false);
        }
        Ok(listener) => {
            start_split_line_peer(port, parts);
            match listener.accept() {
                Err(_) => {
                    assert!(false);
                }
                Ok(held) => {
                    let mut stream = reader_over(held.0);
                    let mut first = String::new();
                    let mut tries: i64 = 0;
                    while tries < 30 {
                        match stream.read_text() {
                            interpret::TextRead::Unreadable(why) => {
                                first = why.to_string();
                                break;
                            }
                            interpret::TextRead::Text(chunk) => {
                                println!("undecodable line handed out as text: [{chunk}]");
                                assert!(false);
                            }
                            interpret::TextRead::Done => {}
                        }
                        tries += 1;
                    }
                    if first != "the peer sent bytes that are not UTF-8".to_string() {
                        println!("the typed refusal changed: [{first}]");
                        assert!(false);
                    }
                    match stream.read_text() {
                        interpret::TextRead::Unreadable(again) => {
                            if again != first.to_string() {
                                assert!(false);
                            }
                        }
                        _ => {
                            assert!(false);
                        }
                    }
                }
            }
        }
    }
}

/// The job of the fake daemon of the end-to-end test: its listener, and the
/// EVENT line it writes after the `hello` — SPLIT at a byte index that falls
/// inside a multi-byte character, which is exactly how a GLS warning line
/// arrives at the interface.
#[cfg(test)]
struct UmlautDaemonJob {
    pub listener: Option<TcpListener>,
    /// The whole frame line (terminator included) the fake writes after hello.
    pub frame: String,
    /// The BYTE index at which the write of `frame` is cut in two.
    pub split_at: usize,
}

#[cfg(test)]
fn umlaut_daemon_work(job: UmlautDaemonJob) {
    match job.listener {
        None => {
            return;
        }
        Some(listener) => {
            match listener.accept() {
                Err(_) => {
                    return;
                }
                Ok(held) => {
                    let mut socket = held.0;
                    match read_answer_line(&socket, 5) {
                        AnswerLine::Got(line) => {
                            // ECHO the nonce the interface asked with, exactly as
                            // the fake of [`fake_listener_work`] does.
                            let mut asked = String::new();
                            match serde_json::from_str::<Value>(&line) {
                                Err(_) => {}
                                Ok(held) => match held.as_object() {
                                    None => {}
                                    Some(fields) => match fields.get("nonce") {
                                        None => {}
                                        Some(nonce_value) => match nonce_value.as_str() {
                                            None => {}
                                            Some(held_nonce) => {
                                                asked = held_nonce.to_string();
                                            }
                                        },
                                    },
                                },
                            }
                            match proto::codec::encode_frame(&proto::codec::Message::Outbound(
                                proto::event::Event::Hello(
                                    asked.to_string(),
                                    "core-umlauts".to_string(),
                                    PROTOCOL_VERSION,
                                    Some(TEST_STORE.to_string()),
                                ),
                            )) {
                                Err(_) => {
                                    return;
                                }
                                Ok(hello) => match socket.write_all(hello.as_bytes()) {
                                    Err(_) => {
                                        return;
                                    }
                                    Ok(_) => {}
                                },
                            }
                            let bytes = job.frame.as_bytes().to_vec();
                            if job.split_at >= bytes.len() {
                                return;
                            }
                            match socket.write_all(&bytes[..job.split_at]) {
                                Err(_) => {
                                    return;
                                }
                                Ok(_) => {}
                            }
                            match socket.flush() {
                                Err(_) => {}
                                Ok(_) => {}
                            }
                            std::thread::sleep(millis_pause(40));
                            match socket.write_all(&bytes[job.split_at..]) {
                                Err(_) => {
                                    return;
                                }
                                Ok(_) => {}
                            }
                        }
                        _ => {
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_interface_reads_a_log_event_whose_text_carries_german_umlauts_end_to_end() {
    // THE REGRESSION the real-store GLS probe exposed: a `log` event whose TEXT
    // carries German umlauts crosses the socket as ONE line whose characters the
    // kernel's buffer splits. The interface's OWN reader ([`StreamText`] behind
    // [`open_session`]'s `Connection`, which `cli`'s `Client::run` loops on) must
    // hand it out DECODED — the store write had succeeded, the exit 1 came from
    // reading the answer.
    let nonce = "6f2c1a48e0b7d9c3".to_string();
    let port = free_port(42001);
    let endpoint = Endpoint {
        host: DEFAULT_ADDRESS.to_string(),
        port: port,
    };
    let warning = "Kontoführungsgebühr 3,90 EUR — GLS Bank".to_string();
    let frame = match proto::codec::encode_frame(&proto::codec::Message::Outbound(
        proto::event::Event::Log("warn".to_string(), warning.to_string()),
    )) {
        Err(reason) => {
            println!(
                "the log frame could not be written: {}",
                proto::codec::error_text(&reason)
            );
            assert!(false);
            return;
        }
        Ok(held) => held,
    };
    // Cut INSIDE a multi-byte character of the TEXT, between the two bytes of
    // the `ü` — the split the reader has to survive.
    let found = match frame.find('ü') {
        None => {
            println!("the frame carries no umlaut: [{frame}]");
            assert!(false);
            return;
        }
        Some(at) => at,
    };
    let short: u16 = port.try_into().unwrap_or(0);
    match TcpListener::bind(("127.0.0.1".to_string(), short)) {
        Err(_) => {
            assert!(false);
        }
        Ok(listener) => {
            let job = UmlautDaemonJob {
                listener: Some(listener),
                frame: frame.to_string(),
                split_at: found + 1,
            };
            std::thread::spawn(|| -> () {
                umlaut_daemon_work(job);
            });
            let held = open_session(
                &endpoint,
                nonce.to_string(),
                TEST_STORE.to_string(),
                HANDSHAKE_TIMEOUT_SECONDS,
                DEFAULT_IDLE_SECONDS,
            );
            match held.0 {
                None => {
                    println!("the interface never opened a session with the fake daemon");
                    assert!(false);
                }
                Some(mut connection) => {
                    let mut read: i64 = 0;
                    let mut arrived = String::new();
                    while read < 20 {
                        match connection.text.read_text() {
                            interpret::TextRead::Text(chunk) => {
                                arrived = chunk.to_string();
                                break;
                            }
                            interpret::TextRead::Done => {}
                            interpret::TextRead::Unreadable(why) => {
                                println!("the interface refused the umlaut line: {why}");
                                assert!(false);
                                return;
                            }
                        }
                        read += 1;
                    }
                    // ONE line, the terminator included, decoded from the split
                    // bytes: what the framing of `proto` and the interface read.
                    let mut decoded = None;
                    for part in arrived.split('\n') {
                        if part.len() == 0 {
                            continue;
                        }
                        match proto::codec::decode_line(part) {
                            Err(reason) => {
                                println!(
                                    "the line the interface read does not decode: {}",
                                    proto::codec::error_text(&reason)
                                );
                                assert!(false);
                            }
                            Ok(message) => match message {
                                proto::codec::Message::Outbound(event) => {
                                    decoded = Some(event);
                                }
                                _ => {}
                            },
                        }
                    }
                    match decoded {
                        None => {
                            println!("nothing arrived: [{arrived}]");
                            assert!(false);
                        }
                        Some(event) => match event {
                            proto::event::Event::Log(level, text) => {
                                if level != "warn".to_string() {
                                    println!("the level of the log event: [{level}]");
                                    assert!(false);
                                }
                                if text != warning {
                                    println!("the text of the log event: [{text}]");
                                    assert!(false);
                                }
                            }
                            _ => {
                                println!("the fake daemon answered no log event");
                                assert!(false);
                            }
                        },
                    }
                }
            }
        }
    }
}

#[test]
fn an_illformed_nonce_is_refused_before_the_peer_is_asked_for_a_version_request() {
    // 3.6a review finding 4 pinned HERE: [`open_session`] is this build's
    // ONLY builder of a handshake request, and `version_request_frame`
    // SWALLOWS a codec refusal into `String::new`
    // (its doc states the obligation on the CALLER), so the nonce is validated
    // with `is_wellformed_nonce` BEFORE a frame is asked for — and BEFORE the
    // socket is opened at all: the typed [`Attempt::FrameUnwritten`] NAMES
    // the CONFIGURED ADDRESS and NOTHING could have reached whatever
    // listens there. The endpoint port is a FREE port, so the ABSENCE of
    // the `NothingListening` reading is itself the PROOF that the refusal
    // happened upstream of the connect.
    let endpoint = Endpoint {
        host: DEFAULT_ADDRESS.to_string(),
        port: free_port(40801),
    };
    match open_session(
        &endpoint,
        "NOT-A-NONCE".to_string(),
        TEST_STORE.to_string(),
        HANDSHAKE_TIMEOUT_SECONDS,
        DEFAULT_IDLE_SECONDS,
    ) {
        (Some(_), _) => {
            assert!(false);
        }
        (None, why) => match why {
            Attempt::FrameUnwritten(at, why_text) => {
                assert!(at == endpoint_text(DEFAULT_ADDRESS.to_string(), endpoint.port));
                assert!(why_text.len() > 0);
            }
            _ => {
                assert!(false);
            }
        },
    }
}

// ----------------------------------------------------------------------------
// Clause (e): two interfaces on ONE daemon — whole-command-by-whole-
// command, never line-by-line. The in-process half of the row; the
// process-level half lives in `core/tests/transport_lifecycle.rs`.
// ----------------------------------------------------------------------------

#[cfg(test)]
fn read_stream_lines(socket: &TcpStream) -> Vec<String> {
    // EVERY line THIS reader received, in arrival order, empty segments
    // between NEWLINES skipped: the reader is driven to EOF (its write
    // end CLOSED with its session). ONE consumption of the stream, THEN
    // the two analyses below run on the LINES.
    let mut lines = Vec::<String>::new();
    for line in read_all_text(socket).split("\n") {
        if line.len() == 0 {
            continue;
        }
        lines.push(line.to_string());
    }
    return lines;
}

#[cfg(test)]
fn kinds_of(lines: &Vec<String>) -> String {
    // The KIND name of every DECODED outbound line, `|`-joined: Vec-of-
    // String equality against a bracket literal does not TYPECHECK in
    // this toolchain (a bracket literal infers `Vec<&str>`), so the
    // comparison of the interleaving OBSERVATION goes through the join.
    let mut kinds = Vec::<String>::new();
    for line in lines {
        match proto::codec::decode_line(&line) {
            Err(_) => {}
            Ok(held) => match held {
                proto::codec::Message::Outbound(event) => {
                    kinds.push(proto::event::event_kind(&event));
                }
                _ => {}
            },
        }
    }
    return kinds.join("|");
}

#[cfg(test)]
fn hello_of(lines: &Vec<String>) -> (String, String) {
    // The (nonce, session) of the HELLO line among the lines: clause
    // (e)'s "EACH client gets a hello" observable — its OWN nonce echoed,
    // the daemon's ONE session carried to BOTH readers.
    for line in lines {
        match proto::codec::decode_line(&line) {
            Err(_) => {}
            Ok(held) => match held {
                proto::codec::Message::Outbound(proto::event::Event::Hello(
                    nonce_field,
                    session_field,
                    _,
                    _,
                )) => {
                    return (nonce_field.to_string(), session_field.to_string());
                }
                _ => {}
            },
        }
    }
    return (String::new(), String::new());
}

#[cfg(test)]
#[cfg(test)]
struct CountingWork {
    pub log: Vec<String>,
}

#[cfg(test)]
impl interpret::Work for CountingWork {
    // The recorder-work of the shared-daemon test: it RECORDS the command
    // NOUN it was run FOR, and emits as MANY `progress` lines as the
    // `writer` session was opened with — an `import` session (ONE
    // parameter of the command table) answers ONE progress line, every
    // OTHER command of the table TWO. THAT asymmetry is what makes a
    // LINE-BY-LINE interleaving of the two sessions (the forbidden
    // reading) OBSERVABLE: reader B's stream would CARRY part of a
    // two-progress block from reader A's command.
    fn do_command(
        &mut self,
        command: proto::command::Command,
        sink: &mut dyn EventSink,
    ) -> interpret::Answered {
        let name = proto::command::command_name(&command);
        self.log.push(name.to_string());
        let mut total: i64 = 2;
        match command {
            proto::command::Command::Import(_) => {
                total = 1;
            }
            _ => {}
        }
        let mut stream = crate::protocol::writer::start(name.to_string(), total);
        let mut written: i64 = 0;
        while written < total {
            match crate::protocol::writer::progress(&mut stream, sink, None) {
                Err(_) => {
                    assert!(false);
                }
                Ok(_) => {}
            }
            written += 1;
        }
        match crate::protocol::writer::succeed(
            &mut stream,
            sink,
            &serde_json::Map::<String, Value>::new(),
        ) {
            Err(_) => {
                assert!(false);
            }
            Ok(_) => {}
        }
        return interpret::Answered::EndedWith;
    }
}

#[test]
fn one_daemon_hands_hellos_to_two_interfaces_which_interleave_whole_command_by_whole_command_never_line_by_line()
 {
    // Clause (e), IN-PROCESS:
    // * ONE daemon — the SAME [`serve_daemon`] call serves BOTH
    //   connections, and EACH reader's hello echoes ITS OWN nonce while
    //   carrying the SAME daemon session: identity is per-daemon,
    //   handshakes are per-session;
    // * the interleaving UNIT — reader A runs `resume` (ONE progress
    //   line) THEN `list-pending` (TWO), and its stream shows each
    //   command as a CONTIGUOUS whole block, never interleaved WITH
    //   reader B's `import` block: reader B sees exactly ONE progress
    //   line for ITS whole stream, so NOTHING from A's TWO-progress
    //   command CROSS-TALKED into B;
    // * the work recorder shows the WHOLE commands in ACCEPT order
    //   (`import, list-pending` from A then `import` from B) — never
    //   half-commands, never the line-granular mix a "both streams at
    //   once" schedule WOULD produce.
    // Sessions END at EOF (no shutdown here: THAT is clause (g), and
    // its PROCESS-level form); the daemon then exits on the idle timeout.
    let dir = scratch_dir("one_daemon_hands_hellos_to_two_interfaces_which_interleave_whole_command_by_whole_command_never_line_by_line".to_string());
    let port = free_port(40601);
    let short: u16 = port.try_into().unwrap_or(0);
    match TcpListener::bind(("127.0.0.1", short)) {
        Err(_) => {
            assert!(false);
        }
        Ok(listener) => {
            match TcpStream::connect(("127.0.0.1", short)) {
                Err(_) => {
                    assert!(false);
                }
                Ok(reader_a) => {
                    match TcpStream::connect(("127.0.0.1", short)) {
                        Err(_) => {
                            assert!(false);
                        }
                        Ok(reader_b) => {
                            // Session A: import, THEN list-pending.
                            {
                                let mut writer_a = Option::<TcpStream>::None;
                                match reader_a.try_clone() {
                                    Err(_) => {}
                                    Ok(held_clone) => {
                                        writer_a = Some(held_clone);
                                    }
                                }
                                match writer_a {
                                    None => {}
                                    Some(mut writer_a) => {
                                        for frame in
                                            [version_request_frame(&"aaaaaaaaaaaaaaaa".to_string())]
                                                .to_vec()
                                        {
                                            match writer_a.write_all(frame.as_bytes()) {
                                                Err(_) => {}
                                                Ok(_) => {}
                                            }
                                        }
                                        match proto::codec::encode_frame(
                                            &proto::codec::Message::Inbound(
                                                proto::command::Command::Import(
                                                    "the-garage".to_string(),
                                                ),
                                            ),
                                        ) {
                                            Err(_) => {}
                                            Ok(frame) => {
                                                match writer_a.write_all(frame.as_bytes()) {
                                                    Err(_) => {
                                                        assert!(false);
                                                    }
                                                    Ok(_) => {}
                                                }
                                            }
                                        }
                                        match proto::codec::encode_frame(
                                            &proto::codec::Message::Inbound(
                                                proto::command::Command::ListPending,
                                            ),
                                        ) {
                                            Err(_) => {
                                                assert!(false);
                                            }
                                            Ok(frame) => {
                                                match writer_a.write_all(frame.as_bytes()) {
                                                    Err(_) => {
                                                        assert!(false);
                                                    }
                                                    Ok(_) => {}
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            // The CLONE is not enough for EOF: the live
                            // `reader_a` ALSO names the connection, so the
                            // reader's OWN WRITE END must be half-closed —
                            // this toolchain spells it `std::net::Shutdown::
                            // Write` (`SHUT_WR`/`SocketShutdown`/`close_write`
                            // are all ABSENT — probe facts).
                            match reader_a.shutdown(std::net::Shutdown::Write) {
                                Err(_) => {}
                                Ok(_) => {}
                            }
                            // Session B: import, NOTHING else.
                            {
                                let mut writer_b = Option::<TcpStream>::None;
                                match reader_b.try_clone() {
                                    Err(_) => {}
                                    Ok(held_clone) => {
                                        writer_b = Some(held_clone);
                                    }
                                }
                                match writer_b {
                                    None => {}
                                    Some(mut writer_b) => {
                                        for frame in
                                            [version_request_frame(&"bbbbbbbbbbbbbbbb".to_string())]
                                                .to_vec()
                                        {
                                            match writer_b.write_all(frame.as_bytes()) {
                                                Err(_) => {}
                                                Ok(_) => {}
                                            }
                                        }
                                        match proto::codec::encode_frame(
                                            &proto::codec::Message::Inbound(
                                                proto::command::Command::Import(
                                                    "the-garage".to_string(),
                                                ),
                                            ),
                                        ) {
                                            Err(_) => {}
                                            Ok(frame) => {
                                                match writer_b.write_all(frame.as_bytes()) {
                                                    Err(_) => {
                                                        assert!(false);
                                                    }
                                                    Ok(_) => {}
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            match reader_b.shutdown(std::net::Shutdown::Write) {
                                Err(_) => {}
                                Ok(_) => {}
                            }
                            // The write ends are HALF-CLOSED (the scoped
                            // clones DIED and each reader's own write end
                            // got `Shutdown::Write`), so both sessions
                            // END AT EOF,
                            // idle timeout AFTER THE LAST session ends.
                            let mut work = CountingWork {
                                log: Vec::<String>::new(),
                            };
                            let dbg_exit = serve_daemon(
                                &listener,
                                &dir,
                                1,
                                &mut work,
                                "core-shared".to_string(),
                                TEST_STORE.to_string(),
                            );
                            match dbg_exit {
                                DaemonExit::IdleExit(Removal::WasAbsent) => {}
                                DaemonExit::IdleExit(Removal::Removed) => {}
                                DaemonExit::IdleExit(Removal::Failed(_, _)) => {
                                    assert!(false);
                                }
                                _ => {
                                    assert!(false);
                                }
                            }
                            // Reader A: hello, then `import` (ONE progress
                            // line), then `list-pending` (TWO), EACH command
                            // a CONTIGUOUS whole block:
                            let lines_a = read_stream_lines(&reader_a);
                            assert!(
                                kinds_of(&lines_a)
                                    == "hello|progress|result|progress|progress|result"
                            );
                            let (nonce_a, session_a) = hello_of(&lines_a);
                            assert!(nonce_a == "aaaaaaaaaaaaaaaa");
                            assert!(session_a == "core-shared");
                            // Reader B: exactly its OWN block — ONE progress
                            // line ONLY, so NOTHING of A's TWO-progress
                            // command ever CROSS-TALKED into B, and its
                            // hello echoes ITS OWN nonce on the SAME
                            // daemon session:
                            let lines_b = read_stream_lines(&reader_b);
                            assert!(kinds_of(&lines_b) == "hello|progress|result");
                            let (nonce_b, session_b) = hello_of(&lines_b);
                            assert!(nonce_b == "bbbbbbbbbbbbbbbb");
                            assert!(session_b == session_a.to_string());
                        }
                    }
                    cleanup_scratch(&dir);
                }
            }
            cleanup_scratch(&dir);
        }
    }
}

#[test]
fn a_connection_sending_shutdown_ends_the_daemon_and_lock_removal_is_reported() {
    // The in-process HALF of clause (g)'s lock observation: a connection
    // that sends the documented `shutdown` line ([`Command::Shutdown`] of
    // `core-protocol.md` ("Shutdown") — the daemon "exits and removes
    // `state/core.lock`")
    // makes [`serve_one_connection`] answer `ShutDown`, and [`serve_daemon`]
    // EXITS THEN REMOVING THE LOCK: the lock file is written up front, GONE
    // after, and the reported [`DaemonExit::ShutdownExit`] carries the
    // [`Removal`] result — which is exactly what plan 3.5's daemon exit path
    // will report. Clause (g) PROCESS-LEVEL form (a real daemon child, a
    // real shutdown through a real interface) lives in the integration file.
    let dir = scratch_dir(
        "a_connection_sending_shutdown_ends_the_daemon_and_lock_removal_is_reported".to_string(),
    );
    let port = free_port(40701);
    let nonce = "6f2c1a48e0b7d9c3".to_string();
    let record = LockRecord {
        address: endpoint_text(DEFAULT_ADDRESS.to_string(), port),
        nonce: nonce.to_string(),
    };
    match write_lock(&dir, &record) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match TcpListener::bind(("127.0.0.1", port.try_into().unwrap_or(0))) {
        Err(_) => {
            assert!(false);
        }
        Ok(listener) => {
            match TcpStream::connect(("127.0.0.1", port.try_into().unwrap_or(0))) {
                Err(_) => {
                    assert!(false);
                }
                Ok(reader) => {
                    // Version request, THEN the shutdown line, THEN the
                    // write end half-closed: the shape of a real interface
                    // saying GOODBYE to the daemon.
                    match reader.try_clone() {
                        Err(_) => {
                            assert!(false);
                        }
                        Ok(mut writer) => {
                            match writer.write_all(version_request_frame(&nonce).as_bytes()) {
                                Err(_) => {}
                                Ok(_) => {}
                            }
                            match proto::codec::encode_frame(&proto::codec::Message::Inbound(
                                proto::command::Command::Shutdown,
                            )) {
                                Err(_) => {}
                                Ok(frame) => match writer.write_all(frame.as_bytes()) {
                                    Err(_) => {}
                                    Ok(_) => {}
                                },
                            }
                        }
                    }
                    match reader.shutdown(std::net::Shutdown::Write) {
                        Err(_) => {}
                        Ok(_) => {}
                    }
                    let mut nowhere = interpret::wired_nowhere();
                    match serve_daemon(
                        &listener,
                        &dir,
                        1,
                        &mut nowhere,
                        "core-6f2c".to_string(),
                        TEST_STORE.to_string(),
                    ) {
                        DaemonExit::ShutdownExit(removal) => match removal {
                            Removal::Removed => {}
                            _ => {
                                assert!(false);
                            }
                        },
                        _ => {
                            assert!(false);
                        }
                    }
                    // THE LOCK FILE IS GONE (the Removal above said
                    // `Removed`; this is the FILE itself, clause (g)'s
                    // "lock removed on daemon exit" observable).
                    match read_lock(&dir) {
                        LockReading::Absent => {}
                        _ => {
                            println!("lock still present after the daemon exited");
                            assert!(false);
                        }
                    }
                    cleanup_scratch(&dir);
                }
            }
            cleanup_scratch(&dir);
        }
    }
}

// ---------------------------------------------------------------------------
// THE SIX UNPINNED ROUTES of this row's own gate, measured by the review of
// sub-row 3.6c (cycle 2): each mutant SURVIVED the whole suite, so each
// route gets its OWN test HERE — where the row's check puts them ("the
// handshake is checked BEFORE any command", "the sink flushes per line and
// latches", "15 minutes WITHOUT commands", "lock removed on daemon exit").
// ---------------------------------------------------------------------------

#[cfg(test)]
fn start_hello_answering_fake(
    host: String,
    port: i64,
    session: String,
    reply_nonce: String,
    hello_version: i64,
    store: String,
) {
    // The fake daemon of routes 1 and 2: it answers the version request with
    // a `hello` of THIS build's framing, but with the nonce and/or the
    // protocol version of ANOTHER daemon — the two ways a perfect-looking
    // `hello` is NOT our daemon, which the two comparisons of
    // `proto::handshake::check_handshake_answer` each catch: the nonce echo
    // (`HandshakeCheck::NotEchoed`) and the CLAIMED version
    // (`HandshakeCheck::VersionMismatch`).
    let spec = ListenerSpec {
        host: host.to_string(),
        port: port,
        session: session.to_string(),
        log_path: String::new(),
        answers_hello: true,
        reply_nonce: reply_nonce.to_string(),
        hello_version: hello_version,
        store: store.to_string(),
    };
    start_listening_fake(spec);
}

#[test]
fn a_hello_answer_echoing_another_nonce_is_refused_as_not_our_daemon() {
    // ROUTE 1, THE NONCE ECHO. A peer that answers the version request with
    // a WELLFORMED `hello` carrying a DIFFERENT nonce is not our daemon
    // (`core-protocol.md` ("Handshake"): a nonce that does not echo means the
    // listener is not our daemon, and "Lock file and discovery" fixes that the
    // nonce of the lock identifies WHICH
    // daemon), so [`open_session`] REFUSES with [`Attempt::NotOurDaemon`] and
    // hands out NO pair. Pinning it HERE is what makes the refusal of the
    // ECHO belong to this row's gate: the check itself lives in `proto`,
    // but the OUTCOME the interface reports is this module's.
    let port = free_port(57801);
    let asked = "6f2c1a48e0b7d9c3".to_string();
    let foreign = "11ab2233cc4455dd".to_string();
    start_hello_answering_fake(
        "127.0.0.1".to_string(),
        port,
        "core-6f2c".to_string(),
        foreign.to_string(),
        PROTOCOL_VERSION,
        TEST_STORE.to_string(),
    );
    let endpoint = Endpoint {
        host: "127.0.0.1".to_string(),
        port: port,
    };
    match wait_for_handshake(&endpoint, asked, TEST_STORE.to_string()) {
        Attempt::NotOurDaemon(at, complaint) => {
            assert!(at == endpoint_text("127.0.0.1".to_string(), port));
            assert!(complaint.len() > 0);
        }
        came_as => {
            println!(
                "the wrong-nonce hello came down as {actual:?}, other than the Attempt.NotOurDaemon refusal this row owes the interface",
                actual = came_as
            );
            assert!(false);
        }
    }
}

#[test]
fn a_hello_answer_at_another_protocol_version_is_reported_as_the_spoken_version_not_as_not_our_daemon()
 {
    // ROUTE 2, THE VERSION-MISMATCH OUTCOME (the carry-forward obligation of
    // the 3.6a/3.6b reviews): a peer answering the version request with a
    // hello that CLAIMS a version this build does not speak reaches
    // [`Attempt::VersionProblem`] with the version SEEN, the version this
    // build speaks and the configured address, and [`refuse`] turns THAT into
    // [`SessionFailure::VersionSpoken`] — a version TRANSITION is plan 3.13's,
    // so this transport starts NO second daemon there and the caller is NOT
    // told the address is occupied or that a foreign listener answered.
    // Asserting the reported FAILURE also pins the ATTEMPT, since `refuse`
    // maps EVERY other attempt to `NotAtEndpoint` (or, for nothing listening,
    // `SpawnedUnreachable`), so only `VersionProblem` can produce this text.
    let port = free_port(57901);
    let asked = "6f2c1a48e0b7d9c3".to_string();
    start_hello_answering_fake(
        "127.0.0.1".to_string(),
        port,
        "core-6f2c".to_string(),
        String::new(),
        PROTOCOL_VERSION + 1,
        TEST_STORE.to_string(),
    );
    let endpoint = Endpoint {
        host: "127.0.0.1".to_string(),
        port: port,
    };
    match wait_for_handshake(&endpoint, asked, TEST_STORE.to_string()) {
        Attempt::VersionProblem(seen, spoken, at) => {
            assert!(seen == PROTOCOL_VERSION + 1);
            assert!(spoken == PROTOCOL_VERSION);
            assert!(at == endpoint_text("127.0.0.1".to_string(), port));
            let failures = refuse(
                Attempt::VersionProblem(seen, spoken, at),
                endpoint_text("127.0.0.1".to_string(), port),
            );
            assert!(failures.len() == 1);
            for held in failures {
                match held {
                    SessionFailure::VersionSpoken(looked, spoke, at_text) => {
                        assert!(looked == PROTOCOL_VERSION + 1);
                        assert!(spoke == PROTOCOL_VERSION);
                        assert!(at_text == endpoint_text("127.0.0.1".to_string(), port));
                    }
                    reported => {
                        println!(
                            "the version mismatch was reportable as {actual:?}, not as not-our-daemon/occupied address",
                            actual = reported
                        );
                        assert!(false);
                    }
                }
            }
        }
        came_as => {
            println!(
                "the version mismatch came down as {actual:?}, other than the Attempt.VersionProblem this row owes the interface",
                actual = came_as
            );
            assert!(false);
        }
    }
}

#[test]
fn the_named_default_idle_seconds_is_the_15_minutes_without_commands_of_the_doc() {
    // ROUTE 4: [`DEFAULT_IDLE_SECONDS`] is the value that crosses the process
    // boundary of the SPAWNED daemon (`IDLE_FLAG`), so its LENGTH is part of
    // the interface even though every test of this row passes its OWN small
    // window: `core-protocol.md` ("Transport") fixes 15 MINUTES. THE LITERALS
    // BELOW
    // NINE HUNDRED AND 15 TIMES 60, NOT the constant, so the named default
    // cannot quietly become another number.
    assert!(DEFAULT_IDLE_SECONDS == 900_i64);
    assert!(DEFAULT_IDLE_SECONDS == 15_i64 * 60_i64);
}

#[test]
fn the_sink_latches_at_a_write_that_fails_on_a_socket_whose_reader_has_gone_away() {
    // ROUTE 5a — the reachable arm of the sink's obligation ("the sink
    // FLUSHES per line and latches the FIRST failure on BOTH arms"): a
    // [`LatchSink`] writing to a connection whose reader has shut down its
    // read end LATCHES, so the line AFTER the break is DROPPED instead of
    // going out of order (plan 3.3's writer has ALREADY counted the failed
    // frame as terminal and cannot observe the sink — the obligation
    // `core/src/protocol/writer.rs` puts on this sink). The loop is a
    // TOOLCHAIN PROBE FACT, pinned as an assertion by the peer: with the
    // reader gone the FIRST `write_all` is still ACCEPTED into the socket
    // buffer and the FLUSH that follows reports OK (an unbuffered socket has
    // nothing to flush), so the failure arrives with the peer's RST on a
    // LATER write — hence "one of the writes of a latched sink HAS to fail",
    // given 20 tries and 50 ms each.
    let port = free_port(57701);
    match TcpListener::bind(("127.0.0.1", port.try_into().unwrap_or(0))) {
        Err(_) => {
            assert!(false);
        }
        Ok(listener) => {
            let spec = QuietPeerSpec {
                host: "127.0.0.1".to_string(),
                port: port,
                nonce: String::new(),
                wait_before_millis: 0,
                sends_version_request: false,
                sends_shutdown: false,
                closes_write: false,
                closes_read: true,
                write_after_connect_millis: 0,
                hold_millis: 0,
            };
            start_quiet_peer(spec);
            match listener.accept() {
                Err(_) => {
                    assert!(false);
                }
                Ok(pair) => {
                    let mut sink = LatchSink {
                        writer: pair.0,
                        broken: false,
                        clock: new_command_clock(Instant::now()),
                    };
                    let mut tries: i64 = 0;
                    while !sink.broken && tries < 20 {
                        sink.write_line("one\n".to_string());
                        tries += 1;
                        std::thread::sleep(millis_pause(50));
                    }
                    if !sink.broken {
                        println!("the sink never latched on a socket whose reader is gone");
                        assert!(false);
                    }
                }
            }
        }
    }
}

#[test]
fn the_sink_latches_at_a_flush_that_fails_on_an_already_written_line() {
    // ROUTE 5b — the FLUSH arm, named as `core/src/main.rs` names its own
    // sink test. THAT test can hand `LatchLines` a writer whose FLUSH fails,
    // because `LatchLines` is GENERIC over a `std::io::Write`; the writer of
    // [`LatchSink`] is a `TcpStream`, and on THIS toolchain `TcpStream::flush`
    // is the default NO-OP of `std::io::Write` — the probe above PINS
    // that, with the peer's read end CLOSED the failure shows up as `Broken
    // pipe` on the SECOND write while the FLUSH of the FIRST reports OK —
    // so NO socket can hand a FAILURE to the flush arm of THIS module. What
    // is pinned HERE is therefore the arm ITSELF, read back out of this
    // file: the arm that FOLLOWS the flush call has to be an `Err` arm that
    // SETS `broken`, exactly as the write arm does, so DROPPING the latch
    // from the flush arm FAILS this test and the two arms stay SYMMETRIC.
    // The scan is FORMATTING-AGNOSTIC (the workspace is rustfmt-formatted,
    // see AGENTS.md): the `Err(_)` opener must appear within TWO lines of
    // the call before any `Ok(` arm can preempt it, and the latch must
    // appear within TWO lines of that opener (or ON its line).
    // (The arm being UNREACHABLE for a socket is RECORDED for the reviewer:
    // closing it properly means the `std::io::Write` SEAM of `LatchLines`,
    // which is a production change this sub-row does not make.)
    let mut flush_call_seen = false;
    let mut flush_arm_latches = false;
    match std::fs::read("src/technical/transport.rs".to_string()) {
        Err(_) => {}
        Ok(held) => match String::from_utf8(held) {
            Err(_) => {}
            Ok(text) => {
                let lines: Vec<&str> = text.split("\n").collect();
                for index in 0..lines.len() {
                    if !lines[index].contains("self.writer.flush()") {
                        continue;
                    }
                    flush_call_seen = true;
                    let mut opener = index + 1;
                    while opener < lines.len() && opener <= index + 2 {
                        if lines[opener].contains("Ok(") {
                            break;
                        }
                        if lines[opener].contains("Err(_)") {
                            if lines[opener].contains("self.broken = true") {
                                flush_arm_latches = true;
                            }
                            let mut arm = opener + 1;
                            while arm < lines.len() && arm <= opener + 2 {
                                if lines[arm].contains("Ok(") {
                                    break;
                                }
                                if lines[arm].contains("self.broken = true") {
                                    flush_arm_latches = true;
                                    break;
                                }
                                arm += 1;
                            }
                            break;
                        }
                        opener += 1;
                    }
                }
            }
        },
    }
    if !flush_call_seen {
        println!("this file no longer flushes per line, so the flush arm is GONE");
        assert!(false);
    }
    if !flush_arm_latches {
        println!("the flush arm of the sink latch no longer latches the first failure");
        assert!(false);
    }
}

#[test]
fn a_connection_that_never_sends_a_line_ends_the_session_as_the_connections_idle_timeout() {
    // ROUTE 6a — the CONNECTION's OWN READ DEADLINE, the half of
    // `core-protocol.md` ("Transport"), 15 minutes "without commands", that
    // [`serve_one_connection`] implements: the idle timeout IS the read
    // timeout of the open stream (the doc's clause, and the reason the
    // handshake's SHORT timeout is WIDENED in [`open_session`] before the
    // pair goes out). A timed-out read hands plan 3.4's loop
    // [`interpret::TextRead::Done`], so the END OF INPUT it ended on is told
    // apart ONLY by `StreamText`'s FLAG — hence the assertion HERE on
    // [`SessionEnd::IdleTimeout`] itself, which NOTHING in the suite checked
    // before (the live lifecycle test is satisfied by the accept clock alone,
    // see the two tests below). ONE SECOND stands in for the 15 MINUTES;
    // the peer's write end stays OPEN, so the session CANNOT end at end-of-
    // input, and the ONLY thing that can end it is the DEADLINE.
    let port = free_port(57501);
    match TcpListener::bind(("127.0.0.1", port.try_into().unwrap_or(0))) {
        Err(_) => {
            assert!(false);
        }
        Ok(listener) => {
            let spec = QuietPeerSpec {
                host: "127.0.0.1".to_string(),
                port: port,
                nonce: "6f2c1a48e0b7d9c3".to_string(),
                wait_before_millis: 0,
                sends_version_request: true,
                sends_shutdown: false,
                closes_write: false,
                closes_read: false,
                write_after_connect_millis: 0,
                hold_millis: 4000,
            };
            start_quiet_peer(spec);
            match listener.accept() {
                Err(_) => {
                    assert!(false);
                }
                Ok(pair) => {
                    let mut nowhere = interpret::wired_nowhere();
                    let session_text = "core-6f2c".to_string();
                    let served =
                        serve_one_connection(pair.0, 1, &session_text, TEST_STORE, &mut nowhere);
                    match served.0 {
                        SessionEnd::IdleTimeout => {}
                        _ => {
                            println!(
                                "the quiet connection ended otherwise than SessionEnd::IdleTimeout"
                            );
                            assert!(false);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_daemon_that_never_sees_a_connection_exits_idle_on_the_accept_loop_clock() {
    // ROUTE 6b — the ACCEPT-LOOP clock, the OTHER route to the same
    // documented exit: a listener NOBODY ever connects to, so the daemon
    // DIES on `waited >= idle_millis` with no connection in hand and NO
    // command seen, REMOVING the lock file (`data-files.md`, "`state/`").
    // Distinct from the test above because NOTHING is being SERVED there — that is
    // the reading of "WITHOUT commands" at the accept boundary.
    let dir = scratch_dir(
        "a_daemon_that_never_sees_a_connection_exits_idle_on_the_accept_loop_clock".to_string(),
    );
    let port = free_port(57601);
    let nonce = "6f2c1a48e0b7d9c3".to_string();
    let record = LockRecord {
        address: endpoint_text("127.0.0.1".to_string(), port),
        nonce: nonce.to_string(),
    };
    match write_lock(&dir, &record) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match TcpListener::bind(("127.0.0.1", port.try_into().unwrap_or(0))) {
        Err(_) => {
            assert!(false);
        }
        Ok(listener) => {
            let mut nowhere = interpret::wired_nowhere();
            match serve_daemon(
                &listener,
                &dir,
                1,
                &mut nowhere,
                "core-6f2c".to_string(),
                TEST_STORE.to_string(),
            ) {
                DaemonExit::IdleExit(removal) => match removal {
                    Removal::Removed => {}
                    _ => {
                        println!("the idle exit of the accept clock did not report the removal");
                        assert!(false);
                    }
                },
                _ => {
                    println!("a daemon with no connection at all exited otherwise than IdleExit");
                    assert!(false);
                }
            }
            match read_lock(&dir) {
                LockReading::Absent => {}
                _ => {
                    println!("the lock file survived the idle exit");
                    assert!(false);
                }
            }
            cleanup_scratch(&dir);
        }
    }
}

#[test]
fn a_quiet_connection_ends_the_daemon_through_the_idle_timeout_arm_of_the_accept_loop() {
    // ROUTE 6c — the ARM that CONNECTS the two routes:
    // `SessionEnd::IdleTimeout => return DaemonExit::IdleExit(remove_lock(
    // data_dir))`. A connection that answers the version request and then
    // goes SILENT hands [`serve_one_connection`] the IdleTimeout of the test
    // above, and a SECOND interface is QUEUED BEHIND it sending `shutdown`:
    // the pinned build RETURNS on that arm, NEVER accepting the queued
    // one, so the exit IS `IdleExit`; an arm replaced by a NO-OP WALKS ON
    // to the queued interface and reports `ShutdownExit` — the accept-loop
    // clock CANNOT produce that difference, which is why the finding says
    // the READ-DEADLINE route was pinned by NOTHING. The 500 ms delay of
    // the shutdown interface FIXES the accept ORDER (the quiet connection
    // is connected first and is the one ACCEPTED).
    let dir = scratch_dir(
        "a_quiet_connection_ends_the_daemon_through_the_idle_timeout_arm_of_the_accept_loop"
            .to_string(),
    );
    let port = free_port(57401);
    let nonce = "6f2c1a48e0b7d9c3".to_string();
    let record = LockRecord {
        address: endpoint_text("127.0.0.1".to_string(), port),
        nonce: nonce.to_string(),
    };
    match write_lock(&dir, &record) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match TcpListener::bind(("127.0.0.1", port.try_into().unwrap_or(0))) {
        Err(_) => {
            assert!(false);
        }
        Ok(listener) => {
            let quiet = QuietPeerSpec {
                host: "127.0.0.1".to_string(),
                port: port,
                nonce: nonce.to_string(),
                wait_before_millis: 0,
                sends_version_request: true,
                sends_shutdown: false,
                closes_write: false,
                closes_read: false,
                write_after_connect_millis: 0,
                hold_millis: 5000,
            };
            start_quiet_peer(quiet);
            let bye = QuietPeerSpec {
                host: "127.0.0.1".to_string(),
                port: port,
                nonce: nonce.to_string(),
                wait_before_millis: 500,
                sends_version_request: true,
                sends_shutdown: true,
                closes_write: true,
                closes_read: false,
                write_after_connect_millis: 0,
                hold_millis: 0,
            };
            start_quiet_peer(bye);
            let mut nowhere = interpret::wired_nowhere();
            match serve_daemon(
                &listener,
                &dir,
                2,
                &mut nowhere,
                "core-6f2c".to_string(),
                TEST_STORE.to_string(),
            ) {
                DaemonExit::IdleExit(removal) => match removal {
                    Removal::Removed => {}
                    _ => {
                        println!("the read-deadline exit did not report the removal");
                        assert!(false);
                    }
                },
                DaemonExit::ShutdownExit(_) => {
                    println!(
                        "the accept loop served the QUEUED interface: the SessionEnd::IdleTimeout arm of serve_daemon is a NO-OP"
                    );
                    assert!(false);
                }
                _ => {
                    println!("the daemon came down otherwise than IdleExit");
                    assert!(false);
                }
            }
            match read_lock(&dir) {
                LockReading::Absent => {}
                _ => {
                    println!("the lock file survived the read-deadline exit");
                    assert!(false);
                }
            }
            cleanup_scratch(&dir);
        }
    }
}

// ---------------------------------------------------------------------------
// Issue #21: a command STREAMING progress across the window boundary
// ---------------------------------------------------------------------------

#[cfg(test)]
struct SlowStreamingWork {
    pub tick_millis: i64,
}

#[cfg(test)]
impl interpret::Work for SlowStreamingWork {
    // THE STREAMING WORK of the test below: FIVE `progress` lines, ONE per
    // `tick_millis` PAUSE, then the terminal `result` — the shape a long
    // T1/T2 command puts on the wire. The command's RUN TIME (five ticks)
    // OUTLASTS the window of its OWN connection, and its events CROSS the
    // boundary a shorter command would have drawn.
    fn do_command(
        &mut self,
        command: proto::command::Command,
        sink: &mut dyn EventSink,
    ) -> interpret::Answered {
        let name = proto::command::command_name(&command);
        let mut stream = crate::protocol::writer::start(name.to_string(), 5);
        let mut written: i64 = 0;
        while written < 5 {
            match crate::protocol::writer::progress(&mut stream, sink, None) {
                Err(_reason) => {
                    println!("the streaming work could not write a progress line");
                    assert!(false);
                }
                Ok(_done) => {}
            }
            written += 1;
            std::thread::sleep(millis_pause(self.tick_millis));
        }
        match crate::protocol::writer::succeed(
            &mut stream,
            sink,
            &serde_json::Map::<String, Value>::new(),
        ) {
            Err(_reason) => {
                println!("the streaming work could not write its result line");
                assert!(false);
            }
            Ok(()) => {}
        }
        return interpret::Answered::EndedWith;
    }
}

#[test]
fn a_command_streaming_progress_across_the_idle_window_still_answers_and_the_daemon_idles_out_after_it()
 {
    // THE IN-PROCESS TWIN OF THE RUNNING-COMMAND LIFECYCLE TEST, WITH
    // STREAMING (issue #21): ONE connection sends ONE `analyze` whose work
    // STREAMS FIVE `progress` lines, crossing the WHOLE length of the
    // window; the command SURVIVES its own window (the running command is
    // NOT idle time, decisions 8c and 14), ANSWERS, and the daemon STILL
    // idles out on the window's REMAINDER after the terminal event, the
    // lock REMOVED. The stream the peer COLLECTS proves the events really
    // FLOWED mid-command — FIVE `progress` lines and the `result`, one
    // CONTIGUOUS block — and a session killed mid-command by its own
    // window would END that stream BEFORE the `result`, which the shape
    // REFUSES. ALL bounds are DERIVED from the two PARAMETERS of the test,
    // the work's length and the window, never from the wall clock of THIS
    // run (the issue #11 rule of the remainder pins).
    let dir = scratch_dir(
        "a_command_streaming_progress_across_the_idle_window_still_answers_and_the_daemon_idles_out_after_it"
            .to_string(),
    );
    let port = free_port(59001);
    let nonce = "6f2c1a48e0b7d9c3".to_string();
    match write_lock(
        &dir,
        &LockRecord {
            address: endpoint_text("127.0.0.1".to_string(), port),
            nonce: nonce.to_string(),
        },
    ) {
        Err(_) => {
            println!(
                "the streaming-command test could not write its lock file at port [{at}]",
                at = port.to_string()
            );
            cleanup_scratch(&dir);
            assert!(false);
        }
        Ok(_) => {}
    }
    let idle_seconds: i64 = 2;
    let ticks: i64 = 5;
    let tick_millis: i64 = 500;
    let work_millis = ticks * tick_millis;
    match TcpListener::bind(("127.0.0.1", port.try_into().unwrap_or(0))) {
        Err(_) => {
            println!(
                "the streaming-command daemon could not bind its listener at port [{at}]",
                at = port.to_string()
            );
            cleanup_scratch(&dir);
            assert!(false);
        }
        Ok(listener) => {
            // THE INTERFACE, CONNECTED AND WRITING BY THE CALLER (the
            // backlog pattern of [`QuietPeerJob`]): the handshake and the
            // ONE command line are in the backlog BEFORE the accept loop
            // moves, and the socket STAYS OPEN to the END — the session
            // ends on its READ DEADLINE, the route of 6c, NOT at an EOF.
            let short: u16 = port.try_into().unwrap_or(0);
            let peer_attempt = TcpStream::connect(("127.0.0.1".to_string(), short));
            let peer = match peer_attempt {
                Err(_) => {
                    println!("the streaming-command peer could not connect to its daemon");
                    cleanup_scratch(&dir);
                    assert!(false);
                    return;
                }
                Ok(socket) => socket,
            };
            match peer.try_clone() {
                Err(_) => {
                    println!("the streaming-command peer socket could not be cloned");
                    cleanup_scratch(&dir);
                    assert!(false);
                }
                Ok(mut peer_writer) => {
                    for frame in [
                        version_request_frame(&nonce.to_string()),
                        test_analyze_frame("sleeping-analysis".to_string()),
                    ]
                    .to_vec()
                    {
                        match peer_writer.write_all(frame.as_bytes()) {
                            Err(_) => {}
                            Ok(_) => {}
                        }
                    }
                    match peer_writer.flush() {
                        Err(_) => {}
                        Ok(_) => {}
                    }
                    // The CLONE's own write end DIES with it; the PEER's
                    // socket keeps its write end OPEN, so ONLY the read
                    // deadline can end this session.
                    drop(peer_writer);
                    let mut work = SlowStreamingWork {
                        tick_millis: tick_millis,
                    };
                    let started = Instant::now();
                    let exit = serve_daemon(
                        &listener,
                        &dir,
                        idle_seconds,
                        &mut work,
                        "core-6f2c".to_string(),
                        TEST_STORE.to_string(),
                    );
                    let spent = millis_between(started, Instant::now());
                    match exit {
                        DaemonExit::IdleExit(removal) => match removal {
                            Removal::Removed => {}
                            _ => {
                                println!("the streaming idle exit did not report the removal");
                                assert!(false);
                            }
                        },
                        _ => {
                            println!(
                                "the streaming command ended the daemon otherwise than IdleExit"
                            );
                            assert!(false);
                        }
                    }
                    // THE STREAM THE PEER COLLECTS: hello, then the WHOLE
                    // streaming block — FIVE `progress` lines and the
                    // `result`, CONTIGUOUS and in order.
                    let lines = read_stream_lines(&peer);
                    let seen = kinds_of(&lines);
                    if seen
                        != "hello|progress|progress|progress|progress|progress|result".to_string()
                    {
                        println!("the streaming command's stream was [{seen}]");
                        cleanup_scratch(&dir);
                        assert!(false);
                    }
                    // DERIVED bounds: the session's LAST read carries the
                    // window's REMAINDER measured from the TERMINAL event,
                    // so the daemon dies one window AFTER the work's END —
                    // which is `work_millis` after the START; the idle exit
                    // lands AT EARLIEST that plus the window minus the
                    // scheduler's slack, and AT LATEST it plus the window
                    // plus the accept poll's slack DOUBLED (250 ms polls,
                    // the same kind of margin the shared-window tests use).
                    let around_ms = work_millis + idle_seconds * 1000;
                    if spent < around_ms - 700 || spent > around_ms + 5000 {
                        println!(
                            "the streaming daemon lived {ms} ms, not within [WORK + WINDOW] plus slack of [{low}, {high}]",
                            ms = spent.to_string(),
                            low = (around_ms - 700).to_string(),
                            high = (around_ms + 5000).to_string()
                        );
                        cleanup_scratch(&dir);
                        assert!(false);
                    }
                    match read_lock(&dir) {
                        LockReading::Absent => {}
                        _ => {
                            println!("the lock file survived the streaming idle exit");
                            cleanup_scratch(&dir);
                            assert!(false);
                        }
                    }
                    cleanup_scratch(&dir);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 3.6d: the ONE shared idle window of user decision 39
// ---------------------------------------------------------------------------

/// The shape of one fake interface of the SHARED-WINDOW tests below, as DATA
/// for [`start_quiet_peer`]: WHEN it shows up, WHAT command lines it sends,
/// whether it CLOSES its write end (a `false` means its session can ONLY end
/// on its READ deadline), and how long it then HOLDS the socket OPEN. Bundled
/// in a STRUCT because of this toolchain's [`std::thread::spawn`] fact (see
/// [`QuietPeerSpec`]).
#[cfg(test)]
struct PeerShape {
    pub wait_before_millis: i64,
    pub sends_version_request: bool,
    pub sends_shutdown: bool,
    pub closes_write: bool,
    pub hold_millis: i64,
    pub write_after_connect_millis: i64,
}

#[cfg(test)]
fn quiet_shape(port: i64, nonce: String, shape: PeerShape) -> QuietPeerSpec {
    return QuietPeerSpec {
        host: "127.0.0.1".to_string(),
        port: port,
        nonce: nonce.to_string(),
        wait_before_millis: shape.wait_before_millis,
        sends_version_request: shape.sends_version_request,
        sends_shutdown: shape.sends_shutdown,
        closes_write: shape.closes_write,
        closes_read: false,
        write_after_connect_millis: shape.write_after_connect_millis,
        hold_millis: shape.hold_millis,
    };
}

/// Drive ONE [`serve_daemon`] call of a GIVEN window against TWO interfaces and
/// report the exit PLUS how long the daemon LIVED, measured from the moment
/// BEFORE the accept loop started. EVERY exit path of the daemon also REMOVES
/// the lock file (`data-files.md`, "`state/`"), which is asserted HERE so
/// each test
/// below only has to state WHICH exit it expects. THE wall-clock length is
/// what 3.6c could not keep under ONE window: its `waited = 0;` reset plus a
/// FULL `idle_seconds` read deadline made the tail after the last command
/// line ~2x the timeout (~30 MINUTES of `state/core.lock` at the documented
/// default), and decision 39 chose the reading in which that is IMPOSSIBLE.
#[cfg(test)]
fn shared_window_run(
    dir_name: String,
    base: i64,
    window_seconds: i64,
    first: PeerShape,
    second: PeerShape,
) -> (DaemonExit, i64) {
    let dir = scratch_dir(dir_name.to_string());
    let port = free_port(base);
    let nonce = "6f2c1a48e0b7d9c3".to_string();
    match write_lock(
        &dir,
        &LockRecord {
            address: endpoint_text("127.0.0.1".to_string(), port),
            nonce: nonce.to_string(),
        },
    ) {
        Err(_) => {
            println!(
                "the shared-window test could not write its lock file in its scratch dir at port [{at}]",
                at = port.to_string()
            );
            cleanup_scratch(&dir);
            assert!(false);
        }
        Ok(_) => {}
    }
    match TcpListener::bind(("127.0.0.1", port.try_into().unwrap_or(0))) {
        Err(_) => {
            // A PORT ANOTHER TEST OF THIS MODULE IS STILL HOLDING: the bases of
            // [`free_port`] and of [`shared_window_run`] MUST BE PAIRWISE
            // DISTINCT, because the suite runs these tests AT THE SAME TIME
            // (`nproc` of them on this box) and their listeners OVERLAP.
            println!(
                "the shared-window daemon could not bind its own listener at port [{at}]: another test of this module still holds that port",
                at = port.to_string()
            );
            let lost = remove_lock(&dir);
            cleanup_scratch(&dir);
            assert!(false);
            return (
                DaemonExit::ListenerBroken(
                    "this test could not bind its own listener".to_string(),
                    lost,
                ),
                0,
            );
        }
        Ok(listener) => {
            start_quiet_peer(quiet_shape(port, nonce.to_string(), first));
            start_quiet_peer(quiet_shape(port, nonce.to_string(), second));
            let mut nowhere = interpret::wired_nowhere();
            let started = Instant::now();
            let exit = serve_daemon(
                &listener,
                &dir,
                window_seconds,
                &mut nowhere,
                "core-6f2c".to_string(),
                TEST_STORE.to_string(),
            );
            let spent = millis_between(started, Instant::now());
            match read_lock(&dir) {
                LockReading::Absent => {}
                _ => {
                    println!("the lock file survived the exit of the shared-window daemon");
                    cleanup_scratch(&dir);
                    assert!(false);
                }
            }
            cleanup_scratch(&dir);
            return (exit, spent);
        }
    }
}

#[cfg(test)]
fn write_scratch_config(dir: &std::path::PathBuf, text: String) {
    match std::fs::write(&dir.join(CONFIG_FILE_NAME.to_string()), text) {
        Err(_) => {
            cleanup_scratch(dir);
            assert!(false);
        }
        Ok(_) => {}
    }
}

#[test]
fn an_interface_that_arrives_without_reading_a_command_line_never_extends_the_window() {
    // THE TEST 3.6d INVERTS: 3.6c pinned the accept-boundary reading of the
    // OPEN question with `the_accept_loop_idle_clock_starts_over_after_a_connection_is_served`
    // (same window, same interfaces, expects `ShutdownExit`), and the USER chose
    // option A (decision 39): the 15 minutes "without commands" of
    // `core-protocol.md` ("Transport") are measured from the last COMMAND LINE
    // read ANYWHERE,
    // so an interface merely ARRIVING restarts NOTHING and this daemon is
    // ALREADY GONE when its second interface shows up. WINDOW 6 SECONDS: the
    // FIRST interface ARRIVES at 3 s and sends NOTHING (it reads no command
    // line, so its session contributes NOTHING to the clock beyond its own
    // length); a second one ARRIVES at 8 s carrying `shutdown` and is NEVER
    // ACCEPTED, because the window ran out at 6 s — 2 s of margin. MUTANT:
    // putting the arrival reset back spends the clock from that 3 s ARRIVAL,
    // so the daemon is alive to 8 s (1 s of margin inside its own extended
    // window), the shutdown interface is SERVED, and the exit is ShutdownExit
    // ~8.1 s, which the 7300 ms bound below refuses as well. Both margins
    // stand AGAINST the 250 ms accept poll of [`serve_daemon`], and the
    // interface's ARRIVAL is anchored to the CALLER's clock (see
    // [`QuietPeerJob`]), so thread-start latency can only make the SECOND
    // interface LATE, NEVER EARLY.
    let ran = shared_window_run(
        "an_interface_that_arrives_without_reading_a_command_line_never_extends_the_window"
            .to_string(),
        57301,
        6,
        PeerShape {
            wait_before_millis: 3000,
            write_after_connect_millis: 0,
            sends_version_request: false,
            sends_shutdown: false,
            closes_write: true,
            hold_millis: 0,
        },
        PeerShape {
            wait_before_millis: 8000,
            write_after_connect_millis: 0,
            sends_version_request: true,
            sends_shutdown: true,
            closes_write: true,
            hold_millis: 0,
        },
    );
    match ran.0 {
        DaemonExit::IdleExit(removal) => match removal {
            Removal::Removed => {}
            _ => {
                println!("the shared-window idle exit did not report the removal of the lock");
                assert!(false);
            }
        },
        DaemonExit::ShutdownExit(_) => {
            println!(
                "an interface that ARRIVED after the window had already run out was SERVED: arriving RESTARTED the idle clock, which decision 39 forbids"
            );
            assert!(false);
        }
        came_as => {
            println!(
                "the daemon came down as {actual:?}, otherwise than on the shared idle window",
                actual = came_as
            );
            assert!(false);
        }
    }
    if ran.1 < 5800 || ran.1 > 7300 {
        println!(
            "the daemon lived {ms} ms on a 6 SECOND window an interface ARRIVED inside: the arrival EXTENDED it",
            ms = ran.1.to_string()
        );
        assert!(false);
    }
}

#[test]
fn a_session_that_reads_no_command_line_consumes_its_whole_length_of_the_window() {
    // Clause (i): the interface ARRIVES at 2.5 s of the 6 SECOND window, sends
    // NOTHING AT ALL, and holds its socket OPEN silently for 3 SECONDS — so
    // the SESSION is 3 SECONDS LONG and ends at EOF, reading no command line,
    // which makes its WHOLE length the silence the shared clock must LOSE
    // ([`SessionSilence::Silent`]). The window is therefore spent at ~6 s (the
    // 2.5 s the ACCEPT loop polled PLUS the 3 s of silence) and the `shutdown`
    // interface arriving at 7.5 s is NEVER served — 1.5 s of margin. MUTANT:
    // ignoring what the session REPORTED and treating every session as if it
    // had read a command line (`since_command_ms` SET to the silence instead of
    // ADDING it to the time ALREADY counted) leaves the clock at 3 SECONDS at
    // t=5.5, so the interface at 7.5 s IS ACCEPTED (1 s of margin inside the
    // mutant's extended window) and the exit becomes ShutdownExit ~7.6 s,
    // which the 7300 ms bound below refuses as well.
    let ran = shared_window_run(
        "a_session_that_reads_no_command_line_consumes_its_whole_length_of_the_window".to_string(),
        57201,
        6,
        PeerShape {
            wait_before_millis: 2500,
            write_after_connect_millis: 0,
            sends_version_request: false,
            sends_shutdown: false,
            closes_write: false,
            hold_millis: 3000,
        },
        PeerShape {
            wait_before_millis: 7500,
            write_after_connect_millis: 0,
            sends_version_request: true,
            sends_shutdown: true,
            closes_write: true,
            hold_millis: 0,
        },
    );
    match ran.0 {
        DaemonExit::IdleExit(removal) => match removal {
            Removal::Removed => {}
            _ => {
                println!("the shared-window idle exit did not report the removal of the lock");
                assert!(false);
            }
        },
        DaemonExit::ShutdownExit(_) => {
            println!(
                "the daemon lived on past the window a SILENT session had used up: the silence that session left was NOT charged to the shared clock"
            );
            assert!(false);
        }
        came_as => {
            println!(
                "the daemon came down as {actual:?}, otherwise than on the shared idle window",
                actual = came_as
            );
            assert!(false);
        }
    }
    if ran.1 < 5800 || ran.1 > 7300 {
        println!(
            "the daemon lived {ms} ms after the window was already spent by a session that read no command",
            ms = ran.1.to_string()
        );
        assert!(false);
    }
}

#[test]
fn a_session_that_used_its_window_leaves_only_the_remainder_for_the_next_connection() {
    // Clause (ii): the 30-MINUTE TAIL MUST BE IMPOSSIBLE — a connection that
    // already USED its window leaves only the REMAINDER for the next one.
    //
    // GitHub issue #11 (the flake): this test used to pin the reading by
    // MEASURING THE WALL CLOCK of the daemon — the schedule of the two fake
    // interfaces below is a table of `thread::sleep`s, and a sleep under the
    // load of a second concurrent test run overshoots by seconds, which is
    // BOTH directions of the old 5100..8000 ms band. The band is GONE: what
    // this test pins is the REMAINDER THE CODE DERIVES, which is a value and
    // needs no clock at all. The live daemon half below still pins the exit
    // and the removal; the exact numbers of the scenario are pinned HERE.
    //
    // THE SCENARIO AS THE CODE SEES IT: window 6 SECONDS; the first interface
    // reads a `version` COMMAND LINE, so the shared clock restarts from THAT
    // line, and its session then sits silent until its socket drops at 4 s —
    // the session reports [`SessionSilence::Restarted`] of ~4 SECONDS, which is
    // what `serve_daemon` puts into `since_command_ms`; the next interface is
    // then accepted with the REMAINDER of the window, never the window.
    const WINDOW_SECONDS: i64 = 6;
    let idle_millis = WINDOW_SECONDS * 1000;
    let silence_after_the_command_line_ms: i64 = 4000;
    let remainder = whole_seconds_left(idle_millis - silence_after_the_command_line_ms);
    // THE PIN: 2 SECONDS, NOT 6 — the next connection is handed the remainder,
    // so the daemon can live at most ONE window after the last command line.
    assert_eq!(
        remainder, 2,
        "a session that used 4 s of a 6 SECOND window must leave 2 s for the next connection"
    );
    // NEVER ~TWO WINDOWS: the whole life of the daemon is the window up to the
    // command line PLUS the remainder the next connection is handed.
    assert!(
        idle_millis + remainder * 1000 <= 2 * idle_millis,
        "the tail of one window plus the remainder is inside the two-window bound 3.6d promises"
    );
    // The FLOOR of the same derivation: a window already SPENT still hands the
    // next connection one second, never ZERO (which would end a session before
    // it read anything) and never the FULL window again (which would be the
    // ~2x tail this clause forbids).
    assert_eq!(whole_seconds_left(0), 1);
    assert_eq!(whole_seconds_left(-5000), 1);
    // The seam that ARMS the socket of the connection (3.6d): the connection
    // re-arms EVERY read to what is LEFT of the window it was handed, with the
    // same never-below-ONE-SECOND floor.
    assert_eq!(remaining_window_seconds(remainder, 0), 2);
    assert_eq!(remaining_window_seconds(remainder, 1500), 1);
    assert_eq!(remaining_window_seconds(remainder, 6000), 1);

    // THE LIVE HALF, load-proof by design: WINDOW 6 SECONDS, the FIRST
    // interface reads a `version` line at ONCE and drops its socket at 4 s,
    // the SECOND arrives at 4.3 s and sits silent to 9.3 s. The exit MUST be
    // the idle timeout of that second session (the remainder hands it the
    // read deadline) and MUST remove the lock; the daemon may never live near
    // TWO windows, which a 3-window bound catches without a single
    // millisecond of schedule margin. The exact lifetime is pinned by the
    // derivation above, and the SAME mutant (a late connection handed the
    // FULL window) is caught LIVE by
    // `a_late_connection_gets_the_remainder_of_the_window_as_its_first_read_deadline`.
    let ran = shared_window_run(
        "a_session_that_used_its_window_leaves_only_the_remainder_for_the_next_connection"
            .to_string(),
        57101,
        WINDOW_SECONDS,
        PeerShape {
            wait_before_millis: 0,
            write_after_connect_millis: 0,
            sends_version_request: true,
            sends_shutdown: false,
            closes_write: false,
            hold_millis: 4000,
        },
        PeerShape {
            wait_before_millis: 4300,
            write_after_connect_millis: 0,
            sends_version_request: false,
            sends_shutdown: false,
            closes_write: false,
            hold_millis: 5000,
        },
    );
    match ran.0 {
        DaemonExit::IdleExit(removal) => match removal {
            Removal::Removed => {}
            _ => {
                println!("the idle exit did not report the removal of the lock");
                assert!(false);
            }
        },
        came_as => {
            println!(
                "the daemon came down as {actual:?}, otherwise than idle",
                actual = came_as
            );
            assert!(false);
        }
    }
    if ran.1 > 3 * WINDOW_SECONDS * 1000 {
        println!(
            "the daemon lived {ms} ms on a {window} SECOND window: a session that used its window left more than a full window for the next connection",
            ms = ran.1.to_string(),
            window = WINDOW_SECONDS.to_string()
        );
        assert!(false);
    }
    // NO lower bound on the live half: clause (ii) is an UPPER property (the
    // tail must be the remainder, never the window), and a daemon that dies
    // EARLIER than the schedule below is scheduler drift of the SAME kind the
    // old band measured — GitHub issue #11 is fixed exactly by not pinning it.
}

#[test]
fn a_command_line_read_inside_a_session_restarts_the_window_of_that_connection() {
    // Clause (iii): a COMMAND LINE read INSIDE a session DOES restart that
    // session's window, because [`StreamText::read_text`] refreshes
    // `last_command` and the socket deadline is RE-ARMED to the window's
    // REMAINDER before EVERY blocking read. THE interface ARRIVES and is
    // ACCEPTED AT ONCE (window 6 SECONDS) but writes its FIRST command line
    // only 3 SECONDS later (`write_after_connect_millis` — the ONLY way to get
    // a COMMAND LINE into the MIDDLE of a session), then holds its socket OPEN
    // until 7.5 s. Re-armed from the line read at t=3 s the deadline of THAT
    // session runs to 9 s, so the session reaches EOF at 7.5 s (1.5 s of
    // margin) and charges [`SessionSilence::Restarted`] of 4.5 SECONDS to the
    // shared clock, and the `shutdown` interface arriving at 7.8 s IS SERVED
    // inside the re-armed window (1.2 s before that window would run out, and
    // 0.3 s AFTER the EOF that made the first session end, so it could not be
    // ACCEPTED before the first session is through with). WITHOUT the re-arm
    // the deadline of the session would still be 6 SECONDS from its START,
    // the read would expire at ~6 s — BEFORE that interface even ARRIVES — and
    // the exit would be `IdleExit`, which is what the assertion below refuses;
    // the 7400 ms bound refuses it too.
    let ran = shared_window_run(
        "a_command_line_read_inside_a_session_restarts_the_window_of_that_connection".to_string(),
        57001,
        6,
        PeerShape {
            wait_before_millis: 0,
            write_after_connect_millis: 3000,
            sends_version_request: true,
            sends_shutdown: false,
            closes_write: false,
            hold_millis: 4500,
        },
        PeerShape {
            wait_before_millis: 7800,
            write_after_connect_millis: 0,
            sends_version_request: true,
            sends_shutdown: true,
            closes_write: true,
            hold_millis: 0,
        },
    );
    match ran.0 {
        DaemonExit::ShutdownExit(removal) => match removal {
            Removal::Removed => {}
            _ => {
                println!("the shutdown exit did not report the removal of the lock");
                assert!(false);
            }
        },
        DaemonExit::IdleExit(_) => {
            println!(
                "the session died on the deadline it was handed at accept time: reading a COMMAND LINE inside the session did NOT restart its window"
            );
            assert!(false);
        }
        came_as => {
            println!(
                "the daemon came down as {actual:?}, otherwise than on the shutdown command",
                actual = came_as
            );
            assert!(false);
        }
    }
    if ran.1 < 7400 || ran.1 > 9800 {
        println!(
            "the daemon lived {ms} ms: the command line read INSIDE the session did not restart its window, or the daemon outlived it",
            ms = ran.1.to_string()
        );
        assert!(false);
    }
}

#[test]
fn a_late_connection_gets_the_remainder_of_the_window_as_its_first_read_deadline() {
    // Clause (iv): the FIRST read deadline of a connection ACCEPTED LATE is
    // the REMAINDER, NOT the full window. The interface ARRIVES at 4 s of the
    // 6 SECOND window and sends NOTHING, so ONLY its READ deadline can end
    // the session — IT holds its socket OPEN to 10 s, so NOTHING else can —
    // and the remainder is 2 SECONDS, so the exit lands at ~6 s. The `shutdown`
    // interface arriving at 7.5 s is NEVER served (1.5 s of margin). MUTANT:
    // handing every connection the FULL `idle_seconds` deadline keeps THAT
    // read going until ~10 s, which the 9000 ms bound below refuses (1 s of
    // margin).
    //
    // THE LOWER BOUND IS THE DERIVED FLOOR, NOT A SCHEDULE (GitHub issue #11):
    // the accept poll of [`serve_daemon`] runs AFTER the connection arrived, so
    // `since_command_ms` is already past 4 SECONDS when the remainder is
    // derived — 1900-1990 ms, which whole seconds LEFT TRUNCATES to the 1 SECOND
    // FLOOR. MEASURED ON THIS BOX: a run of THIS suite alone exits at 6.02 s and
    // 6.05 s (the poll delay fits inside the second remainder), while the SAME
    // test under a SECOND concurrent `cargo test` run exits at 5.02 s and 5.07 s
    // — the floor, armed a full second before the deadline it truncates to. A
    // connection handed NO window at all dies at the ACCEPT, ~4.1-4.4 s, so
    // 4800 ms is the bound that still refuses that mutant while leaving the
    // 1.5 s of scheduler drift the concurrent run needs.
    let ran = shared_window_run(
        "a_late_connection_gets_the_remainder_of_the_window_as_its_first_read_deadline".to_string(),
        56901,
        6,
        PeerShape {
            wait_before_millis: 4000,
            write_after_connect_millis: 0,
            sends_version_request: false,
            sends_shutdown: false,
            closes_write: false,
            hold_millis: 6000,
        },
        PeerShape {
            wait_before_millis: 7500,
            write_after_connect_millis: 0,
            sends_version_request: true,
            sends_shutdown: true,
            closes_write: true,
            hold_millis: 0,
        },
    );
    match ran.0 {
        DaemonExit::IdleExit(removal) => match removal {
            Removal::Removed => {}
            _ => {
                println!("the idle exit did not report the removal of the lock");
                assert!(false);
            }
        },
        came_as => {
            println!(
                "the daemon came down as {actual:?}, otherwise than idle",
                actual = came_as
            );
            assert!(false);
        }
    }
    if ran.1 < 4800 || ran.1 > 9000 {
        println!(
            "a connection accepted with 2 SECONDS LEFT lived {ms} ms: its first read deadline was the FULL window, not the remainder",
            ms = ran.1.to_string()
        );
        assert!(false);
    }
}

#[test]
fn once_a_command_completes_the_full_window_is_available_again_on_the_shared_clock() {
    // THE CLOCK RULE of decisions 8c and 14, spelled against the remainder
    // math (`remaining_window_seconds`): writing a command OUT sets the shared
    // clock's flight flag and re-arms the clock; the TERMINAL event arriving
    // INBOUND clears the flight and re-arms the clock at COMPLETION — so
    // AFTER a completed command, the WHOLE window is available again, and a
    // long run consumed NONE of it. One socket pair, ONE thread: this thread is
    // the interface (its [`StreamText`] and [`LatchSink`], ONE shared clock) and
    // the accepted peer stands for the daemon that WRITES the terminal event.
    let port = free_port(58511);
    match TcpListener::bind(("127.0.0.1".to_string(), port.try_into().unwrap_or(0))) {
        Err(_reason) => {
            println!(
                "the completion-clock test could not bind its listener at port [{at}]",
                at = port.to_string()
            );
            assert!(false);
        }
        Ok(listener) => {
            let interface_side_attempt =
                TcpStream::connect(("127.0.0.1".to_string(), port.try_into().unwrap_or(0)));
            match interface_side_attempt {
                Err(_reason) => {
                    println!("the completion-clock test could not connect to its own listener");
                    assert!(false);
                }
                Ok(interface_side) => {
                    match listener.accept() {
                        Err(_reason) => {
                            println!("the completion-clock test could not accept its own connect");
                            assert!(false);
                        }
                        Ok(daemon_pair) => {
                            let mut daemon_side = daemon_pair.0;
                            // THE INTERFACE's pair: ONE clock, read half and
                            // write half of the SAME connection.
                            let clock = new_command_clock(Instant::now());
                            match interface_side.try_clone() {
                                Err(_reason) => {
                                    println!("the interface socket could not be cloned");
                                    assert!(false);
                                }
                                Ok(sink_writer) => {
                                    let mut sink = LatchSink {
                                        writer: sink_writer,
                                        broken: false,
                                        clock: clock.clone(),
                                    };
                                    let mut text = StreamText {
                                        reader: interface_side,
                                        pending: Vec::new(),
                                        ended: false,
                                        unreadable: String::new(),
                                        timed_out: false,
                                        flushed: false,
                                        window_seconds: 60,
                                        clock: clock.clone(),
                                        commands_read: 0,
                                    };
                                    // STEP 1 — the command goes OUT over the sink:
                                    // the clock RE-ARMS at command START and the
                                    // command is IN FLIGHT (the read that follows
                                    // carries NO deadline — decision 14).
                                    let command_frame = proto::codec::encode_frame(
                                        &proto::codec::Message::Inbound(
                                            proto::command::Command::Analyze(
                                                "expense-count".to_string(),
                                                None,
                                            ),
                                        ),
                                    );
                                    match command_frame {
                                        Err(_reason) => {
                                            println!("the codec refused the analyze frame");
                                            assert!(false);
                                        }
                                        Ok(frame) => {
                                            sink.write_line(frame);
                                        }
                                    }
                                    if sink.broken || !clock.borrow().in_flight {
                                        println!(
                                            "writing a command line set nothing in flight on the shared clock"
                                        );
                                        assert!(false);
                                    }
                                    // STEP 2 — the DAEMON completes the command,
                                    // writing its terminal `result` event on the
                                    // peer's half of the socket.
                                    let result_frame = proto::codec::encode_frame(
                                        &proto::codec::Message::Outbound(
                                            proto::event::Event::Result(
                                                "analyze".to_string(),
                                                serde_json::Map::new(),
                                            ),
                                        ),
                                    );
                                    match result_frame {
                                        Err(_reason) => {
                                            println!("the codec refused the result frame");
                                            assert!(false);
                                        }
                                        Ok(frame) => {
                                            match daemon_side.write_all(frame.as_bytes()) {
                                                Err(_reason) => {
                                                    println!(
                                                        "the peer could not write the result frame"
                                                    );
                                                    assert!(false);
                                                }
                                                Ok(_count) => match daemon_side.flush() {
                                                    Err(_reason) => {
                                                        println!(
                                                            "the peer could not flush the result frame"
                                                        );
                                                        assert!(false);
                                                    }
                                                    Ok(_count) => {}
                                                },
                                            }
                                        }
                                    }
                                    // STEP 3 — the interface READS the terminal
                                    // event: the in-flight read delivered the
                                    // line, and the line CLEARS the flight.
                                    match interpret::TextInput::read_text(&mut text) {
                                        interpret::TextRead::Text(line) => {
                                            if !line.contains("result") {
                                                println!(
                                                    "the line read was not the result event: [{line}]"
                                                );
                                                assert!(false);
                                            }
                                        }
                                        other => {
                                            println!(
                                                "the in-flight read ended as {read:?} instead of handing out the result line",
                                                read = other
                                            );
                                            assert!(false);
                                        }
                                    }
                                    if clock.borrow().in_flight {
                                        println!("the terminal event left the command in flight");
                                        assert!(false);
                                    }
                                    // STEP 4 — THE SUCCESS CHECK OF DECISION 8c:
                                    // the completion re-armed the clock, so the
                                    // remainder math sees the FULL window again
                                    // — the five seconds the command MIGHT have
                                    // run consumes NOTHING.
                                    let since_completion =
                                        millis_between(clock.borrow().last_command, Instant::now());
                                    if remaining_window_seconds(60, since_completion) < 60 {
                                        println!(
                                            "after the terminal event the window reads {left} of 60, not the FULL window again",
                                            left = remaining_window_seconds(60, since_completion)
                                                .to_string()
                                        );
                                        assert!(false);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
fn test_analyze_frame(name: String) -> String {
    // The frames these tests WRITE through a sink, codec refusals ASSERTED
    // away: the events below are built for the codec to read.
    return match proto::codec::encode_frame(&proto::codec::Message::Inbound(
        proto::command::Command::Analyze(name, None),
    )) {
        Err(_reason) => {
            println!("the codec refused the analyze frame");
            assert!(false);
            String::new()
        }
        Ok(frame) => frame,
    };
}

#[cfg(test)]
fn test_progress_frame(cmd: String, done: i64, total: i64) -> String {
    return match proto::codec::encode_frame(&proto::codec::Message::Outbound(
        proto::event::Event::Progress(cmd, done, total, None, None),
    )) {
        Err(_reason) => {
            println!("the codec refused the progress frame");
            assert!(false);
            String::new()
        }
        Ok(frame) => frame,
    };
}

#[cfg(test)]
fn test_log_frame(level: String, text: String) -> String {
    return match proto::codec::encode_frame(&proto::codec::Message::Outbound(
        proto::event::Event::Log(level, text),
    )) {
        Err(_reason) => {
            println!("the codec refused the log frame");
            assert!(false);
            String::new()
        }
        Ok(frame) => frame,
    };
}

#[cfg(test)]
fn test_result_frame(cmd: String) -> String {
    return match proto::codec::encode_frame(&proto::codec::Message::Outbound(
        proto::event::Event::Result(cmd, serde_json::Map::new()),
    )) {
        Err(_reason) => {
            println!("the codec refused the result frame");
            assert!(false);
            String::new()
        }
        Ok(frame) => frame,
    };
}

#[test]
fn a_streamed_progress_or_log_line_delivered_mid_flight_re_arms_the_clock_and_never_after_the_terminal_event()
 {
    // THE SINK-HALF RULE of the amended idle row of `core-protocol.md`
    // ("Transport"), spelled AT THE SHARED CLOCK itself: a `progress` or
    // `log` line the sink DELIVERS WHILE the command is IN FLIGHT RE-ARMS
    // the window — streaming progress doubles as liveness — WITHOUT ending
    // the flight and WITHOUT being a command or a completion; AFTER the
    // terminal event the SAME line touches NOTHING, the flight's own flag
    // making the streamed-after-completion shape (illegal for the writer,
    // inert for the clock) change nothing. ONE socket pair, ONE thread:
    // this thread is the INTERFACE (its [`LatchSink`] on the connection's
    // OWN clock — the harness of `once_a_command_completes_the_full_window_
    // is_available_again_on_the_shared_clock`). What is PINNED is the
    // MOVEMENT of the clock between two of ITS OWN events (`millis_between`
    // of two instants), never a wall-clock LENGTH (the issue #11 rule).
    let port = free_port(59101);
    let short: u16 = port.try_into().unwrap_or(0);
    let listener = match TcpListener::bind(("127.0.0.1".to_string(), short)) {
        Err(_reason) => {
            println!(
                "the streamed-liveness test could not bind its listener at port [{at}]",
                at = port.to_string()
            );
            assert!(false);
            return;
        }
        Ok(held) => held,
    };
    match TcpStream::connect(("127.0.0.1".to_string(), short)) {
        Err(_reason) => {
            println!("the streamed-liveness test could not connect to its own listener");
            assert!(false);
        }
        Ok(interface_side) => match listener.accept() {
            Err(_reason) => {
                println!("the streamed-liveness test could not accept its own connect");
                assert!(false);
            }
            Ok(daemon_pair) => {
                // THE PEER STANDS FOR THE OTHER SIDE: it holds its half of
                // the connection, NOTHING is read there.
                let _peer_side = daemon_pair.0;
                let clock = new_command_clock(Instant::now());
                match interface_side.try_clone() {
                    Err(_reason) => {
                        println!("the streamed-liveness socket could not be cloned");
                        assert!(false);
                    }
                    Ok(sink_writer) => {
                        let mut sink = LatchSink {
                            writer: sink_writer,
                            broken: false,
                            clock: clock.clone(),
                        };
                        // STEP 1 — the command goes OUT: the flight is ON and
                        // the clock RE-ARMS at command START.
                        sink.write_line(test_analyze_frame("expense-count".to_string()));
                        if sink.broken || !clock.borrow().in_flight {
                            println!(
                                "writing a command line set nothing in flight on the shared clock"
                            );
                            assert!(false);
                        }
                        let after_command = clock.borrow().last_command;
                        // STEP 2 — a `progress` line STREAMED mid-flight
                        // RE-ARMS the clock at the MOMENT it LEFT the sink,
                        // and LEAVES THE FLIGHT ALONE: the pause between the
                        // command and the line is VISIBLE in the clock now,
                        // where the rule of the amended row says a quiet
                        // session's NON-streamed lines would touch NOTHING.
                        std::thread::sleep(millis_pause(120));
                        sink.write_line(test_progress_frame("analyze".to_string(), 1, 5));
                        let after_progress = clock.borrow().last_command;
                        if millis_between(after_command, after_progress) < 100 {
                            println!("the streamed progress line did not re-arm the shared clock");
                            assert!(false);
                        }
                        if !clock.borrow().in_flight {
                            println!("the streamed progress line ended the command's flight");
                            assert!(false);
                        }
                        // STEP 3 — the `log` line RE-ARMS the SAME way.
                        std::thread::sleep(millis_pause(120));
                        sink.write_line(test_log_frame(
                            "info".to_string(),
                            "still working".to_string(),
                        ));
                        if millis_between(after_progress, clock.borrow().last_command) < 100 {
                            println!("the streamed log line did not re-arm the shared clock");
                            assert!(false);
                        }
                        if !clock.borrow().in_flight {
                            println!("the streamed log line ended the command's flight");
                            assert!(false);
                        }
                        // STEP 4 — the TERMINAL event ends the flight and
                        // RE-ARMS at COMPLETION, exactly as before: the
                        // amended row changes what STREAMED lines do, not
                        // what the terminal event does.
                        std::thread::sleep(millis_pause(120));
                        sink.write_line(test_result_frame("analyze".to_string()));
                        if clock.borrow().in_flight {
                            println!("the terminal event left the command in flight");
                            assert!(false);
                        }
                        let after_terminal = clock.borrow().last_command;
                        // STEP 5 — THE INERT EDGE: the writer refuses to
                        // stream AFTER the terminal event; a line the test
                        // injects anyway MUST touch NOTHING — the window
                        // NEVER restarts a second time after a completion.
                        std::thread::sleep(millis_pause(120));
                        sink.write_line(test_progress_frame("analyze".to_string(), 2, 5));
                        if millis_between(after_terminal, clock.borrow().last_command) != 0 {
                            println!(
                                "a progress line delivered AFTER the terminal event re-armed the clock"
                            );
                            assert!(false);
                        }
                    }
                }
            }
        },
    }
}

#[test]
fn the_idle_timeout_key_is_applied_in_both_spellings_and_absent_means_the_default() {
    // User decision 40: `core.idle_timeout` (integer SECONDS) is the
    // `data-files.md` ("Configuration (TOML)") spelling of the idle timeout
    // of `core-protocol.md` ("Transport"). A NON-DEFAULT value must be
    // APPLIED in BOTH spellings this build reads (`basic_toml` reads the
    // DOTTED key that `data-files.md` ("Configuration (TOML)") names into a
    // `core` TABLE), and
    // an ABSENT key must mean [`DEFAULT_IDLE_SECONDS`] = 900 = the 15 MINUTES
    // the doc fixes.
    let dir = scratch_dir(
        "the_idle_timeout_key_is_applied_in_both_spellings_and_absent_means_the_default"
            .to_string(),
    );
    // 1. THE key is ABSENT, another `core` key is PRESENT: the DEFAULT, and
    //    NOTHING complained.
    write_scratch_config(&dir, "core.address = \"127.0.0.1:47011\"\n".to_string());
    match crate::technical::transport_cfg::idle_timeout_or_default(&dir) {
        (held_seconds, held_issues) => {
            if held_seconds != DEFAULT_IDLE_SECONDS
                || held_issues.len() != 0
                || DEFAULT_IDLE_SECONDS != 900
            {
                println!(
                    "an ABSENT core.idle_timeout did not mean the 900 seconds of the doc: {seen}",
                    seen = held_seconds.to_string()
                );
                cleanup_scratch(&dir);
                assert!(false);
            }
        }
    }
    // 2. THE DOTTED SPELLING CARRIES a NON-DEFAULT value.
    write_scratch_config(
        &dir,
        "core.address = \"127.0.0.1:47011\"\ncore.idle_timeout = 7\n".to_string(),
    );
    match crate::technical::transport_cfg::idle_timeout_or_default(&dir) {
        (held_seconds, held_issues) => {
            if held_seconds != 7 || held_issues.len() != 0 {
                println!(
                    "the dotted spelling did not APPLY core.idle_timeout = 7, it read {seen}",
                    seen = held_seconds.to_string()
                );
                cleanup_scratch(&dir);
                assert!(false);
            }
        }
    }
    // 3. THE `[core]` TABLE SPELLING of the SAME key.
    write_scratch_config(
        &dir,
        "[core]\naddress = \"127.0.0.1:47011\"\nidle_timeout = 11\n".to_string(),
    );
    match crate::technical::transport_cfg::idle_timeout_or_default(&dir) {
        (held_seconds, held_issues) => {
            if held_seconds != 11 || held_issues.len() != 0 {
                println!(
                    "the [core] table spelling did not APPLY idle_timeout = 11, it read {seen}",
                    seen = held_seconds.to_string()
                );
                cleanup_scratch(&dir);
                assert!(false);
            }
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn an_idle_timeout_key_of_the_wrong_type_zero_or_negative_is_a_typed_issue_never_a_default() {
    // The `ConfigIssue` rule of `transport_cfg`'s module doc applied to the
    // new key: a key PRESENT with the WRONG type, a ZERO (an instant idle
    // window: the daemon would exit before any interface reached it) or a
    // NEGATIVE value is refused with a typed complaint NAMING the key, and
    // NEVER quietly defaulted.
    let dir = scratch_dir(
        "an_idle_timeout_key_of_the_wrong_type_zero_or_negative_is_a_typed_issue_never_a_default"
            .to_string(),
    );
    let mut refused: i64 = 0;
    for held in [
        "core.idle_timeout = \"900\"\n".to_string(),
        "core.idle_timeout = 0\n".to_string(),
        "core.idle_timeout = -5\n".to_string(),
    ]
    .to_vec()
    {
        write_scratch_config(&dir, held.to_string());
        match crate::technical::transport_cfg::idle_timeout_or_default(&dir) {
            (held_seconds, held_issues) => {
                if held_issues.len() != 1 {
                    println!(
                        "the idle timeout key [{text}] was NOT refused: it read {seen} with {count} complaint(s)",
                        text = held,
                        seen = held_seconds.to_string(),
                        count = held_issues.len().to_string()
                    );
                    cleanup_scratch(&dir);
                    assert!(false);
                }
                match &held_issues[0] {
                    ConfigIssue::WrongType(text) => {
                        if !text.contains("idle_timeout") {
                            println!(
                                "the typed complaint [{said}] does not NAME the key",
                                said = text
                            );
                            cleanup_scratch(&dir);
                            assert!(false);
                        }
                        refused = refused + 1;
                    }
                    _ => {
                        println!(
                            "the refusal of [{text}] is not the WrongType that names the key",
                            text = held
                        );
                        cleanup_scratch(&dir);
                        assert!(false);
                    }
                }
            }
        }
    }
    if refused != 3 {
        println!(
            "only {count} of the three bad idle_timeout spellings were refused",
            count = refused.to_string()
        );
        cleanup_scratch(&dir);
        assert!(false);
    }
    cleanup_scratch(&dir);
}

#[test]
fn the_idle_timeout_flag_of_the_daemon_argv_beats_the_configuration_key() {
    // The PRECEDENCE user decision 40 fixes: the `--idle-timeout=` flag of the
    // daemon's OWN argv OVERRIDES the key (`spawn_arguments` hands the RESOLVED
    // value down as that very flag, so a parent and the child it starts agree),
    // and what the flag leaves unset falls back to the key. A key the
    // CONFIGURATION REFUSES is a typed refusal of the whole daemon settings,
    // NEVER a silent default — but an EXPLICIT flag still wins over a REFUSED
    // key, exactly as an explicit `--address=` still wins over a refused
    // `core.address`.
    let dir = scratch_dir(
        "the_idle_timeout_flag_of_the_daemon_argv_beats_the_configuration_key".to_string(),
    );
    write_scratch_config(
        &dir,
        "core.address = \"127.0.0.1:47013\"\ncore.idle_timeout = 3\n".to_string(),
    );
    let dir_text = dir.display().to_string();
    // 1. NO flag: THE KEY, not the default.
    match daemon_settings(
        [
            DAEMON_FLAG.to_string(),
            format!("{flag}{value}", flag = DATA_DIR_FLAG, value = dir_text),
        ]
        .to_vec(),
    ) {
        (Some(settings), held_issues) => {
            if settings.idle_seconds != 3 || held_issues.len() != 0 {
                println!(
                    "the --serve branch resolved {seen} idle seconds while the key says 3: the key is NOT read",
                    seen = settings.idle_seconds.to_string()
                );
                cleanup_scratch(&dir);
                assert!(false);
            }
        }
        (None, held_issues) => {
            println!(
                "a VALID core.idle_timeout refused the daemon settings with {count} issue(s)",
                count = held_issues.len().to_string()
            );
            cleanup_scratch(&dir);
            assert!(false);
        }
    }
    // 2. THE FLAG WINS over a perfectly GOOD key.
    match daemon_settings(
        [
            DAEMON_FLAG.to_string(),
            format!("{flag}{value}", flag = DATA_DIR_FLAG, value = dir_text).to_string(),
            format!("{flag}{value}", flag = IDLE_FLAG, value = "7".to_string()),
        ]
        .to_vec(),
    ) {
        (Some(settings), held_issues) => {
            if settings.idle_seconds != 7 || held_issues.len() != 0 {
                println!(
                    "the --idle-timeout= flag did not BEAT the key: resolved {seen}",
                    seen = settings.idle_seconds.to_string()
                );
                cleanup_scratch(&dir);
                assert!(false);
            }
        }
        (None, held_issues) => {
            println!(
                "the flag against a good key was refused with {count} issue(s)",
                count = held_issues.len().to_string()
            );
            cleanup_scratch(&dir);
            assert!(false);
        }
    }
    // 3. A REFUSED key with NO flag: typed refusal, NEVER the default.
    write_scratch_config(
        &dir,
        "core.address = \"127.0.0.1:47013\"\ncore.idle_timeout = 0\n".to_string(),
    );
    match daemon_settings(
        [
            DAEMON_FLAG.to_string(),
            format!("{flag}{value}", flag = DATA_DIR_FLAG, value = dir_text),
        ]
        .to_vec(),
    ) {
        (None, held_issues) => {
            if held_issues.len() != 1 {
                println!(
                    "a ZERO core.idle_timeout produced {count} issue(s)",
                    count = held_issues.len().to_string()
                );
                cleanup_scratch(&dir);
                assert!(false);
            }
            match &held_issues[0] {
                DaemonFlagIssue::ConfigRejected(rejected) => {
                    if rejected.len() != 1 {
                        println!(
                            "the refusal of the idle_timeout key is not the typed ConfigIssue list: {count}",
                            count = rejected.len().to_string()
                        );
                        cleanup_scratch(&dir);
                        assert!(false);
                    }
                }
                _ => {
                    println!(
                        "the refused idle_timeout key was reported as something other than the configuration's typed complaint"
                    );
                    cleanup_scratch(&dir);
                    assert!(false);
                }
            }
        }
        (Some(settings), _) => {
            println!(
                "a ZERO core.idle_timeout was ACCEPTED as {seen} seconds instead of refused",
                seen = settings.idle_seconds.to_string()
            );
            cleanup_scratch(&dir);
            assert!(false);
        }
    }
    // 4. An EXPLICIT flag still resolves against the SAME REFUSED key.
    match daemon_settings(
        [
            DAEMON_FLAG.to_string(),
            format!("{flag}{value}", flag = DATA_DIR_FLAG, value = dir_text).to_string(),
            format!("{flag}{value}", flag = IDLE_FLAG, value = "7".to_string()),
        ]
        .to_vec(),
    ) {
        (Some(settings), held_issues) => {
            if settings.idle_seconds != 7 || held_issues.len() != 0 {
                println!(
                    "the flag lost to a key the configuration REFUSES: {seen}",
                    seen = settings.idle_seconds.to_string()
                );
                cleanup_scratch(&dir);
                assert!(false);
            }
        }
        (None, held_issues) => {
            println!(
                "an EXPLICIT --idle-timeout= was refused because the key is bad: {count} issue(s)",
                count = held_issues.len().to_string()
            );
            cleanup_scratch(&dir);
            assert!(false);
        }
    }
    cleanup_scratch(&dir);
}

// ----------------------------------------------------------------------------
// The handshake gate of GitHub issue #1: what the DAEMON refuses, and what it
// hands to plan 3.4's loop UNCHANGED. The seam is a real socket, connected and
// written by the CALLING THREAD before the daemon serves it, so the first frame
// of the connection is fixed by the socket itself, never by a thread's schedule.
// ----------------------------------------------------------------------------

/// The frame of one command of the table, built by the codec: the scripted seam
/// of the gate tests writes REAL frames of the vocabulary, never invented bytes.
#[cfg(test)]
fn inbound_frame(command: proto::command::Command) -> String {
    match proto::codec::encode_frame(&proto::codec::Message::Inbound(command)) {
        Err(_) => {
            return String::new();
        }
        Ok(held) => {
            return held;
        }
    }
}

/// The scripted seam of the gate tests: the CALLING THREAD connects to the
/// ALREADY-BOUND listener (so the connection sits in the listener's backlog
/// BEFORE the daemon looks at it), writes `frames` as the peer's FIRST bytes,
/// and the answer is read from the SAME thread AFTER [`serve_one_connection`]
/// returned — the order of the frames is fixed by the socket, not by a thread's
/// schedule. The answer is everything the daemon wrote before it closed the
/// connection: the read ends at the EOF the refusal (or the end of the script)
/// forces, and its deadline keeps the read BOUNDED.
#[cfg(test)]
fn served_over_gate(
    listener: &TcpListener,
    window_seconds: i64,
    session: String,
    store: String,
    frames: Vec<String>,
    closes_write: bool,
) -> (SessionEnd, SessionSilence, String) {
    let address = match listener.local_addr() {
        Err(_) => {
            panic!("the listener of the gate tests named no address to connect to");
        }
        Ok(held) => held,
    };
    let client = match TcpStream::connect(address) {
        Err(_) => {
            panic!("the gate-test peer could not be connected at [{address}]");
        }
        Ok(held) => held,
    };
    let mut reader = match client.try_clone() {
        Err(_) => {
            panic!("the gate-test peer has no read side");
        }
        Ok(held) => held,
    };
    let mut writer = client;
    for frame in frames {
        match writer.write_all(frame.as_bytes()) {
            Err(_) => {}
            Ok(_) => {}
        }
    }
    match writer.flush() {
        Err(_) => {}
        Ok(_) => {}
    }
    if closes_write {
        match writer.shutdown(std::net::Shutdown::Write) {
            Err(_) => {}
            Ok(_) => {}
        }
    }
    match listener.accept() {
        Err(_) => {
            panic!("the listener of the gate tests accepted nothing");
        }
        Ok(pair) => {
            let mut nowhere = interpret::wired_nowhere();
            let served =
                serve_one_connection(pair.0, window_seconds, &session, &store, &mut nowhere);
            // The daemon ANSWERED and then closed the connection: whatever it
            // wrote is read to the end, deadline bounded in case a refusal ever
            // failed to close the socket.
            match reader.set_read_timeout(Some(Duration::from_secs(5))) {
                Err(_) => {}
                Ok(_) => {}
            }
            let mut answer = String::new();
            match reader.read_to_string(&mut answer) {
                Err(_) => {}
                Ok(_) => {}
            }
            return (served.0, served.1, answer);
        }
    }
}

/// The ONE answer a refused connection gets: exactly one line, and that line is
/// the `error` event of [`HANDSHAKE_REQUIRED`] with NO `cmd` — nothing was ever
/// named, because nothing ran.
#[cfg(test)]
fn assert_one_refusal(answer: &String) {
    let (lines, tail) = proto::codec::split_lines(answer);
    if lines.len() != 1 || tail.len() > 0 {
        println!(
            "a refused connection was answered [{}] as {} line(s) plus a tail [{}]",
            answer,
            lines.len().to_string(),
            tail
        );
        assert!(false);
    }
    let decoded = match proto::codec::decode_line(&lines[0]) {
        Err(_) => {
            panic!(
                "the refusal of a gated connection is not a line this build can decode: [{}]",
                lines[0]
            );
        }
        Ok(held) => held,
    };
    match decoded {
        proto::codec::Message::Outbound(proto::event::Event::Error(cmd, reason, text)) => {
            if cmd.is_some() {
                println!(
                    "the refusal of a connection that ran NOTHING names a command: [{:?}]",
                    cmd
                );
                assert!(false);
            }
            let code = proto::event::reason_name(&reason);
            if code != HANDSHAKE_REQUIRED.to_string() {
                println!(
                    "the refusal code is [{code}], not [{handshake}]",
                    handshake = HANDSHAKE_REQUIRED.to_string()
                );
                assert!(false);
            }
            if text != HANDSHAKE_REQUIRED_TEXT.to_string() {
                println!("the refusal text is [{text}], other than the pinned text of the gate");
                assert!(false);
            }
        }
        _ => {
            println!(
                "a refused connection was answered something other than the refusal error: [{answer}]"
            );
            assert!(false);
        }
    }
}

#[test]
fn a_first_frame_that_is_not_a_version_handshake_is_refused_and_closed() {
    // GitHub issue #1, THE DAEMON'S OWN GATE: a connection whose FIRST line is a
    // command of the table is refused BEFORE one line of it is run. The scripted
    // seam sends `cancel` first — a verb that changes nothing and yet must NOT be
    // run — and the answer is exactly ONE `error` event of `handshake-required`,
    // then the connection closes.
    let port = free_port(58101);
    match TcpListener::bind(("127.0.0.1", port.try_into().unwrap_or(0))) {
        Err(_) => {
            println!(
                "the listener of the gate tests could not be bound at [{at}]",
                at = port.to_string()
            );
            assert!(false);
        }
        Ok(listener) => {
            let frames = [inbound_frame(proto::command::Command::Cancel)].to_vec();
            let served = served_over_gate(
                &listener,
                5,
                "core-6f2c".to_string(),
                TEST_STORE.to_string(),
                frames,
                true,
            );
            match served.0 {
                SessionEnd::HandshakeRefused => {}
                _ => {
                    println!(
                        "a connection whose first frame is not the handshake ended as {end:?}",
                        end = served.0
                    );
                    assert!(false);
                }
            }
            // A refusal READ a command line, so it leaves the daemon's ONE shared
            // window the way any command line read leaves it: RESTARTED from that
            // line, never the whole session length — and the accept loop's match
            // keeps the daemon standing for the next interface (the refusal is
            // NEITHER of the doc's two exits).
            match served.1 {
                SessionSilence::Restarted(_) => {}
                _ => {
                    println!(
                        "a refused connection reported the silence of a session that read NOTHING AT ALL: {left:?}",
                        left = served.1
                    );
                    assert!(false);
                }
            }
            assert_one_refusal(&served.2);
        }
    }
}

#[test]
fn an_unparseable_first_frame_is_refused() {
    // Not even a line of the table. The gate reads with `proto`'s codec and
    // NOTHING else, so a line the codec refuses is refused — and it is NOT
    // answered with `unknown-command`, which would be an answer to a COMMAND, and
    // an un-handshaked connection never got one.
    let port = free_port(58211);
    match TcpListener::bind(("127.0.0.1", port.try_into().unwrap_or(0))) {
        Err(_) => {
            println!(
                "the listener of the gate tests could not be bound at [{at}]",
                at = port.to_string()
            );
            assert!(false);
        }
        Ok(listener) => {
            let frames = ["this is not a frame of the table\n".to_string()].to_vec();
            let served = served_over_gate(
                &listener,
                5,
                "core-6f2c".to_string(),
                TEST_STORE.to_string(),
                frames,
                true,
            );
            match served.0 {
                SessionEnd::HandshakeRefused => {}
                _ => {
                    println!(
                        "a connection whose first frame cannot be decoded ended as {end:?}",
                        end = served.0
                    );
                    assert!(false);
                }
            }
            assert_one_refusal(&served.2);
        }
    }
}

#[test]
fn a_version_first_frame_with_a_malformed_nonce_is_refused() {
    // A `version` line whose nonce is NOT the 16 lowercase hex characters of
    // `core-protocol.md`. The UPPERCASE spelling is the honest near miss, so this
    // pins the gate to `proto::handshake::is_wellformed_nonce` and not to a
    // length check: the SAME frame with the nonce in lowercase is answered by the
    // test below.
    let port = free_port(58311);
    match TcpListener::bind(("127.0.0.1", port.try_into().unwrap_or(0))) {
        Err(_) => {
            println!(
                "the listener of the gate tests could not be bound at [{at}]",
                at = port.to_string()
            );
            assert!(false);
        }
        Ok(listener) => {
            let frames = [version_request_frame("6F2C1A48E0B7D9C3")].to_vec();
            let served = served_over_gate(
                &listener,
                5,
                "core-6f2c".to_string(),
                TEST_STORE.to_string(),
                frames,
                true,
            );
            match served.0 {
                SessionEnd::HandshakeRefused => {}
                _ => {
                    println!(
                        "a `version` first frame with a malformed nonce ended as {end:?}",
                        end = served.0
                    );
                    assert!(false);
                }
            }
            assert_one_refusal(&served.2);
        }
    }
}

#[test]
fn a_version_first_frame_is_answered_with_hello_normally() {
    // The OTHER half of the gate: the handshake line is handed to the interpreter
    // UNCHANGED, so the `version` request of the FIRST line is still answered with
    // the `hello` line of the same session — the echo of the interface-side
    // checker is untouched — and the rest of the session runs exactly as it did,
    // the `shutdown` that follows it included. The gate reads first, so NOTHING
    // of the session is lost: the whole text of what it read goes back.
    let port = free_port(58411);
    let nonce = "6f2c1a48e0b7d9c3".to_string();
    match TcpListener::bind(("127.0.0.1", port.try_into().unwrap_or(0))) {
        Err(_) => {
            println!(
                "the listener of the gate tests could not be bound at [{at}]",
                at = port.to_string()
            );
            assert!(false);
        }
        Ok(listener) => {
            let frames = [
                version_request_frame(&nonce.to_string()),
                inbound_frame(proto::command::Command::Shutdown),
            ]
            .to_vec();
            let served = served_over_gate(
                &listener,
                5,
                "core-6f2c".to_string(),
                TEST_STORE.to_string(),
                frames,
                true,
            );
            match served.0 {
                SessionEnd::ShutDown => {}
                _ => {
                    println!(
                        "a handshaked connection that went on to `shutdown` ended as {end:?}",
                        end = served.0
                    );
                    assert!(false);
                }
            }
            let (lines, tail) = proto::codec::split_lines(&served.2);
            if lines.len() != 1 || tail.len() > 0 {
                println!(
                    "a handshaked connection was answered [{}] as {} line(s) plus a tail [{}]",
                    served.2,
                    lines.len().to_string(),
                    tail
                );
                assert!(false);
            }
            match proto::codec::decode_line(&lines[0]) {
                Err(_) => {
                    println!(
                        "the answer to the handshake [{line}] does not decode",
                        line = lines[0]
                    );
                    assert!(false);
                }
                Ok(message) => match message {
                    proto::codec::Message::Outbound(proto::event::Event::Hello(
                        echoed,
                        session_text,
                        version,
                        store_text,
                    )) => {
                        if store_text != Some(TEST_STORE.to_string()) {
                            println!(
                                "the `hello` line reports store identity [{:?}], not this daemon's token [{}] — decision I5 orders the daemon to carry its own token into every handshake answer",
                                store_text, TEST_STORE
                            );
                            assert!(false);
                        }
                        if echoed != nonce {
                            println!(
                                "the `hello` line echoes [{echoed}], not the nonce this connection announced [{asked}]",
                                asked = nonce
                            );
                            assert!(false);
                        }
                        if session_text != "core-6f2c".to_string() {
                            println!(
                                "the `hello` line names the session [{session_text}], not the session of this connection"
                            );
                            assert!(false);
                        }
                        if version != PROTOCOL_VERSION {
                            println!(
                                "the `hello` line claims version {claimed}, not the version this build speaks",
                                claimed = version
                            );
                            assert!(false);
                        }
                    }
                    _ => {
                        println!(
                            "the first answer of a handshaked connection is not the `hello` line: [{line}]",
                            line = lines[0]
                        );
                        assert!(false);
                    }
                },
            }
        }
    }
}
