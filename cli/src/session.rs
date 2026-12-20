//! The session client of the interfaces — plan item 6.1b, the I/O half of
//! `doc/architecture/architecture.md`, "Interface start-up (connect or
//! spawn)": an interface connects to the daemon or starts it, handshakes,
//! sends ONE command, renders the events, and leaves.
//!
//! [`Client`] wraps the client-side transport of
//! [`core::technical::transport`] — [`transport::connect_or_spawn`] already
//! implements the discovery rule (a readable `state/core.lock` means CONNECT and
//! HANDSHAKE, no lock means SPAWN and connect, an unreadable lock is a typed
//! refusal that starts nothing) and the handshake itself, so this module adds
//! NOTHING about sessions, nonces or framing. What it adds is the ONE thing the
//! interface owns:
//!
//! * exactly ONE command per [`Client::run`] call, and the block until the
//!   terminal event (`core-protocol.md`, "Events": one command, exactly one
//!   terminal event per command) — planning decision D18;
//! * the terminal event as the typed [`Outcome`] planning decision D3 reads for
//!   its exit code (`result`/`cancelled` are done, an `error` event or a lost
//!   connection is the failure);
//! * the human-readable join of the [`transport::SessionFailure`]s that made a
//!   session impossible, each naming the CONFIGURED address it tried
//!   (`architecture.md`, "Interface start-up (connect or spawn)":
//!   "reported as an error naming the configured address").
//!
//! Two rules this module cannot break, and the reviewer should look for them:
//!
//! * it NEVER removes or rewrites `state/core.lock` (D9): the only lock-touching
//!   call it makes is inside `connect_or_spawn`, which reads the lock and, for
//!   as long as an interface runs, leaves it alone; an interface that ends never
//!   shuts the daemon down — the idle timeout of
//!   `architecture.md` ("Daemon transport and discovery") does;
//! * it never hangs at the end of a session: [`TextRead::Done`] (the peer
//!   closed its side) and `Unreadable` (the read failed) both end the loop, the
//!   first of them with [`Outcome::Lost`] because no terminal event arrived.
//!
//! The event LINES this module hands to the caller's closure are rendered by
//! [`crate::render::render_event`] (D4: the TUI and the GUI share that renderer).
//! The ONE thing printed here is the seeding warning of [`Client::open`] (T13):
//! a default configuration that cannot be written is named on stderr once and
//! the open continues; nothing else in this module prints.

use core::protocol::interpret::TextInput;
use core::protocol::interpret::TextRead;
use core::protocol::writer::EventSink;
use core::technical::fs_atomic;
use core::technical::model_registry;
use core::technical::transport;
use core::technical::transport_cfg;
use proto::codec::Message;
use proto::codec::decode_line;
use proto::codec::encode_frame;
use proto::command::Command;
use proto::event::Event;

/// The connection of one session, ready for its first command.
///
/// The pair is socket-ready and ALREADY handshaked: `connect_or_spawn` answered
/// the `version` request and checked the `hello` before it handed the pair out
/// (`core-protocol.md`, "Handshake"), so the first line this client writes is a command
/// and never a handshake.
pub struct Client {
    /// The session pair `connect_or_spawn` handed out, and the ONLY thing that
    /// touches the socket.
    connection: transport::Connection,
}

/// How the ONE command of [`Client::run`] ended (D3).
#[derive(Debug, Eq, PartialEq)]
pub enum Outcome {
    /// The terminal event was a `result` or a `cancelled`: exit code 0.
    Done(Event),
    /// The terminal event was an `error`: exit code 1.
    Error(Event),
    /// The command was `shutdown`, which `core-protocol.md` ("Shutdown") answers
    /// with NOTHING: "the daemon does not answer the `shutdown` command; the
    /// closed stream is the signal". There IS no terminal event to hand the
    /// caller, which is why this variant carries none — and the session is not
    /// lost: the daemon left, `state/core.lock` with it. Exit code 0, which is
    /// what the plan's own acceptance test pins for a CLI `shutdown`.
    Ended,
    /// No terminal event ever arrived, and the command was not a `shutdown`
    /// whose end-of-stream is the answer — the connection ended, broke, or sent
    /// a line the protocol cannot read; exit code 1. The text says what
    /// happened.
    Lost(String),
}

impl Client {
    /// Find or start the daemon of `data_dir` and open one session with it (D2:
    /// `core_executable` is what to spawn when no daemon runs; the caller's
    /// `args::parse_invocation` already resolved its default).
    ///
    /// T13 (plan 2026-12-15, amendment C8) adds the STORE-SEEDING step to this
    /// single choke point every interface passes through: a data directory that
    /// holds NO `phin.toml` gets the default configuration of
    /// [`default_config_text`] seeded BEFORE the first value of the
    /// configuration is read below — the daemon this open spawns reads its
    /// configuration at start, so the seed must already be on disk when the
    /// spawn happens, exactly as the `categories.csv` seed the core applies
    /// before it serves a command. An EXISTING `phin.toml` is never rewritten.
    /// A seed that cannot be written warns on stderr and is CONTINUED on: an
    /// unwritable store still opens, and the classifier keeps the documented
    /// `absent ⇒ off` semantics there.
    ///
    /// The values are the ones `architecture.md` fixes for a daemon an
    /// interface starts ("Interface start-up (connect or spawn)"; the idle
    /// timeout is the daemon rule of "Daemon transport and discovery"):
    /// the idle timeout of the SPAWNED daemon is the configuration's
    /// (`transport_cfg::idle_timeout_or_default`, the documented 15 minutes
    /// when the key is absent), and the handshake and spawn waits are
    /// transport's own constants.
    ///
    /// `Err` is the human-readable text of every reason transport gave: each of
    /// them already names the configured address, and the join says so one
    /// after the other. Nothing here removes a lock file, so a failed open
    /// leaves a running daemon exactly as it was (D9).
    pub fn open(data_dir: &std::path::Path, core_executable: &str) -> Result<Client, String> {
        return Client::open_with_spawner(
            data_dir,
            core_executable,
            &mut transport::SpawnByArgv {},
        );
    }

    /// [`Client::open`] with the daemon spawner as DATA: the production open
    /// hands [`transport::SpawnByArgv`], a test hands a spawner that RECORDS the
    /// state of the data directory AT THE MOMENT of the spawn — which is how
    /// T13 pins the ORDERING (the seed already on disk when the daemon this
    /// open spawns is started, in the store that spawn names in its own argv).
    /// The seeding, the reads and the refusal texts are the SAME code either
    /// way.
    ///
    /// PRIVATE to this module, which is NARROWER than `pub(crate)`: the seam
    /// exists for the tests of this module and widens nothing for a caller —
    /// `connect_or_spawn` itself is untouched, signature and behavior alike.
    fn open_with_spawner(
        data_dir: &std::path::Path,
        core_executable: &str,
        spawner: &mut dyn transport::Spawner,
    ) -> Result<Client, String> {
        // T13, amendment C8: the seed goes FIRST, before ANY reading of the
        // configuration below (`idle_timeout_or_default` here, then
        // `connect_or_spawn`' own endpoint and idle reads, then the start-up
        // read of the SPAWNED daemon): the ordering of the seed in front of
        // every one of them is the whole point of the position.
        match ensure_default_config(data_dir) {
            Err(reason) => {
                // A store that cannot be written keeps its warning AND its
                // open: the ONE stderr line of the brief, and the flow goes on
                // with today's `absent ⇒ off` semantics (D17) there.
                eprintln!(
                    "phin: the default configuration of the data directory could not be seeded: {reason}"
                );
            }
            Ok(_) => {}
        }
        let (idle_seconds, _config_issues) = transport_cfg::idle_timeout_or_default(data_dir);
        // The configuration complaints are NOT swallowed here: `connect_or_spawn`
        // reads the very same file and answers its own
        // `SessionFailure::ConfigRejected`, which the join below shows the user.
        let held = transport::connect_or_spawn(
            core_executable.to_string(),
            data_dir,
            idle_seconds,
            transport::HANDSHAKE_TIMEOUT_SECONDS,
            transport::DEFAULT_SPAWN_WAIT_SECONDS,
            spawner,
        );
        match held.0 {
            None => {
                return Err(failures_text(held.1));
            }
            Some(connection) => {
                return Ok(Client {
                    connection: connection,
                });
            }
        }
    }

    /// Send the ONE command and block until the session's terminal event
    /// (D18): every event on the way is handed to `on_event`, in the order the
    /// daemon wrote it.
    ///
    /// The command is OWNED, because the frames of `proto` are: `proto`'s
    /// `Command`/`Event`/`Message` carry no `Clone`, so a reference cannot
    /// become a frame and the interface that parsed the command line keeps
    /// nothing back. An undecodable line is [`Outcome::Lost`]: the protocol
    /// says nothing can be trusted after a line it cannot read (no rule of
    /// `core-protocol.md` reaches the client's side of such a line).
    pub fn run(&mut self, command: Command, on_event: &mut dyn FnMut(&Event)) -> Outcome {
        // Which command it was stays KNOWN before it becomes a frame, because
        // the end of the stream means something DIFFERENT for `shutdown` (see
        // [`Outcome::Ended`]).
        let shutdown_asked = match &command {
            Command::Shutdown => true,
            _other => false,
        };
        let frame = match encode_frame(&Message::Inbound(command)) {
            Err(reason) => {
                return Outcome::Lost(format!(
                    "the command could not be written: {}",
                    proto::codec::error_text(&reason)
                ));
            }
            Ok(held) => held,
        };
        self.connection.sink.write_line(frame);
        if self.connection.sink.broken {
            return Outcome::Lost("the command could not be written to the connection".to_string());
        }
        loop {
            let read = self.connection.text.read_text();
            match read {
                TextRead::Text(chunk) => {
                    // `StreamText` hands out exactly one line per read, the
                    // `\n` included; splitting on `\n` keeps this correct even
                    // for the half line a closed stream flushes without one.
                    for line in chunk.split('\n') {
                        if line.len() == 0 {
                            continue;
                        }
                        let decoded = match decode_line(line) {
                            Err(reason) => {
                                return Outcome::Lost(format!(
                                    "the daemon sent a line the protocol cannot read: {}",
                                    proto::codec::error_text(&reason)
                                ));
                            }
                            Ok(held) => held,
                        };
                        let event = match decoded {
                            Message::Outbound(held) => held,
                            Message::Inbound(other) => {
                                return Outcome::Lost(format!(
                                    "the daemon sent a command rather than an event: {other:?}"
                                ));
                            }
                        };
                        on_event(&event);
                        match event {
                            // D3: `result` and `cancelled` are DONE, an `error`
                            // event is the failure. `hello` is a handshake the
                            // interface already made, and every other event is
                            // progress: the loop keeps going.
                            Event::Result(_, _) | Event::Cancelled(_) => {
                                return Outcome::Done(event);
                            }
                            Event::Error(_, _, _) => {
                                return Outcome::Error(event);
                            }
                            _other => {}
                        }
                    }
                }
                TextRead::Done => {
                    // The peer closed its side WITHOUT a terminal event. For
                    // every other command the daemon answers ONE terminal
                    // event and only then closes, so reaching the end of the
                    // stream without one is a broken session — never a success.
                    // For `shutdown` the closed stream IS the answer
                    // (`core-protocol.md`, "Shutdown").
                    if shutdown_asked {
                        return Outcome::Ended;
                    }
                    return Outcome::Lost(
                        "the connection ended without answering the command".to_string(),
                    );
                }
                TextRead::Unreadable(reason) => {
                    return Outcome::Lost(reason);
                }
            }
        }
    }
}

/// Seed `<data dir>/` + [`transport_cfg::CONFIG_FILE_NAME`] with the default
/// configuration of [`default_config_text`] when — and ONLY when — the file is
/// ABSENT (T13, amendment C8): `Ok(true)` means the file was just created,
/// `Ok(false)` means it EXISTS and was touched by NOTHING — no overwrite, no
/// touch, and a present-but-broken file keeps today's read-and-warn path. The
/// shape of the return value is the shape
/// `analyse_categories::ensure_categories_csv` established for the same kind of
/// seed (D28), including the atomic write through
/// [`fs_atomic::write_atomic`] that CREATES a missing data directory and leaves
/// no partial file.
fn ensure_default_config(data_dir: &std::path::Path) -> std::io::Result<bool> {
    let path = data_dir.join(transport_cfg::CONFIG_FILE_NAME);
    if path.exists() {
        return Ok(false);
    }
    match fs_atomic::write_atomic(&path, &default_config_text()) {
        Err(reason) => {
            return Err(std::io::Error::other(format!("{reason:?}")));
        }
        Ok(_) => {
            return Ok(true);
        }
    }
}

/// The default configuration T13 seeds: ONLY KNOWN keys of `data-files.md`
/// ("Configuration (TOML)"), so the strict readers of `transport_cfg` take the
/// file as written and the classifier comes out ON with the registry's own
/// default id ([`model_registry::DEFAULT_MODEL_ID`], reused rather than
/// duplicated) and the documented default gate
/// ([`transport_cfg::DEFAULT_THRESHOLD`]). A store that had no configuration at
/// all therefore stops being dead: the classifier is configured, and the
/// `absent ⇒ off` reading of D17 is now reached only through a file that names
/// no model, or through a seed that failed.
///
/// The comments state what each key does and where the download happens, so a
/// first-time user reads about the one-time download BEFORE the first analysis
/// asks for it.
fn default_config_text() -> String {
    return format!(
        "# phin configuration of this data directory — your file, edit it freely.\n\
         #\n\
         # The interface wrote these defaults because the store had no `phin.toml`.\n\
         # Every key of `doc/architecture/data-files.md` (\"Configuration (TOML)\") may\n\
         # be added here; a key this file does not name keeps its documented default.\n\
         \n\
         [classifier]\n\
         # The decision model that classifies a transaction when neither an override\n\
         # nor any rule matched. The value must name an entry of the built-in,\n\
         # hash-pinned model registry; any other value turns the classifier off and\n\
         # classification stays rules and overrides only.\n\
         # The weights are NOT downloaded at start-up: the FIRST analysis that uses\n\
         # the classifier performs the one download and reports its progress then.\n\
         model = \"{model}\"\n\
         # How close the best score of the model must be to accept its category, a\n\
         # float in (0, 1].\n\
         threshold = {threshold}\n",
        model = model_registry::DEFAULT_MODEL_ID,
        threshold = transport_cfg::DEFAULT_THRESHOLD,
    );
}

/// The exit code of one outcome (D3): 0 for a terminal `result` or `cancelled`
/// and for the closed-stream end of a `shutdown`, 1 for an `error` event or a
/// lost connection. The usage error that maps to 2 is a bad command line,
/// which never reaches an outcome.
pub fn exit_code(outcome: &Outcome) -> i32 {
    match outcome {
        Outcome::Done(_event) => {
            return 0;
        }
        Outcome::Ended => {
            return 0;
        }
        Outcome::Error(_event) => {
            return 1;
        }
        Outcome::Lost(_reason) => {
            return 1;
        }
    }
}

/// Every reason one session was impossible, in one text: each failure already
/// names the configured address and what went wrong, so they are joined as
/// given (D9: no removal, no rewrite, no second daemon).
fn failures_text(failures: Vec<transport::SessionFailure>) -> String {
    let mut parts = Vec::<String>::new();
    for failure in failures.iter() {
        parts.push(failure_text(failure));
    }
    if parts.len() == 0 {
        // `connect_or_spawn` hands out either a pair or at least one failure;
        // nothing here is to be guessed at when that invariant is broken.
        return "the session failed without a reason".to_string();
    }
    return parts.join("; ");
}

/// The text of ONE [`transport::SessionFailure`], carrying its own texts
/// verbatim: the address it names is the CONFIGURED address the user should
/// see (`architecture.md`, "Interface start-up (connect or spawn)").
fn failure_text(failure: &transport::SessionFailure) -> String {
    match failure {
        transport::SessionFailure::LockUnreadable(address, complaint) => {
            return format!(
                "the lock file of the data directory could not be read ({complaint}), so no handshake is possible and no second daemon is started: [{address}]"
            );
        }
        transport::SessionFailure::NotAtEndpoint(address, complaint) => {
            return format!(
                "the listener at [{address}] is not a phin daemon this build can handshake: {complaint}"
            );
        }
        transport::SessionFailure::ConfigRejected(issues) => {
            let mut texts = Vec::<String>::new();
            for issue in issues.iter() {
                texts.push(config_issue_text(issue));
            }
            return format!(
                "the configuration of the data directory was refused: {}",
                texts.join("; ")
            );
        }
        transport::SessionFailure::VersionSpoken(seen, spoken, address) => {
            return format!(
                "the listener at [{address}] speaks protocol version {seen}, this build speaks {spoken}"
            );
        }
        transport::SessionFailure::SpawnRefused(address, reason) => {
            return format!(
                "the core daemon could not be started ({reason}) for the address [{address}]"
            );
        }
        transport::SessionFailure::SpawnedUnreachable(address, reason) => {
            return format!(
                "the core daemon was started but never answered at [{address}]: {reason}"
            );
        }
        transport::SessionFailure::WrongStore(address, complaint) => {
            // Decision I5: the address holds a LIVE phin daemon — of another
            // store, or one reporting no store identity — so the refusal names
            // the address and the complaint (which carries BOTH tokens, or
            // says "reports no store identity") and promises what the user
            // must not get: no second daemon, no silent wrong-store session.
            return format!(
                "the listener at [{address}] is not a phin daemon of this store: {complaint}"
            );
        }
    }
}

/// The text of one [`transport_cfg::ConfigIssue`], word-for-word the rendering
/// the core itself gives the same complaint (`import_work.rs`,
/// `analysis_work.rs`, `main.rs`), so the interface never invents its own.
fn config_issue_text(issue: &transport_cfg::ConfigIssue) -> String {
    match issue {
        transport_cfg::ConfigIssue::NotReadable(text) => {
            return format!("the configuration file could not be read: {text}");
        }
        transport_cfg::ConfigIssue::NotTOML(text) => {
            return format!("the configuration file is not TOML: {text}");
        }
        transport_cfg::ConfigIssue::WrongType(text) => {
            return format!("the configuration was refused: {text}");
        }
        transport_cfg::ConfigIssue::PortOutOfRange(value) => {
            return format!("the configured port {value} cannot be bound");
        }
        transport_cfg::ConfigIssue::PluginsNotStrings(text) => {
            return format!("the configured plugin list is malformed: {text}");
        }
        transport_cfg::ConfigIssue::PluginNotFound(text) => {
            return format!("the configured plugin [{text}] cannot be found in the data directory");
        }
        transport_cfg::ConfigIssue::PluginNotExecutable(text) => {
            return format!("the configured plugin [{text}] is not executable");
        }
        transport_cfg::ConfigIssue::ThresholdOutOfRange(value) => {
            return format!(
                "the classifier threshold {value} is refused: expected a value greater than 0 and lower than 1"
            );
        }
    }
}

// ============================================================================
// Tests — T2-session
//
// The I/O of this module is pinned by the integration suite
// `cli/tests/cli_lifecycle.rs`, which runs the REAL client against a REAL
// daemon. What runs HERE is what needs no process: the exit-code table of D3,
// the text of a refused session, and the T13 store-seeding half of
// `Client::open` (a spawner seam records what the data directory looked like
// at the moment of the spawn, so no port is bound and no daemon is started).
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t2_exit_code_maps_the_terminal_event_to_d3() {
        // 0 for `result` and `cancelled`, 1 for an `error` event and for a lost
        // connection; the usage error that gives 2 never reaches this table.
        let payload = serde_json::Map::<String, serde_json::Value>::new();
        assert_eq!(
            exit_code(&Outcome::Done(Event::Result(
                "list-pending".to_string(),
                payload
            ))),
            0
        );
        assert_eq!(
            exit_code(&Outcome::Done(Event::Cancelled(Some("import".to_string())))),
            0
        );
        assert_eq!(exit_code(&Outcome::Ended), 0);
        assert_eq!(
            exit_code(&Outcome::Error(Event::Error(
                Some("analyze".to_string()),
                proto::event::ErrorReason::Io,
                "no".to_string()
            ))),
            1
        );
        assert_eq!(exit_code(&Outcome::Lost("gone".to_string())), 1);
    }

    #[test]
    fn t2_failure_texts_name_the_configured_address_verbatim() {
        // Every branch names the address it tried, because that is what the
        // user can act on (D2's `--core-executable` and `--core-executable=`
        // mistake shows up here, not in a stack trace).
        for failure in [
            transport::SessionFailure::LockUnreadable(
                "127.0.0.1:1".to_string(),
                "permission denied".to_string(),
            ),
            transport::SessionFailure::NotAtEndpoint(
                "127.0.0.1:1".to_string(),
                "no line".to_string(),
            ),
            transport::SessionFailure::ConfigRejected(
                [transport_cfg::ConfigIssue::NotTOML("x".to_string())].to_vec(),
            ),
            transport::SessionFailure::VersionSpoken(2, 1, "127.0.0.1:1".to_string()),
            transport::SessionFailure::SpawnRefused(
                "127.0.0.1:1".to_string(),
                "the daemon child could not be started".to_string(),
            ),
            transport::SessionFailure::SpawnedUnreachable(
                "127.0.0.1:1".to_string(),
                "nothing listened there".to_string(),
            ),
            transport::SessionFailure::WrongStore(
                "127.0.0.1:1".to_string(),
                "the live daemon reports store identity [aaaa], while this data directory's store identity is [bbbb]; it serves a different store, and no second daemon is started for a taken address".to_string(),
            ),
            transport::SessionFailure::WrongStore(
                "127.0.0.1:1".to_string(),
                "the live daemon reports no store identity, while this data directory's store identity is [bbbb]; no second daemon is started for a taken address".to_string(),
            ),
        ] {
            let text = failure_text(&failure);
            let names_address = match &failure {
                transport::SessionFailure::ConfigRejected(_issues) => false,
                _other => true,
            };
            if names_address {
                assert!(
                    text.contains("127.0.0.1:1"),
                    "the failure text names the configured address: {text}"
                );
            } else {
                // The endpoint itself was refused: there is NO address to name,
                // and the complaint about the key that produced it is what the
                // user can act on.
                assert!(
                    text.contains("not TOML"),
                    "the config complaint is carried: {text}"
                );
            }
            assert!(exit_code(&Outcome::Lost(text.to_string())) == 1);
        }
        // The WRONG-STORE family of decision I5: the text names the address
        // AND carries both tokens (or the "reports no store identity"
        // wording) out of the complaint, and states the one thing the flow
        // will NOT do — start a second daemon at the taken address.
        let wrong = failure_text(&transport::SessionFailure::WrongStore(
            "127.0.0.1:1".to_string(),
            "the live daemon reports store identity [aaaa], while this data directory's store identity is [bbbb]; it serves a different store, and no second daemon is started for a taken address".to_string(),
        ));
        assert!(wrong.contains("127.0.0.1:1"), "address named: {wrong}");
        assert!(
            wrong.contains("[aaaa]") && wrong.contains("[bbbb]"),
            "both tokens carried: {wrong}"
        );
        assert!(
            wrong.contains("no second daemon is started"),
            "the no-spawn promise stated: {wrong}"
        );
        let no_identity = failure_text(&transport::SessionFailure::WrongStore(
            "127.0.0.1:1".to_string(),
            "the live daemon reports no store identity, while this data directory's store identity is [bbbb]; no second daemon is started for a taken address".to_string(),
        ));
        assert!(
            no_identity.contains("reports no store identity"),
            "the missing-token wording carried: {no_identity}"
        );
        // A list of them is joined, and an empty list is reported honestly.
        let joined = failures_text(
            [
                transport::SessionFailure::SpawnRefused("a".to_string(), "r".to_string()),
                transport::SessionFailure::SpawnRefused("b".to_string(), "r".to_string()),
            ]
            .to_vec(),
        );
        assert!(
            joined.contains("; "),
            "two failures are shown one after the other: {joined}"
        );
        assert_eq!(
            failures_text(Vec::<transport::SessionFailure>::new()),
            "the session failed without a reason"
        );
    }

    #[test]
    fn t2_wrong_type_refusal_text_is_pinned_in_full() {
        // The rendering of one `transport_cfg::ConfigIssue::WrongType` is the
        // sentence below PLUS the complaint the variant carries, so the whole
        // text is pinned here. `WrongType` carries a refused RANGE, refused
        // CONTENT inside a TEXT key and the NAME of a SECTION as well as a wrong
        // JSON type, so the sentence may name nothing but the refusal itself — a
        // sentence about a type lies about three of the four. The `range` and
        // `content` texts are verbatim out of the producers of `transport_cfg`;
        // the bare `root` text is NOT: no producer emits a bare file name, and
        // it is kept exactly to pin the renderer over a name with nothing around
        // it (the variant accepts any string). Mutating this renderer's sentence
        // fails this test.
        let range = "core.idle_timeout must be a POSITIVE number of seconds, saw -5".to_string();
        let content = "core.address has an empty host".to_string();
        let root = "phin.toml".to_string();
        assert_eq!(
            config_issue_text(&transport_cfg::ConfigIssue::WrongType(range)),
            "the configuration was refused: core.idle_timeout must be a POSITIVE number of seconds, saw -5"
        );
        assert_eq!(
            config_issue_text(&transport_cfg::ConfigIssue::WrongType(content)),
            "the configuration was refused: core.address has an empty host"
        );
        assert_eq!(
            config_issue_text(&transport_cfg::ConfigIssue::WrongType(root)),
            "the configuration was refused: phin.toml"
        );
    }

    #[test]
    fn t2_not_readable_refusal_text_is_pinned_in_full() {
        // The sentence below is what the client prints for one
        // `transport_cfg::ConfigIssue::NotReadable`, the SAME rendering the core
        // gives (`main.rs`, `import_work.rs`, `analysis_work.rs`), so the whole
        // text is pinned here. `NotReadable` carries the OS's OWN message for a
        // configuration file that EXISTS but cannot be READ (that variant's doc);
        // the text below is the SHAPE of that message, not a literal any producer
        // contains. Mutating this renderer's `NotReadable` sentence fails this
        // test.
        assert_eq!(
            config_issue_text(&transport_cfg::ConfigIssue::NotReadable(
                "Is a directory (os error 21)".to_string()
            )),
            "the configuration file could not be read: Is a directory (os error 21)"
        );
    }

    #[test]
    fn t2_not_toml_refusal_text_is_pinned_in_full() {
        // One `transport_cfg::ConfigIssue::NotTOML` carries `basic_toml`'s OWN
        // message, which names its line and column in the PARSER'S OWN, 1-based
        // wording and carries NO second location (that variant's doc: the
        // producers append nothing). The text below is VERBATIM out of the
        // producer for a `phin.toml` reading `bareword`; the PRODUCER's own text
        // is pinned in `transport_cfg::the_not_toml_text_carries_the_parser_message_alone`,
        // and what THIS test pins is the renderer's sentence: mutating it fails.
        assert_eq!(
            config_issue_text(&transport_cfg::ConfigIssue::NotTOML(
                "expected an equals, found a newline at line 1 column 9".to_string()
            )),
            "the configuration file is not TOML: expected an equals, found a newline at line 1 column 9"
        );
    }

    #[test]
    fn t2_port_out_of_range_refusal_text_is_pinned_in_full() {
        // `transport_cfg::ConfigIssue::PortOutOfRange` carries THE PORT ITSELF
        // (an `i64`, not a complaint text) and exists exactly because this
        // rendering must not be bypassed by a `WrongType` mapping. BOTH refused
        // edges of the range rule (`int_of`: below ZERO, above 65_535) are
        // pinned, since the value is the whole payload and the sentence must
        // show it. Mutating this renderer's port sentence fails this test.
        assert_eq!(
            config_issue_text(&transport_cfg::ConfigIssue::PortOutOfRange(70_000)),
            "the configured port 70000 cannot be bound"
        );
        assert_eq!(
            config_issue_text(&transport_cfg::ConfigIssue::PortOutOfRange(-1)),
            "the configured port -1 cannot be bound"
        );
    }

    #[test]
    fn t2_plugins_not_strings_refusal_text_is_pinned_in_full() {
        // One `transport_cfg::ConfigIssue::PluginsNotStrings` names WHICH plugin
        // key is at fault and WHICH shape rule it broke — BOTH plugin keys of
        // `data-files.md` ("Configuration (TOML)") and BOTH shape refusals (not
        // an ARRAY at all, an ENTRY that is not a STRING) ride in this one
        // variant, and the carried texts below are verbatim out of the producers
        // of `transport_cfg`. Mutating this renderer's plugin-list sentence fails
        // this test.
        assert_eq!(
            config_issue_text(&transport_cfg::ConfigIssue::PluginsNotStrings(
                "plugins is not an array of executable path strings".to_string()
            )),
            "the configured plugin list is malformed: plugins is not an array of executable path strings"
        );
        assert_eq!(
            config_issue_text(&transport_cfg::ConfigIssue::PluginsNotStrings(
                "analysis_plugins entry 0 is not a string".to_string()
            )),
            "the configured plugin list is malformed: analysis_plugins entry 0 is not a string"
        );
    }

    #[test]
    fn t2_plugin_not_found_refusal_text_is_pinned_in_full() {
        // One `transport_cfg::ConfigIssue::PluginNotFound` carries the CONFIGured
        // path exactly as `data-files.md` spelled it (`plugin_program_issue`: the
        // resolved path cannot be METADATA'd, or exists but is not a FILE). The
        // sentence puts that path in BRACKETS, so the brackets are part of the
        // user-facing text and are pinned with it. Mutating this renderer's
        // missing-plugin sentence fails this test.
        assert_eq!(
            config_issue_text(&transport_cfg::ConfigIssue::PluginNotFound(
                "./importers/bank-x".to_string()
            )),
            "the configured plugin [./importers/bank-x] cannot be found in the data directory"
        );
    }

    #[test]
    fn t2_plugin_not_executable_refusal_text_is_pinned_in_full() {
        // One `transport_cfg::ConfigIssue::PluginNotExecutable` carries the
        // CONFIGURED path of a file that EXISTS but whose mode carries no bit of
        // `0o111` (upstream issue #2, planning decision 29). Distinct from
        // `PluginNotFound` above: the file is THERE, it cannot be RUN, and the
        // sentence says so. Mutating this renderer's unrunnable-plugin sentence
        // fails this test.
        assert_eq!(
            config_issue_text(&transport_cfg::ConfigIssue::PluginNotExecutable(
                "./importers/unrunnable".to_string()
            )),
            "the configured plugin [./importers/unrunnable] is not executable"
        );
    }

    // ========================================================================
    // T13 (plan 2026-12-15, amendment C8) — the DEFAULT `phin.toml` seed
    //
    // What is pinned here is the seeding half of `Client::open`: a store with
    // NO configuration gets the default file, a store WITH one keeps exactly
    // its own bytes, the seed lands BEFORE the spawn flow reads the
    // configuration, and a seed that cannot be written warns and is continued
    // on. No test here binds a port or spawns a daemon: the spawner of the
    // `open_with_spawner` seam RECORDS the state of the data directory at the
    // moment of the spawn and then REFUSES the start, so the open ends in the
    // spawn-refusal text of transport with no socket and no child process
    // involved (the same reasoning that keeps the documented default port of
    // planning decision 7 unbound by any test).
    // ========================================================================

    /// The MODULE-PRIVATE scratch parent of this suite (the pattern of
    /// `cli/tests/cli_lifecycle.rs`, `core/src/technical/fs_atomic.rs` and
    /// `core/src/technical/transport_cfg.rs`): no test's cleanup can reach
    /// another module's scratch tree, and the hygiene gate (`find . -maxdepth
    /// 1 -name 'test-scratch*'`) sees only this prefix.
    const SCRATCH_PARENT: &str = "test-scratch-cli-session";

    /// The scratch root of THIS test process: the process-id segment below the
    /// parent keeps two concurrent `cargo test` runs of this workspace apart
    /// (GitHub issue #11).
    fn scratch_root() -> std::path::PathBuf {
        return std::path::PathBuf::from(SCRATCH_PARENT).join(format!("p{}", std::process::id()));
    }

    /// How many times [`create_scratch_dir`] tries to build its directory, and
    /// how many milliseconds it waits between two attempts: the bounded retry
    /// shape a sibling test's empty-check-then-remove can be survived (GitHub
    /// issue #11, cycle-2 review).
    const SCRATCH_CREATE_ATTEMPTS: u64 = 5;

    /// Milliseconds [`create_scratch_dir`] waits before it retries.
    const SCRATCH_CREATE_SLEEP_MS: u64 = 20;

    /// Sweep this module's scratch PARENT down to the `p<pid>` segments of
    /// processes that are GONE: the residue of a crashed run reclaims itself
    /// instead of breaking the hygiene gate forever. Nothing else is removed,
    /// and a segment whose `/proc/<pid>` entry still exists is left alone.
    fn sweep_dead_scratch_segments() {
        match std::fs::metadata("/proc") {
            Err(_reason) => {
                return;
            }
            Ok(_) => {}
        }
        let siblings: Vec<std::path::PathBuf> =
            match std::fs::read_dir(std::path::PathBuf::from(SCRATCH_PARENT)) {
                Err(_reason) => {
                    return;
                }
                Ok(entries) => {
                    let mut paths = Vec::<std::path::PathBuf>::new();
                    for entry in entries {
                        match entry {
                            Err(_reason) => {}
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
                Err(_reason) => {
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
                Err(_reason) => {}
            }
            match std::fs::remove_dir_all(&path) {
                Err(_reason) => {}
                Ok(_) => {}
            }
        }
    }

    /// Create `dir` WITH every missing segment above it, verify the leaf after
    /// every attempt, retry BOUNDED, and fail loud if it never appears.
    fn create_scratch_dir(dir: &std::path::Path) {
        sweep_dead_scratch_segments();
        let mut tries: u64 = 0;
        while tries < SCRATCH_CREATE_ATTEMPTS {
            match std::fs::create_dir_all(dir) {
                Err(_reason) => {}
                Ok(_) => {}
            }
            if dir.is_dir() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(SCRATCH_CREATE_SLEEP_MS));
            tries += 1;
        }
        panic!(
            "cannot create the scratch directory of a session test after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
            dir.display()
        );
    }

    /// A scratch data directory below this process's root, removed first if a
    /// failed run left it behind, and ABSOLUTE because the values of a store
    /// path are what the interfaces hand around.
    fn scratch(name: &str) -> std::path::PathBuf {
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
    /// parent once the last test of this suite is done (best effort).
    fn cleanup(dir: &std::path::Path) {
        match std::fs::remove_dir_all(dir) {
            Err(_reason) => {}
            Ok(_) => {}
        }
        match std::fs::remove_dir(scratch_root()) {
            Err(_reason) => {}
            Ok(_) => {}
        }
        match std::fs::remove_dir(std::path::PathBuf::from(SCRATCH_PARENT)) {
            Err(_reason) => {}
            Ok(_) => {}
        }
    }

    /// Write `content` into `path`, failing loud: test setup only.
    fn scratch_write(path: &std::path::PathBuf, content: &str) {
        match std::fs::write(path, content.as_bytes()) {
            Err(reason) => {
                panic!("cannot write {path:?}: {reason}");
            }
            Ok(_) => {}
        }
    }

    /// The bytes of `path`, or [`None`] when it cannot be read.
    fn scratch_bytes(path: &std::path::PathBuf) -> Option<String> {
        match std::fs::read_to_string(path) {
            Err(_reason) => {
                return None;
            }
            Ok(text) => {
                return Some(text);
            }
        }
    }

    /// The spawner of these tests: it RECORDS whether the configuration file
    /// already existed at the moment the daemon child would have been started
    /// (the ordering pin), counts how often it was asked, and then REFUSES the
    /// start so the open ends in the spawn-refusal text without a process.
    struct RecordingSpawner {
        /// The data directory whose configuration is looked at.
        dir: std::path::PathBuf,
        /// How often the spawn was asked.
        calls: usize,
        /// Whether `dir` held a configuration at the moment of the spawn.
        config_at_spawn: bool,
        /// The argv the daemon child WOULD have been started with.
        args_at_spawn: Vec<String>,
        /// The WHOLE configuration text `dir` held at the moment of the spawn
        /// ([`None`] when it could not be read): what the daemon child of this
        /// very open would have read at its own start-up.
        config_text_at_spawn: Option<String>,
    }

    impl RecordingSpawner {
        fn new(dir: &std::path::Path) -> RecordingSpawner {
            return RecordingSpawner {
                dir: dir.to_path_buf(),
                calls: 0,
                config_at_spawn: false,
                args_at_spawn: Vec::<String>::new(),
                config_text_at_spawn: None::<String>,
            };
        }
    }

    impl transport::Spawner for RecordingSpawner {
        fn start(&mut self, _executable: String, args: Vec<String>) -> bool {
            self.calls += 1;
            self.args_at_spawn = args.clone();
            let path = self.dir.join(transport_cfg::CONFIG_FILE_NAME).to_path_buf();
            self.config_at_spawn = path.exists();
            self.config_text_at_spawn = match std::fs::read_to_string(&path) {
                Err(_reason) => None,
                Ok(text) => Some(text),
            };
            return false;
        }
    }

    /// Run an open whose daemon spawn is only RECORDED, never made: the answer
    /// is the refusal text the open gave (every test of this block ends in it,
    /// because the recorded spawner always refuses).
    fn open_recorded(dir: &std::path::Path) -> (String, RecordingSpawner) {
        let mut spawner = RecordingSpawner::new(dir);
        let opened = Client::open_with_spawner(dir, "phin-core", &mut spawner);
        match opened {
            Err(reason) => {
                return (reason, spawner);
            }
            Ok(_client) => {
                panic!("the recorded spawner refused, so no session can be open");
            }
        }
    }

    /// The whole seeded file, pinned BYTES: what an interface seeds into a
    /// store that has no configuration is exactly this text — the header
    /// comment, then ONLY the two `[classifier]` keys of `data-files.md`
    /// ("Configuration (TOML)"), the registry's default id and the documented
    /// default gate. Mutating the seeded text fails this test (and the parse
    /// tests below fail if a key is ever renamed or an UNKNOWN key added).
    const SEEDED_FILE: &str = r#"# phin configuration of this data directory — your file, edit it freely.
#
# The interface wrote these defaults because the store had no `phin.toml`.
# Every key of `doc/architecture/data-files.md` ("Configuration (TOML)") may
# be added here; a key this file does not name keeps its documented default.

[classifier]
# The decision model that classifies a transaction when neither an override
# nor any rule matched. The value must name an entry of the built-in,
# hash-pinned model registry; any other value turns the classifier off and
# classification stays rules and overrides only.
# The weights are NOT downloaded at start-up: the FIRST analysis that uses
# the classifier performs the one download and reports its progress then.
model = "sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2"
# How close the best score of the model must be to accept its category, a
# float in (0, 1].
threshold = 0.4
"#;

    #[test]
    fn t13_open_seeds_the_default_config_when_the_store_has_none() {
        let dir = scratch("seed_absent_store");
        let (reason, spawner) = open_recorded(&dir);
        // The recorded refusal is transport's own spawn refusal, which is what
        // an open with no daemon and a refusing spawner must give.
        assert!(
            reason.contains("the core daemon could not be started"),
            "the open ended in the recorded spawn refusal: {reason}"
        );
        assert_eq!(spawner.calls, 1, "the spawn path was asked exactly once");
        // The daemon child of this very open reads the seeded text: the file was
        // already on disk AND readable as the spawn was asked.
        assert_eq!(
            spawner.config_at_spawn, true,
            "the configuration existed at the spawn moment"
        );
        assert_eq!(
            spawner.config_text_at_spawn,
            Some(SEEDED_FILE.to_string()),
            "the spawn reads the seeded default configuration"
        );
        let seeded = match scratch_bytes(&dir.join(transport_cfg::CONFIG_FILE_NAME)) {
            None => {
                panic!("the store has no configuration file after the open");
            }
            Some(text) => text,
        };
        assert_eq!(seeded, SEEDED_FILE, "the seeded file is the pinned text");
        // No backup sibling and no temporary sibling: the seed is ONE atomic
        // rename, and a file that never existed has nothing to keep.
        assert!(
            scratch_bytes(&dir.join("phin.toml.bak")).is_none(),
            "no .bak is written for a file that never existed"
        );
        assert!(
            scratch_bytes(&dir.join("phin.toml.phiptmp")).is_none(),
            "no temporary sibling survives the seed"
        );
        cleanup(&dir);
    }

    #[test]
    fn t13_the_seed_is_on_disk_before_the_daemon_is_spawned() {
        // The ORDERING pin of the brief: at the moment the very SAME open
        // started its daemon child, the configuration was ALREADY there — and
        // the child that would have been started is the one that READS it: its
        // argv names THIS store directory (`--data-dir=`, the daemon child's
        // own parameter flags of `transport.rs`), so the daemon's start-up read
        // of the configuration sees the seeded file.
        let dir = scratch("seed_before_spawn");
        let (_reason, spawner) = open_recorded(&dir);
        assert!(
            spawner.config_at_spawn,
            "the configuration was on disk at the moment of the spawn"
        );
        let data_dir_arg = format!(
            "{flag}{dir}",
            flag = transport::DATA_DIR_FLAG,
            dir = dir.display()
        );
        assert!(
            spawner.args_at_spawn.contains(&data_dir_arg),
            "the daemon child of THIS spawn reads THIS store: {:?}",
            spawner.args_at_spawn
        );
        cleanup(&dir);
    }

    #[test]
    fn t13_an_existing_config_is_never_rewritten_nor_touched() {
        let dir = scratch("seed_existing_store");
        let path = dir.join(transport_cfg::CONFIG_FILE_NAME);
        let marker = "# my own configuration — the interface leaves it alone\n".to_string();
        scratch_write(&path, &marker);
        let (reason, spawner) = open_recorded(&dir);
        assert!(
            reason.contains("the core daemon could not be started"),
            "the open went on to the spawn path: {reason}"
        );
        // What the daemon child of THIS open would have read at its start-up is
        // the MARKER text, not the seeded default: the existing file was not
        // rewritten, and it was already the file on disk at the spawn moment.
        assert_eq!(
            spawner.config_text_at_spawn,
            Some(marker.to_string()),
            "the spawn reads the store's own configuration"
        );
        // PRESENT is PRESENT: the marker text survives byte for byte, and no
        // `.bak`/`.phiptmp` sibling proves the file was ever written at all.
        assert_eq!(
            scratch_bytes(&path),
            Some(marker),
            "the existing file keeps its own bytes"
        );
        assert!(
            scratch_bytes(&dir.join("phin.toml.bak")).is_none(),
            "the existing file was not written, so no backup exists"
        );
        assert!(
            scratch_bytes(&dir.join("phin.toml.phiptmp")).is_none(),
            "the existing file was not written, so no temporary exists"
        );
        cleanup(&dir);
    }

    #[test]
    fn t13_open_creates_a_missing_store_directory_and_seeds_it() {
        // The store directory DOES NOT EXIST: `fs_atomic::write_atomic` creates
        // it, so a first interface into a wrong `--data-dir=` still gets its
        // configuration instead of nothing at all.
        let dir = scratch_root().join("seed_missing_dir");
        create_scratch_dir(&scratch_root());
        match std::fs::remove_dir_all(&dir) {
            Err(_reason) => {}
            Ok(_) => {}
        }
        assert!(!dir.is_dir(), "the store directory does not exist yet");
        let (reason, _spawner) = open_recorded(&dir);
        assert!(
            reason.contains("the core daemon could not be started"),
            "the open of the created store reached the spawn path: {reason}"
        );
        assert!(dir.is_dir(), "the open created the store directory");
        assert_eq!(
            scratch_bytes(&dir.join(transport_cfg::CONFIG_FILE_NAME)),
            Some(SEEDED_FILE.to_string()),
            "the created directory holds the seeded default configuration"
        );
        cleanup(&dir);
    }

    #[test]
    fn t13_the_seeded_file_parses_and_resolves_the_classifier_on() {
        let dir = scratch("seed_parses");
        match ensure_default_config(&dir) {
            Err(reason) => {
                panic!("the seed of the scratch store failed: {reason}");
            }
            Ok(false) => {
                panic!("the scratch store had a configuration to begin with");
            }
            Ok(true) => {}
        }
        // The seeded keys are the KNOWN ones and NOTHING else: the root holds
        // exactly one table, `classifier`, and that table exactly the two keys
        // of `data-files.md` ("Configuration (TOML)"). This is the strict
        // grammar's "known keys only" rule of the brief.
        let text = match std::fs::read_to_string(dir.join(transport_cfg::CONFIG_FILE_NAME)) {
            Err(reason) => {
                panic!("cannot read the seeded configuration: {reason}");
            }
            Ok(held) => held,
        };
        let root: Vec<&str> = text
            .lines()
            .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
            .collect();
        assert_eq!(
            root,
            [
                "[classifier]",
                "model = \"sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2\"",
                "threshold = 0.4"
            ]
            .to_vec(),
            "the seeded file spells exactly the default keys"
        );
        // The core's OWN reader takes the file as ON: the registry's default id
        // and the documented default gate, with NO complaint at all.
        let (classifier, issues) = transport_cfg::classifier_or_default(&dir);
        assert_eq!(issues, Vec::<transport_cfg::ConfigIssue>::new());
        assert_eq!(
            classifier.model,
            Some(model_registry::DEFAULT_MODEL_ID.to_string())
        );
        assert_eq!(classifier.threshold, transport_cfg::DEFAULT_THRESHOLD);
        // The endpoint and the idle window — the keys the SEEDED file does not
        // name — stay the documented defaults with no complaint either, so the
        // seed never breaks the transport reads of the same file.
        let (endpoint, endpoint_issues) = transport_cfg::endpoint_from_config(&dir);
        assert_eq!(endpoint_issues, Vec::<transport_cfg::ConfigIssue>::new());
        match endpoint {
            None => {
                panic!("the seeded file names no endpoint, so the default stands");
            }
            Some(held) => {
                assert_eq!(held.host, transport_cfg::DEFAULT_ADDRESS);
                assert_eq!(held.port, transport_cfg::DEFAULT_PORT);
            }
        }
        let (idle_seconds, idle_issues) = transport_cfg::idle_timeout_or_default(&dir);
        assert_eq!(idle_issues, Vec::<transport_cfg::ConfigIssue>::new());
        assert_eq!(idle_seconds, 900);
        cleanup(&dir);
    }

    #[test]
    fn t13_the_seed_helper_creates_absent_and_respects_present() {
        let dir = scratch("seed_helper_once");
        match ensure_default_config(&dir) {
            Err(reason) => {
                panic!("the first seeding failed: {reason}");
            }
            Ok(false) => {
                panic!("the first seeding reported an already present file");
            }
            Ok(true) => {}
        }
        // The SECOND call writes NOTHING: the file is there, and a broken file
        // is respected just the same (the read path of `transport_cfg` warns
        // about it as today).
        match ensure_default_config(&dir) {
            Err(reason) => {
                panic!("the second seeding failed: {reason}");
            }
            Ok(true) => {
                panic!("the second seeding wrote over the seeded file");
            }
            Ok(false) => {}
        }
        let path = dir.join(transport_cfg::CONFIG_FILE_NAME);
        scratch_write(&path, "this is not TOML at all [[[");
        match ensure_default_config(&dir) {
            Err(reason) => {
                panic!("the seeding of a present file failed: {reason}");
            }
            Ok(true) => {
                panic!("the seeding rewrote the unparseable file");
            }
            Ok(false) => {}
        }
        assert_eq!(
            scratch_bytes(&path),
            Some("this is not TOML at all [[[".to_string()),
            "the unparseable file is left exactly as it was"
        );
        cleanup(&dir);
    }

    #[test]
    fn t13_an_unseedable_store_warns_and_the_open_continues() {
        // A store directory that CANNOT hold the file: the data directory is a
        // regular FILE here, so `write_atomic` refuses at the directory step.
        // (No chmod: a chmod-shaped test would run as no-op for a root run.)
        let blocked = scratch_root().join("seed-blocked-store");
        // The parent chain first: this test never creates the store directory
        // itself, it only ever creates the regular FILE that stands in it.
        create_scratch_dir(&scratch_root());
        match std::fs::remove_file(&blocked) {
            Err(_reason) => {}
            Ok(_) => {}
        }
        scratch_write(&blocked, "not a directory\n");
        let (reason, spawner) = open_recorded(&blocked);
        // The seed failed — and the open did NOT stop: transport answered with
        // its OWN complaint about the same unreadable path, which is the
        // reading the seed failure left behind (`absent ⇒ off`, D17).
        assert_eq!(spawner.calls, 0, "no daemon is asked for a refused path");
        assert!(
            reason.contains("the configuration of the data directory was refused"),
            "the open went on to transport despite the seed failure: {reason}"
        );
        match std::fs::remove_file(&blocked) {
            Err(_reason) => {}
            Ok(_) => {}
        }
        cleanup(&blocked);
    }
}
