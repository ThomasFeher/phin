//! The core daemon of plan item 3.4: the command interpreter of the core protocol,
//! run on a pipe.
//!
//! What the interface process sends to stdin is read as the abstract command
//! stream of `core/src/protocol/interpret.rs` (plan item 3.4), which keeps the
//! JSON-Lines framing of `proto`, checks every line against the command table, and
//! writes the event lines `doc/architecture/core-protocol.md` ("Events") defines to
//! the sink of `core/src/protocol/writer.rs` (plan item 3.3) — here, stdout, flushed
//! after every line, which is what lets the interface watch `progress` and `log`
//! WHILE a command runs. Which verbs do any work at all is the injected
//! [`interpret::Work`] seam: the chain of decision D5 —
//! `core::protocol::refine_work::RefineWork` (plan item 6.2, `set-category`)
//! over `core::protocol::annotation_work::AnnotationWork` (plan item 6.3,
//! `list-pending` and `confirm-annotation`) over
//! [`core::protocol::analysis_work::AnalysisWork`] (plan item 4.8, `analyze`
//! and `report`), which hands `import` to
//! [`core::protocol::import_work::ImportWork`] — delegates EVERY other verb of
//! the table to [`interpret::WiredNowhere`] unchanged, so those commands still
//! answer the `error` event of the documented code naming the plan item that
//! wires them.
//!
//! THIS binary does exactly two pieces of I/O, and only because writing the
//! events to stdout and reading the commands from stdin is what the row of plan
//! item 3.4 asks of it: it reads stdin and writes stdout. No socket, no listening
//! port, no `state/core.lock`, no handshake, no idle timeout — the transport of
//! plan item 3.6 (`core/src/technical/transport.rs`) hands the same
//! [`interpret::TextInput`] and the same sink to the same
//! [`interpret::run`] loop for the connection it opens, and plan item 3.5 owns the
//! `version`/`hello` handshake and the nonce of the lock file.
//!
//! A session ends, and BOTH halves of that I/O report their own failure instead
//! of pretending the session ended cleanly: a read of stdin that fails arrives as
//! [`interpret::TextRead::Unreadable`] and stops the loop with
//! [`interpret::Stop::StreamBroken`], and a write of stdout that fails is latched
//! inside the sink. [`exit_code`] turns that pair into the process status — and
//! because the decision is a pure function of those two values, the table is
//! unit-tested here without starting the process, as is the sink, which is
//! generic over the stream it writes to. EOF, a half line left at EOF and
//! `shutdown` exit 0; an input-side read failure or a failed write of stdout
//! exit 1. The exit code is the ONLY place a broken stream is reported, because
//! the stream it is failing to write is the only channel it could be told in.

use core::protocol::analysis_work::AnalysisWork;
use core::protocol::annotation_work::AnnotationWork;
use core::protocol::interpret;
use core::protocol::refine_work;
use core::protocol::writer::EventSink;
use core::technical::analyse_categories;
use core::technical::model_registry;
use core::technical::transport;
use core::technical::transport_cfg;
use std::io::Write;

/// stdin as the abstract command stream the interpreter reads.
struct StdinText {
    /// Whether the end of stdin was already reached, or a read of it already
    /// failed; after either, there is no more text to hand out, and the difference
    /// between "ended" and "failed" was reported once, when it happened: the
    /// end of the stream is [`interpret::TextRead::Done`] and a FAILED read is
    /// [`interpret::TextRead::Unreadable`], so an I/O error on this stream is
    /// never mistaken for a clean end of input (see [`exit_code`] for what the
    /// difference is worth at the exit).
    pub ended: bool,
}

impl interpret::TextInput for StdinText {
    /// Hand out one line of stdin as one chunk of text.
    ///
    /// A line of stdin is the chunk, not the "line" of the protocol: the framing
    /// of `proto` decides where a protocol line ends, and a read that returns
    /// text WITHOUT a trailing `\n` is what the end of the input looks like, which
    /// is how a partial line stays pending instead of being decoded ("Unknown
    /// input" of `doc/architecture/core-protocol.md`).
    fn read_text(&mut self) -> interpret::TextRead {
        if self.ended {
            return interpret::TextRead::Done;
        }
        let mut line = String::new();
        match std::io::stdin().read_line(&mut line) {
            Err(reason) => {
                self.ended = true;
                return interpret::TextRead::Unreadable(format!("{reason}"));
            }
            Ok(read) => {
                if read == 0 {
                    self.ended = true;
                    return interpret::TextRead::Done;
                }
                return interpret::TextRead::Text(line.to_string());
            }
        }
    }
}

/// stdout as the event sink of plan 3.3's writer — generic over the stream the
/// frames go to, which is what makes the latch contract observable in a unit
/// test without starting the process: the daemon's sink is
/// `LatchLines<std::io::Stdout>`, the sink of the test of the latch at the end
/// of this file is `LatchLines<Refusing>`. Plan item 3.6's transport hands its
/// own sink to the same [`interpret::run`] loop, and the same obligation applies
/// to it.
struct LatchLines<W: Write> {
    /// Where the frames go: `std::io::stdout()` for the daemon, the refusing
    /// target `Refusing` of the test of the latch.
    pub out: W,

    /// Set by the FIRST write of this sink that failed, and kept: the doc of
    /// `core/src/protocol/writer.rs` puts that obligation on the sink of plan 3.4,
    /// because plan 3.3's writer has already counted the frame and marks the
    /// command terminal WITHOUT observing the sink, so it cannot know that the
    /// interface never saw the line.
    pub broken: bool,
}

impl<W: Write> EventSink for LatchLines<W> {
    /// Write one frame to the stream and flush it.
    ///
    /// `proto`'s [`proto::codec::encode_frame`] already wrote the frame as one
    /// `\n`-terminated line, so the frame goes out as it is and the flush per
    /// line is what makes the stream readable WHILE a command runs. The frame is
    /// written THROUGH the [`std::io::Write`] handle rather than by the standard
    /// `print` macro, BECAUSE THAT macro RAISES when the write ITSELF fails: an
    /// EPIPE would then surface inside it instead of at the flush, and the latch
    /// below assumes a failure shows up where this method can see it. So a
    /// failure of EITHER the write or the flush latches the sink, and from
    /// there every later line of the session is DROPPED, because a line written
    /// under a line the interface never received would be read out of order, and
    /// plan 3.3's writer would not stop it.
    fn write_line(&mut self, line: String) {
        if self.broken {
            // Dropped on purpose: this is the line after the stream broke, and
            // plan 3.3's writer will not stop it (see the field above).
        } else {
            match self.out.write_all(line.as_bytes()) {
                Err(_) => {
                    self.broken = true;
                }
                Ok(_) => match self.out.flush() {
                    Err(_) => {
                        self.broken = true;
                    }
                    Ok(_) => {}
                },
            }
        }
    }
}

/// The status the daemon exits with, decided from the two typed facts about the
/// session that just ended: `stop` is why [`interpret::run`] stopped reading the
/// input, `sink_broken` whether the sink ever failed to write a frame.
///
/// The table is exactly the two clean ends and the two failures. `shutdown` and
/// both ends of the input are CLEAN: `shutdown` because the doc's draft says the
/// daemon answers it with no event and the CLOSED stream is the signal (plan
/// items 3.5/3.6 add the lock file and the idle timeout around that), and a
/// half line left at the end of the input because "Unknown input" forbids
/// resynchronizing on it and nothing can ever complete it. A failure is NOT
/// clean: [`interpret::Stop::StreamBroken`] means a line of the input could not be
/// read — which is what `StdinText` reports for a failing read of stdin — and
/// `sink_broken` means a line of the OUTPUT could not be written. Stdout is the
/// only thing this daemon may write, so both are told with the exit code and
/// not with another line of the stream they are failing to write. Extracted as a
/// function of two values precisely so that the table is a unit test rather than
/// a process that has to be started; [`main`] passes it the values it observed.
fn exit_code(stop: interpret::Stop, sink_broken: bool) -> i32 {
    match stop {
        interpret::Stop::EndOfInput => {}
        interpret::Stop::HalfLineAtEnd(_) => {}
        interpret::Stop::ShutdownRequested => {}
        interpret::Stop::StreamBroken(_) => {
            return 1;
        }
    }
    if sink_broken {
        return 1;
    }
    return 0;
}

/// The process's own argv as DATA, [`argv[0]`] FIRST (it is the executable
/// PATH a caller of `transport::connect_or_spawn` needs as the spawn seam's
/// executable — `std::process::self_exe_path` does NOT exist in this toolchain
/// (E0425, a toolchain fact of this row), so the caller's own `argv[0]` IS the
/// executable path; plan item 6.1's CLI is what wires that call, and the
/// integration tests of 3.6 pass `CARGO_BIN_EXE_phin-core` instead).
///
/// The pipe session of plan items 3.4/3.5 reads NONE of this: `--serve`
/// SELECTS the daemon branch below and the default branch is byte-identical to
/// what item 3.5 left, so its 158 lib + 4 bin tests are UNCHANGED.
fn argv() -> Vec<String> {
    let mut collected = Vec::<String>::new();
    for held in std::env::args() {
        collected.push(held.to_string());
    }
    return collected;
}

/// The text of one [`transport_cfg::ConfigIssue`] (it carries its complaint as TYPED
/// data WITHOUT a `Display`, like [`core::technical::fs_atomic::WriteError`] in the
/// transport module): rendered here because THIS is where a user sees it.
fn config_refusal_text(issue: &transport_cfg::ConfigIssue) -> String {
    match issue {
        transport_cfg::ConfigIssue::NotReadable(text) => {
            return format!(
                "the configuration file could not be read: {text}",
                text = text
            );
        }
        transport_cfg::ConfigIssue::NotTOML(text) => {
            return format!("the configuration file is not TOML: {text}", text = text);
        }
        transport_cfg::ConfigIssue::WrongType(text) => {
            return format!("the configuration was refused: {text}", text = text);
        }
        transport_cfg::ConfigIssue::PortOutOfRange(value) => {
            return format!("the configured port {value} cannot be bound", value = value);
        }
        transport_cfg::ConfigIssue::PluginsNotStrings(text) => {
            return format!(
                "the configured plugin list is malformed: {text}",
                text = text
            );
        }
        transport_cfg::ConfigIssue::PluginNotFound(text) => {
            return format!(
                "the configured plugin [{text}] cannot be found in the data directory",
                text = text
            );
        }
        transport_cfg::ConfigIssue::PluginNotExecutable(text) => {
            return format!(
                "the configured plugin [{text}] is not executable",
                text = text
            );
        }
        transport_cfg::ConfigIssue::ThresholdOutOfRange(value) => {
            return format!(
                "the classifier threshold {value} is refused: expected a value greater than 0 and lower than 1",
                value = value
            );
        }
    }
}

/// One line of DAEMON diagnostics on stderr. The event stream itself stays
/// free of non-protocol output (decision 20): a daemon STARTUP or LOCK failure
/// is not an event — the doc gives the daemon no event for it — and
/// `transport` carries every reason as typed data, which this is the one
/// place allowed to render ("A daemon error is reported on stderr by
/// `main.rs`", the transport module doc). A FAILURE OF THE DIAGNOSTIC ITSELF
/// IS NOT REPORTED: stderr is the channel being complained about.
fn report_stderr(text: String) {
    match std::io::stderr().write_all(text.as_bytes()) {
        Err(_) => {}
        Ok(_) => match std::io::stderr().flush() {
            Err(_) => {}
            Ok(_) => {}
        },
    }
}

/// What removing the lock file on a daemon exit is worth to the USER:
/// [`transport_cfg::Removal`]'s typed outcome; only a FAILURE needs a line, and
/// the line is the "removed on exit" promise of `data-files.md`
/// ("`state/`") breaking,
/// WHICH is why the exit below is then NOT clean either.
fn report_removal(removal: transport_cfg::Removal) -> bool {
    match removal {
        transport_cfg::Removal::Removed => {
            return true;
        }
        transport_cfg::Removal::WasAbsent => {
            return true;
        }
        transport_cfg::Removal::Failed(kind, text) => {
            report_stderr(format!(
                "the lock file of the exiting daemon could not be removed ({why}): {seen}",
                why = kind.to_string(),
                seen = text
            ));
            return false;
        }
    }
}

/// The daemon branch of `--serve`: bind the CONFIGURED address (flags first,
/// then the configuration of `core-protocol.md` ("Transport", the address
/// row) —
/// [`transport::daemon_settings`] IS that precedence), write `state/core.lock`
/// ([`transport::daemon_start`]), serve through [`transport::serve_daemon`]
/// until the idle timeout or `shutdown`, and REMOVE the lock on EVERY exit
/// path. Status: 0 for the two documented clean exits, 1 for a refused
/// start-up (an occupied address is NAMED by the CONFIGURED ADDRESS,
/// `architecture.md` ("Interface start-up (connect or spawn)")), a broken
/// listener, or a lock that stays behind.
fn daemon_status(args: Vec<String>) -> i32 {
    match transport::daemon_settings(args) {
        (None, issues) => {
            for held in issues {
                match held {
                    transport::DaemonFlagIssue::NotANumber(flag, seen) => {
                        report_stderr(format!(
                            "the daemon flag {name} needs an integer, saw [{value}]",
                            name = flag,
                            value = seen
                        ));
                    }
                    transport::DaemonFlagIssue::PortOutOfRange(value) => {
                        report_stderr(format!("the daemon port {value} cannot be bound"));
                    }
                    transport::DaemonFlagIssue::IdleTooSmall(value) => {
                        report_stderr(format!(
                            "the daemon idle timeout {value} must be a POSITIVE number of seconds"
                        ));
                    }
                    transport::DaemonFlagIssue::ConfigRejected(rejected) => {
                        for bad in rejected {
                            report_stderr(config_refusal_text(&bad));
                        }
                    }
                }
            }
            return 1;
        }
        (Some(settings), _) => {
            let endpoint = transport_cfg::Endpoint {
                host: settings.host,
                port: settings.port,
            };
            match transport::daemon_start(&endpoint, &settings.data_dir) {
                transport::DaemonStart::AddressTaken(address, message) => {
                    report_stderr(format!(
                        "nothing listens at the configured address [{at}] and this daemon could not bind it either: {why}",
                        at = address,
                        why = message
                    ));
                    return 1;
                }
                transport::DaemonStart::LockUnwritten(address, complaint) => {
                    report_stderr(format!(
                        "the daemon could not write its lock file for the configured address [{at}]: {why}",
                        at = address,
                        why = complaint
                    ));
                    return 1;
                }
                transport::DaemonStart::Ready(handle) => {
                    // Plan items 4.8, 5.8b and 6.2: `import`, `analyze`,
                    // `report` and `set-category` ARE wired here, and every
                    // other verb of the table keeps being refused by the
                    // untouched `interpret::wired_nowhere()` fallback
                    // `ImportWork` delegates to (decision 26). The data
                    // directory is the one this daemon was STARTED with
                    // (`--data-dir=` or the current directory, the precedence
                    // `transport::daemon_settings` already applied), which is
                    // where `transactions.csv`, `annotations.csv`,
                    // `overrides.csv`, `rules/90-learned.txt` and
                    // `state/markers.csv` of `data-files.md` are read and
                    // written and where the generated `report/` documents land.
                    // Decision D5: the outermost layer is the refine work of
                    // plan item 6.2; under it sits the annotation work of plan
                    // item 6.3, wrapping the analysis work exactly as the
                    // analysis work wraps the import work.
                    // D15/D28 (plan 2026-12-15, T2): a store that has NO
                    // `categories.csv` at all gets the pinned starter tree
                    // BEFORE any command is served; a present file (empty or
                    // not) is left exactly as it is. A seed that cannot be
                    // written is warned to stderr and CONTINUED on: the read
                    // path of `category_tree_at` then warns about the missing
                    // file as today, and the command flow never aborts.
                    match analyse_categories::ensure_categories_csv(&settings.data_dir) {
                        Err(reason) => {
                            report_stderr(format!("categories.csv could not be seeded: {reason}"));
                        }
                        Ok(_) => {}
                    }
                    // Issue #16 (D17/D18), plan item T3: the CLASSIFIER keys
                    // get the SAME start-up warning site the other
                    // configuration readers have — a malformed `[classifier]`
                    // section (or an unreadable, or non-TOML, file) comes back
                    // as the typed complaint list `classifier_or_default`
                    // pairs with its DEFAULTS, rendered to stderr HERE, and
                    // the daemon starts anyway: the resolver's default IS the
                    // rules-and-overrides-only mode every store had before the
                    // keys existed. T11 (amendment C7): the configured model
                    // is NOT fetched here — the start-up notice is the config
                    // lookup and the unknown-id warning ONLY; a cold `models/`
                    // cache must not put a ~458 MB download in front of the
                    // handshake. The fetch lives at the session's FIRST
                    // classifier use (`AnalysisWork::classifier_for`).
                    let (classifier, classifier_issues) =
                        transport_cfg::classifier_or_default(&settings.data_dir);
                    for held in classifier_issues {
                        report_stderr(config_refusal_text(&held));
                    }
                    classifier_model_notice(&classifier, &mut |text| {
                        report_stderr(text.to_string())
                    });
                    let mut refine_work = refine_work::RefineWork::new(
                        settings.data_dir.clone(),
                        AnnotationWork::new(
                            settings.data_dir.clone(),
                            AnalysisWork::new(settings.data_dir.clone()),
                        ),
                    );
                    // The store identity token of THIS daemon's data directory
                    // (decision I5): computed ONCE here — the same
                    // `transport_cfg::store_token` rule the interface applies
                    // to its own data directory — and carried into every
                    // handshake answer `serve_daemon` gives on this handle.
                    let store_identity = transport_cfg::store_token(&settings.data_dir);
                    let exit = transport::serve_daemon(
                        &handle.listener,
                        &settings.data_dir,
                        settings.idle_seconds,
                        &mut refine_work,
                        handle.session,
                        store_identity,
                    );
                    match exit {
                        // The two DOCUMENTED clean exits; a lock left BEHIND
                        // (`Removal::Failed`) breaks `data-files.md`
                        // ("`state/`", "removed on exit") and is NOT clean.
                        transport::DaemonExit::IdleExit(removal) => {
                            if !report_removal(removal) {
                                return 1;
                            }
                            return 0;
                        }
                        transport::DaemonExit::ShutdownExit(removal) => {
                            if !report_removal(removal) {
                                return 1;
                            }
                            return 0;
                        }
                        transport::DaemonExit::ListenerBroken(complaint, removal) => {
                            report_stderr(format!(
                                "the listener of the daemon broke: {why}",
                                why = complaint
                            ));
                            if !report_removal(removal) {
                                return 1;
                            }
                            return 1;
                        }
                    }
                }
            }
        }
    }
}

/// The data directory of the pipe session of [`main`], as DATA for the OUTERMOST
/// work the session hands the interpreter — [`refine_work::RefineWork::new`],
/// which wraps [`AnnotationWork::new`] (plan item 6.3) over
/// [`AnalysisWork::new`] for every verb but `set-category` (decision
/// D5): the `--data-dir=` flag when the caller handed one (the
/// very same flag `transport::daemon_settings` parses for the `--serve`
/// branch, `transport::DATA_DIR_FLAG`), otherwise the CURRENT DIRECTORY of
/// `data-files.md` ("Configuration (TOML)", the data directory key): "data
/// directory (default: current directory)". A current directory that cannot
/// be read is the plain `"."` the same default
/// means, never a panic and never a guess of a different directory.
fn pipe_data_dir(args: &Vec<String>) -> std::path::PathBuf {
    for held in args.iter() {
        match held.strip_prefix(transport::DATA_DIR_FLAG) {
            None => {}
            Some(given) => {
                if given.len() > 0 {
                    return std::path::PathBuf::from(given.to_string());
                }
            }
        }
    }
    match std::env::current_dir() {
        Err(_) => {
            return std::path::PathBuf::from(".");
        }
        Ok(held) => {
            return held;
        }
    }
}

/// Report the configured decision model at start-up — WITHOUT fetching it
/// (issue #16, D24/D29, T11/amendment C7: the ~458 MB download is NOT a
/// START-UP act; it happens at the session's FIRST classifier use, in
/// `AnalysisWork::classifier_for`, where its progress and complaint go to
/// the command's `log` events).
///
/// * `classifier.model` of [`None`] does NOTHING at all (D17: absent ⇒ off).
/// * An id the built-in registry does not list is a warning naming it,
///   never a fetch of something else (D24) — this is the ONE warning start-
///   up keeps, and the classifier's own first-use path refuses later.
/// * A KNOWN id does NOTHING: no fetch, no cache check, no network — the
///   daemon answers its handshake without ever touching the network.
///
/// Every text goes through `on_text` — [`report_stderr`] in production,
/// NEVER stdout: in pipe mode stdout is the protocol stream — so that the
/// two branches are unit-testable without a process and without a network.
fn classifier_model_notice(
    classifier: &transport_cfg::ClassifierConfig,
    on_text: &mut dyn FnMut(&str),
) {
    match &classifier.model {
        None => {
            return;
        }
        Some(id) => match model_registry::lookup(id) {
            None => {
                on_text(&format!(
                    "unknown classifier model id: {id} — classification stays off"
                ));
            }
            Some(_spec) => {
                // T11: NOTHING happens here for a known id — the fetch is the
                // FIRST CLASSIFIER USE's act, not the start-up's.
            }
        },
    }
}

/// Run the daemon: read the commands of one session from stdin, answer them on
/// stdout, and stop when the stream says to — UNLESS `--serve` is in the
/// argv, WHICH is the daemon mode of plan item 3.6 ([`daemon_status`]).
fn main() {
    let args = argv();
    let mut serve_mode = false;
    for held in args.to_vec() {
        if held == transport::DAEMON_FLAG {
            serve_mode = true;
        }
    }
    if serve_mode {
        std::process::exit(daemon_status(args));
    }
    let mut input = StdinText { ended: false };
    let mut sink: LatchLines<std::io::Stdout> = LatchLines {
        out: std::io::stdout(),
        broken: false,
    };
    // Plan items 4.8, 5.8b and 6.2 inject the refine work HERE too, and this
    // time the `--serve` branch above is not the only production call site:
    // this pipe session of plan item 3.4 is the other one. Every verb but
    // `import`, `analyze`, `report` and `set-category` is still refused by the
    // untouched `interpret::wired_nowhere()` fallback. Decision D5 applies here
    // identically: one new outermost layer, the rest of the chain untouched —
    // the annotation work of plan item 6.3 under the refine work here too.
    // D15/D28 (plan 2026-12-15, T2): the pipe session seeds the starter
    // `categories.csv` of a store that has none BEFORE serving a command,
    // exactly like the daemon branch; failure warns on stderr and the
    // session goes on, `category_tree_at` warning about the file as today.
    let pipe_dir = pipe_data_dir(&args);
    match analyse_categories::ensure_categories_csv(&pipe_dir) {
        Err(reason) => {
            report_stderr(format!("categories.csv could not be seeded: {reason}"));
        }
        Ok(_) => {}
    }
    // Issue #16 (D17/D18/D24), plan item T4 as amended by T11 (C7): the pipe
    // session reads the CLASSIFIER keys exactly like the daemon branch — the
    // keys warn on stderr (never stdout, the protocol stream) and CONTINUE,
    // and an unknown registry id warns and stays off. The configured model is
    // NOT fetched here (T11): the FIRST CLASSIFIER USE of the session fetches
    // it, and a download that cannot happen warns there and leaves the
    // session to rules and overrides.
    let (classifier, classifier_issues) = transport_cfg::classifier_or_default(&pipe_dir);
    for held in classifier_issues {
        report_stderr(config_refusal_text(&held));
    }
    classifier_model_notice(&classifier, &mut |text| report_stderr(text.to_string()));
    let mut refine_work = refine_work::RefineWork::new(
        pipe_dir.clone(),
        AnnotationWork::new(pipe_dir.clone(), AnalysisWork::new(pipe_dir.clone())),
    );
    let how = interpret::run(&mut input, &mut sink, &mut refine_work);
    std::process::exit(exit_code(how, sink.broken));
}

#[test]
fn core_daemon_compiles() {}

#[test]
fn a_broken_stream_exits_one_and_a_clean_end_exits_zero() {
    // The exit-code table of [`exit_code`], unit-tested WITHOUT starting the
    // process: the three clean ends of the loop, and the two failures that
    // must not read as one of them. That "a closed stream is the signal" of
    // `shutdown` stays clean while an I/O failure is not is what plan items
    // 3.5 and 3.6 build the handshake and the transport on.
    assert!(exit_code(interpret::Stop::EndOfInput, false) == 0);
    assert!(
        exit_code(
            interpret::Stop::HalfLineAtEnd("{\"v\":1,\"cmd\":\"sh".to_string()),
            false
        ) == 0
    );
    assert!(exit_code(interpret::Stop::ShutdownRequested, false) == 0);
    // Input side: a read of stdin that FAILED, not one that ended.
    assert!(
        exit_code(
            interpret::Stop::StreamBroken("stream read error".to_string()),
            false
        ) == 1
    );
    // Output side: the loop stopped for a reason of its own, and the sink latched.
    assert!(exit_code(interpret::Stop::EndOfInput, true) == 1);
    assert!(exit_code(interpret::Stop::StreamBroken("nope".to_string()), true) == 1);
}

/// A stream that refuses EVERY write, recording the length of each write it was
/// asked to take, so that the test of the latch below sees the behaviour of
/// [`LatchLines`] without a process: exactly one line reaches a broken stream,
/// and it is the first. `std::io::Write` hands the bytes of a write as a slice, which is why
/// THIS signature spells `&[u8]` where the rest of the core passes `Vec::<u8>`
/// and `String::as_bytes()`.
#[cfg(test)]
struct Refusing {
    /// The byte length of each write this stream was asked to take, in the order
    /// it was asked. A refused write is RECORDED too — that is the point — and
    /// the three lines of the test differ in length, so the recorded length says
    /// WHICH line got through.
    pub refused: Vec<usize>,
}

#[cfg(test)]
impl Write for Refusing {
    /// The one method [`std::io::Write`] requires: every write is recorded and
    /// refused, and [`std::io::Write::write_all`] — what the sink of
    /// [`LatchLines`] calls — takes the failure straight from it.
    fn write(&mut self, input: &[u8]) -> Result<usize, std::io::Error> {
        self.refused.push(input.len());
        return Err(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "the stream behind this sink is closed",
        ));
    }

    fn flush(&mut self) -> Result<(), std::io::Error> {
        return Ok(());
    }
}

#[test]
fn the_sink_latches_at_the_first_line_it_cannot_write() {
    // The obligation plan 3.3's doc puts on the sink of plan 3.4 (see the
    // `broken` field of [`LatchLines`]): a frame that failed to reach the
    // interface must stop every later frame of the same session, because
    // plan 3.3's writer has already counted that command as finished. Dropping
    // the latch therefore HAS to fail this test, which is what makes the
    // contract of the PRODUCTION sink observable.
    let mut sink: LatchLines<Refusing> = LatchLines {
        out: Refusing {
            refused: Vec::<usize>::new(),
        },
        broken: false,
    };
    sink.write_line("one\n".to_string());
    sink.write_line("twotwo\n".to_string());
    sink.write_line("threethreethree\n".to_string());
    // Asked once, and for the first line only (4 bytes = `"one\n"`).
    assert!(sink.out.refused.len() == 1);
    assert!(sink.out.refused[0] == 4);
    assert!(sink.broken);
}

/// A stream that ACCEPTS every write and REFUSES every flush, recording the
/// length of each write it accepted, in the order it accepted them. This is the
/// shape the real failure of the daemon has: stdout is a pipe the interface has
/// closed, the bytes of the line go into the buffer in front of the pipe
/// WITHOUT complaint, and the EPIPE arrives at the flush AFTER the line — which
/// is exactly the arm of [`LatchLines`] the `Refusing` stream above cannot
/// reach, because it fails at the write and the flush of that sink is never
/// called. What the test below asserts on the recorded lengths is that no
/// line AFTER the failed flush was ever handed out.
#[cfg(test)]
struct FlushRefusing {
    /// The byte length of each write this stream was asked to take and took, in
    /// the order it was asked. A line DROPPED by the latch of [`LatchLines`] is
    /// NOT recorded, so the recorded lengths say how far the session got.
    pub accepted: Vec<usize>,
}

#[cfg(test)]
impl Write for FlushRefusing {
    /// Every write is accepted and recorded; [`std::io::Write::write_all`] of the
    /// sink of [`LatchLines`] therefore reaches its flush call — as it does for
    /// a real buffered stdout — instead of failing at the write.
    fn write(&mut self, input: &[u8]) -> Result<usize, std::io::Error> {
        self.accepted.push(input.len());
        return Ok(input.len());
    }

    /// Every flush is refused, which is where the EPIPE of a closed pipe shows
    /// up once the line sits in the buffer.
    fn flush(&mut self) -> Result<(), std::io::Error> {
        return Err(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "the pipe behind this stream was closed while the line was buffered",
        ));
    }
}

#[test]
fn the_sink_latches_at_a_flush_that_fails_on_an_already_written_line() {
    // The other half of the obligation of the `broken` field of [`LatchLines`],
    // and the half the test of the latch above leaves unproven: a line whose
    // BYTES were accepted and whose FLUSH failed latches the sink too, so that
    // the doc of [`LatchLines`] holding that "a failure of EITHER the write or
    // the flush latches" is checked at both ends rather than at one. Dropping
    // the latch from the flush arm therefore HAS to fail this test.
    let mut sink: LatchLines<FlushRefusing> = LatchLines {
        out: FlushRefusing {
            accepted: Vec::<usize>::new(),
        },
        broken: false,
    };
    sink.write_line("one\n".to_string());
    sink.write_line("twotwo\n".to_string());
    sink.write_line("threethreethree\n".to_string());
    // The first line got through (4 bytes = `"one\n"`) and its flush failed; the
    // second and the third were dropped, so only ONE accepted write exists.
    assert!(sink.out.accepted.len() == 1);
    assert!(sink.out.accepted[0] == 4);
    assert!(sink.broken);
}

#[test]
fn a_configured_model_never_makes_the_start_up_fetch() {
    // T11 (amendment C7): with `classifier.model` set to a KNOWN registry id
    // and a cold — indeed absent — cache, the start-up notice produces NO
    // text of any kind: no warning, no complaint, no download progress. The
    // hook cannot have fetched, because it holds no fetch at all any more —
    // the ~458 MB download of a cold cache once blocked the daemon handshake
    // (the product-test failure of C7), and this test is the pin that the
    // start-up path never grows network code back.
    let configured = transport_cfg::ClassifierConfig {
        model: Some(model_registry::DEFAULT_MODEL_ID.to_string()),
        threshold: transport_cfg::DEFAULT_THRESHOLD,
    };
    let mut texts = Vec::<String>::new();
    classifier_model_notice(&configured, &mut |text| texts.push(text.to_string()));
    assert!(
        texts.is_empty(),
        "a configured, known model id says NOTHING at start-up: {texts:?}"
    );

    // D17's other edge: no model configured ⇒ the hook says nothing either.
    let off = transport_cfg::ClassifierConfig {
        model: None,
        threshold: transport_cfg::DEFAULT_THRESHOLD,
    };
    let mut off_texts = Vec::<String>::new();
    classifier_model_notice(&off, &mut |text| off_texts.push(text.to_string()));
    assert!(
        off_texts.is_empty(),
        "an absent model id says NOTHING at start-up: {off_texts:?}"
    );
}

#[test]
fn the_unknown_model_id_warning_stays_at_start_up() {
    // The ONE warning the start-up keeps (T11): an id the registry does not
    // list is named on stderr at start-up — NOT at first classifier use — and
    // the text is the pinned sentence of the T4 route unchanged.
    let unknown = transport_cfg::ClassifierConfig {
        model: Some("nursery/not-a-registry-id".to_string()),
        threshold: transport_cfg::DEFAULT_THRESHOLD,
    };
    let mut texts = Vec::<String>::new();
    classifier_model_notice(&unknown, &mut |text| texts.push(text.to_string()));
    assert!(
        texts.len() == 1,
        "the unknown id is warned exactly once: {texts:?}"
    );
    assert!(
        texts[0]
            == "unknown classifier model id: nursery/not-a-registry-id — classification stays off",
        "the unknown-id warning text is pinned: {}",
        texts[0]
    );
}

#[test]
fn the_wrong_type_refusal_text_is_pinned_in_full() {
    // What a user sees for one `transport_cfg::ConfigIssue::WrongType` is this
    // renderer's sentence PLUS the complaint the variant carries, so the
    // sentence is pinned here in full. `WrongType` carries more than a wrong
    // JSON type: a refused RANGE, refused CONTENT inside a TEXT key, and the
    // NAME of a SECTION all ride in the same variant, and a sentence claiming a
    // type would lie about three of those four. The `range` and `content` texts
    // below are verbatim out of the producers of `transport_cfg`; the bare
    // `root` text is NOT: no producer emits a bare file name, and it is kept
    // exactly to pin the renderer over a name with nothing around it (the
    // variant accepts any string). Mutating
    // this renderer's sentence fails this test.
    let range = "core.idle_timeout must be a POSITIVE number of seconds, saw -5".to_string();
    let content = "core.address has an empty host".to_string();
    let root = "phin.toml".to_string();
    let shown_range = config_refusal_text(&transport_cfg::ConfigIssue::WrongType(range));
    let shown_content = config_refusal_text(&transport_cfg::ConfigIssue::WrongType(content));
    let shown_root = config_refusal_text(&transport_cfg::ConfigIssue::WrongType(root));
    assert!(
        shown_range
            == "the configuration was refused: core.idle_timeout must be a POSITIVE number of seconds, saw -5",
        "the refusal text names what was refused, never a kind of defect: {shown_range}"
    );
    assert!(
        shown_content == "the configuration was refused: core.address has an empty host",
        "the refusal text names what was refused, never a kind of defect: {shown_content}"
    );
    assert!(
        shown_root == "the configuration was refused: phin.toml",
        "the refusal text names what was refused, never a kind of defect: {shown_root}"
    );
}

#[test]
fn the_not_readable_refusal_text_is_pinned_in_full() {
    // The sentence below is what a user sees on stderr for one
    // `transport_cfg::ConfigIssue::NotReadable`, so the WHOLE text is pinned
    // here. `NotReadable` carries the OS's OWN message for a configuration file
    // that EXISTS but cannot be READ (that variant's doc); the text below is the
    // SHAPE of that message (`read_to_string` of a `phin.toml` that is a
    // DIRECTORY answers `Is a directory`), not a literal any producer contains.
    // Mutating this renderer's `NotReadable` sentence fails this test.
    let shown = config_refusal_text(&transport_cfg::ConfigIssue::NotReadable(
        "Is a directory (os error 21)".to_string(),
    ));
    assert!(
        shown == "the configuration file could not be read: Is a directory (os error 21)",
        "the reading sentence names the FILE and carries the OS's own message: {shown}"
    );
}

#[test]
fn the_not_toml_refusal_text_is_pinned_in_full() {
    // One `transport_cfg::ConfigIssue::NotTOML` carries `basic_toml`'s OWN
    // message, which names its line and column in the PARSER'S OWN, 1-based
    // wording and carries NO second location (that variant's doc: the producers
    // append nothing). The text below is VERBATIM out of the producer for a
    // `phin.toml` reading `bareword`; the PRODUCER's own text is pinned in
    // `transport_cfg::the_not_toml_text_carries_the_parser_message_alone`, and
    // what THIS test pins is the renderer's sentence: mutating it fails here.
    let shown = config_refusal_text(&transport_cfg::ConfigIssue::NotTOML(
        "expected an equals, found a newline at line 1 column 9".to_string(),
    ));
    assert!(
        shown
            == "the configuration file is not TOML: expected an equals, found a newline at line 1 column 9",
        "the parse sentence names the FORMAT and carries the parser's own message: {shown}"
    );
}

#[test]
fn the_port_out_of_range_refusal_text_is_pinned_in_full() {
    // `transport_cfg::ConfigIssue::PortOutOfRange` carries THE PORT ITSELF (an
    // `i64`, not a complaint text) and exists exactly because this rendering must
    // not be bypassed by a `WrongType` mapping. BOTH refused edges of the range
    // rule (`int_of`: below ZERO, above 65_535) are pinned, since the value is
    // the whole payload and the sentence must show it. Mutating this renderer's
    // port sentence fails this test.
    let shown_high = config_refusal_text(&transport_cfg::ConfigIssue::PortOutOfRange(70_000));
    let shown_low = config_refusal_text(&transport_cfg::ConfigIssue::PortOutOfRange(-1));
    assert!(
        shown_high == "the configured port 70000 cannot be bound",
        "the port sentence carries the PORT, not a key name: {shown_high}"
    );
    assert!(
        shown_low == "the configured port -1 cannot be bound",
        "the port sentence carries the PORT, not a key name: {shown_low}"
    );
}

#[test]
fn the_plugins_not_strings_refusal_text_is_pinned_in_full() {
    // One `transport_cfg::ConfigIssue::PluginsNotStrings` names WHICH plugin key
    // is at fault and WHICH shape rule it broke — BOTH plugin keys of
    // `data-files.md` ("Configuration (TOML)") and BOTH shape refusals (not an
    // ARRAY at all, an ENTRY that is not a STRING) ride in this one variant, and
    // the carried texts below are verbatim out of the producers of
    // `transport_cfg`. Mutating this renderer's plugin-list sentence fails this
    // test.
    let shown_shape = config_refusal_text(&transport_cfg::ConfigIssue::PluginsNotStrings(
        "plugins is not an array of executable path strings".to_string(),
    ));
    let shown_entry = config_refusal_text(&transport_cfg::ConfigIssue::PluginsNotStrings(
        "analysis_plugins entry 0 is not a string".to_string(),
    ));
    assert!(
        shown_shape
            == "the configured plugin list is malformed: plugins is not an array of executable path strings",
        "the plugin-list sentence names the LIST and carries the shape complaint: {shown_shape}"
    );
    assert!(
        shown_entry
            == "the configured plugin list is malformed: analysis_plugins entry 0 is not a string",
        "the plugin-list sentence names the LIST and carries the shape complaint: {shown_entry}"
    );
}

#[test]
fn the_plugin_not_found_refusal_text_is_pinned_in_full() {
    // One `transport_cfg::ConfigIssue::PluginNotFound` carries the CONFIGURED
    // path exactly as `data-files.md` spelled it (`plugin_program_issue`: the
    // resolved path cannot be METADATA'd, or exists but is not a FILE). The
    // sentence puts that path in BRACKETS, so the brackets are part of the
    // user-facing text and are pinned with it. Mutating this renderer's
    // missing-plugin sentence fails this test.
    let shown = config_refusal_text(&transport_cfg::ConfigIssue::PluginNotFound(
        "./importers/bank-x".to_string(),
    ));
    assert!(
        shown == "the configured plugin [./importers/bank-x] cannot be found in the data directory",
        "the missing-plugin sentence names the CONFIGURED path as configured: {shown}"
    );
}

#[test]
fn the_plugin_not_executable_refusal_text_is_pinned_in_full() {
    // One `transport_cfg::ConfigIssue::PluginNotExecutable` carries the
    // CONFIGURED path of a file that EXISTS but whose mode carries no bit of
    // `0o111` (upstream issue #2, planning decision 29). Distinct from
    // `PluginNotFound` above: the file is THERE, it cannot be RUN, and the
    // sentence says so. Mutating this renderer's unrunnable-plugin sentence fails
    // this test.
    let shown = config_refusal_text(&transport_cfg::ConfigIssue::PluginNotExecutable(
        "./importers/unrunnable".to_string(),
    ));
    assert!(
        shown == "the configured plugin [./importers/unrunnable] is not executable",
        "the unrunnable sentence names the CONFIGURED path and refuses only EXECUTION: {shown}"
    );
}
