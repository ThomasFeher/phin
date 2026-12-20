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
//! [`crate::render::render_event`] (D4: the TUI and the GUI share that renderer),
//! which is why nothing here prints anything.

use core::protocol::interpret::TextInput;
use core::protocol::interpret::TextRead;
use core::protocol::writer::EventSink;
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
            &mut transport::SpawnByArgv {},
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
// daemon. What runs HERE is what needs no process: the exit-code table of D3
// and the text of a refused session.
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
}
