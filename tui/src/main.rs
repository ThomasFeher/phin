//! The terminal shell of phin — plan item 6.4 and task T9 (D27): a REAL
//! terminal UI (the two panes of `tui::app`), and, when there is no terminal
//! to talk to, the plain REPL of 6.4 stays as the scripted fallback.
//!
//! The startup command line holds ONLY the two global flags of D2 —
//! `--data-dir=PATH` and `--core-executable=PATH`, hand-rolled here and nowhere
//! else (D11), with the same defaults and the same `--flag=value` spelling
//! `cli::args` documents: the data directory falls back to the current
//! directory, the daemon executable to the sibling `phin-core` of this
//! program, else the bare `phin-core` from PATH. Anything else on the startup
//! line is a usage
//! error: the whole table on stderr, exit code 2 (the 2 of D3).
//!
//! The TTY gate (T9, pinned): when BOTH stdin and stdout are terminals this
//! binary runs the real TUI — raw mode plus alternate screen, the two panes,
//! key events through `tui::app::TuiApp` and commands through the SAME
//! `tui::model::SessionModel`. Otherwise (piped or scripted stdin, a
//! redirected stdout) it runs the LEGACY line REPL of 6.4, [`repl_loop`],
//! verbatim: one line of stdin in, the model's fresh `out` entries printed
//! once each. That fallback is the compatibility net the scripted
//! real-process test of `tui_lifecycle.rs` keeps green UNCHANGED.
//!
//! Both interfaces end the same way (D9): the local `exit` / `quit` and EOF
//! (or Ctrl-D / Ctrl-C on an empty line) end the interface with exit code 0
//! WITHOUT any `shutdown` — the daemon is left running (the idle timeout of
//! `architecture.md` ("Daemon transport and discovery") does); the
//! `shutdown` VERB exists for the user who wants to end the daemon. A lost
//! session (`Outcome::Lost`, e.g. the daemon's idle timeout between two
//! lines) shows a `lost:` line and the session is RE-OPENED before the next
//! command (`architecture.md`, "Risks and Technical Debts": "the interface
//! restarts a daemon transparently"): the next `Client::open` connects to a
//! running daemon or spawns a fresh one, exactly the discovery rule of D2.

use std::io::BufRead;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::mpsc;

use cli::args;
use cli::session;
use crossterm::event;
use crossterm::event::KeyCode;
use crossterm::event::KeyEvent;
use crossterm::event::KeyEventKind;
use crossterm::event::KeyModifiers;
use proto::command::Command;
use proto::event::ErrorReason;
use proto::event::Event;
use tui::app::Control;
use tui::app::KeyInfo;
use tui::app::TuiApp;
use tui::model::Activity;
use tui::model::CommandRunner;
use tui::model::SessionModel;
use tui::model::TuiError;

/// The ONE session of the REPL process: the client stays open across commands
/// (one connection, one `hello`, many commands — `core-protocol.md`,
/// "Transport": one connection per session), and a
/// session that ended (`lost` or the daemon's answer to `shutdown`) is DROPPED
/// so the next command opens a fresh one (`architecture.md`, "Risks and
/// Technical Debts").
///
/// T4 (D4-A, the de-blocking of the TUI): ONE session worker thread (the
/// threading precedent of `core::technical::plugin_proc`) owns the client
/// for the life of the interface; the main thread only SENDS commands over
/// a `std::sync::mpsc` channel and drains the session's activity back
/// without ever blocking the screen. The client NEVER crosses the thread
/// boundary — `cli::session::Client` is NOT `Send` (it holds
/// `core::technical::transport::SharedClock`, an `Rc` clock), so the review
/// focus "no `Rc` leaks across threads" is held by CONSTRUCTION: the client
/// is opened, used and dropped ON the worker, and only owned copies of the
/// plain `proto` frames ([`owned_event`]) travel the channel. One command
/// at a time reaches the worker (the screen ignores submits while busy and
/// the seam refuses a second start), and the client survives BETWEEN the
/// worker's commands — one connection, one `hello`, many commands, the
/// reuse-and-reopen rule of the old main-thread runner, lived by the
/// worker.
struct Daemon {
    /// The resolved `--data-dir` (D2: the current directory when absent).
    data_dir: PathBuf,
    /// The resolved `--core-executable` (D2: the sibling `phin-core`, else PATH
    /// `phin-core`).
    core_executable: String,
    /// The main-thread end of the worker's command channel, [`None`] before
    /// the first command (the worker is BORN with it) — keeping one sender
    /// alive is what keeps the worker alive with the interface.
    command_tx: Option<mpsc::Sender<Command>>,
    /// The main-thread end of the worker's activity channel, [`None`] before
    /// the worker exists or after its end was detected.
    receiver: Option<mpsc::Receiver<WorkerMessage>>,
    /// The session worker thread, [`None`] before the first command: at most
    /// ONE command is in flight at a time, and quitting the interface leaves
    /// the worker blocked in its `recv` out the process (fine — the process
    /// exits).
    worker: Option<std::thread::JoinHandle<()>>,
    /// Set between [`CommandRunner::start`] and the delivery of the command's
    /// outcome: the seam's own guard that the ONE client never sees two
    /// commands at once.
    in_flight: bool,
}

/// One piece of the worker's report: an event it read, or the end of the
/// command. (The client itself is NEVER reported — it stays on the worker
/// thread, `Send`-free by construction.)
enum WorkerMessage {
    /// One event of the session, copied out of the client's read loop by
    /// [`owned_event`] (the frames are not `Clone` and the read loop hands
    /// the closure a reference).
    Event(Event),
    /// The terminal outcome of the command.
    Done(session::Outcome),
}

impl CommandRunner for Daemon {
    fn start(&mut self, command: Command) -> Result<(), TuiError> {
        if self.in_flight {
            // The screen ignores submits while a command runs; this is the
            // seam's guard that the ONE client never gets two at once.
            return Err(TuiError::new("a command is already running"));
        }
        if self.worker.is_none() {
            // The worker is born with the FIRST command and lives as long as
            // the interface: the client it opens survives BETWEEN commands
            // exactly like the main-thread client did.
            let (command_tx, commands) = mpsc::channel();
            let (report_tx, reports) = mpsc::channel();
            self.command_tx = Some(command_tx.clone());
            self.receiver = Some(reports);
            let data_dir = self.data_dir.clone();
            let core_executable = self.core_executable.clone();
            self.worker = Some(std::thread::spawn(move || {
                // The client lives HERE, on this thread, for the whole
                // process — opened, used and dropped without ever crossing a
                // thread boundary.
                let mut client = Option::<session::Client>::None;
                while let Ok(command) = commands.recv() {
                    // The transparent re-open, ON THE WORKER: `Client::open`
                    // follows the whole D2 discovery rule (connect through a
                    // readable lock, else spawn), and its failure text
                    // already names the configured address
                    // (`architecture.md`, "Interface start-up (connect or
                    // spawn)"). A failed open leaves no client behind, so the
                    // NEXT command tries again — the interface never dies on
                    // one unreachable daemon.
                    let mut held = match client.take() {
                        Some(old) => old,
                        None => match session::Client::open(&data_dir, core_executable.as_str()) {
                            Err(reason) => {
                                let _ = report_tx
                                    .send(WorkerMessage::Done(session::Outcome::Lost(reason)));
                                continue;
                            }
                            Ok(opened) => opened,
                        },
                    };
                    let outcome = held.run(command, &mut |event| {
                        let _ = report_tx.send(WorkerMessage::Event(owned_event(event)));
                    });
                    match &outcome {
                        // A lost session is not trustable for a next command
                        // (the protocol says nothing can be trusted after a
                        // broken line, and an idle timeout left no daemon at
                        // all), and the closed stream of a `shutdown` is the
                        // end of THAT daemon: in both cases the client is
                        // DROPPED and the next command re-opens one.
                        session::Outcome::Lost(_) | session::Outcome::Ended => {}
                        _other => {
                            client = Some(held);
                        }
                    }
                    let _ = report_tx.send(WorkerMessage::Done(outcome));
                }
            }));
        }
        let sent = match self.command_tx.as_ref() {
            Some(tx) => tx.send(command).map_err(|_| ()),
            None => Err(()),
        };
        match sent {
            Ok(()) => {
                self.in_flight = true;
                return Ok(());
            }
            Err(()) => {
                // The worker is gone (its panic or channel death is the only
                // way here): the next command re-open builds the whole pair
                // again.
                self.worker = None;
                self.command_tx = None;
                self.receiver = None;
                return Err(TuiError::new("the session worker was gone"));
            }
        }
    }

    fn poll(&mut self) -> Option<Activity> {
        let receiver = match self.receiver.as_ref() {
            None => return None,
            Some(held) => held,
        };
        enum Take {
            Piece(Activity),
            Idle,
            Gone,
        }
        // NEVER blocking: `try_recv` is the whole point — the UI keeps its
        // 250 ms rhythm whatever the worker is reading on the socket.
        let take = loop {
            match receiver.try_recv() {
                Ok(WorkerMessage::Event(event)) => break Take::Piece(Activity::Event(event)),
                Ok(WorkerMessage::Done(outcome)) => {
                    self.in_flight = false;
                    break Take::Piece(Activity::Outcome(outcome));
                }
                Err(mpsc::TryRecvError::Empty) => break Take::Idle,
                Err(mpsc::TryRecvError::Disconnected) => break Take::Gone,
            }
        };
        match take {
            Take::Piece(activity) => return Some(activity),
            Take::Idle => return None,
            Take::Gone => {
                self.receiver = None;
                self.worker = None;
                self.command_tx = None;
                if self.in_flight {
                    // The worker thread is GONE without its Done (its own
                    // panic is the only way here): nothing on that session
                    // can be trusted — the same typed end the read loop
                    // answers for a broken line, and the next command
                    // re-opens the worker and the session.
                    self.in_flight = false;
                    return Some(Activity::Outcome(session::Outcome::Lost(
                        "the command thread ended without an outcome".to_string(),
                    )));
                }
                return None;
            }
        }
    }
}

/// Copy an event out of the worker's read loop (the frames are not `Clone`
/// and `session::Client::run` hands its closure a reference; the typed
/// [`Activity`] the seam pins is OWNED, so the copy happens HERE, on the
/// worker's side, never on the shared socket).
fn owned_event(event: &Event) -> Event {
    return match event {
        Event::Hello(nonce, session_id, version, store) => {
            Event::Hello(nonce.clone(), session_id.clone(), *version, store.clone())
        }
        Event::Progress(cmd, done, total, file, unit) => {
            Event::Progress(cmd.clone(), *done, *total, file.clone(), unit.clone())
        }
        Event::Log(level, text) => Event::Log(level.clone(), text.clone()),
        Event::Result(cmd, payload) => Event::Result(cmd.clone(), payload.clone()),
        Event::Error(cmd, reason, text) => {
            Event::Error(cmd.clone(), owned_reason(reason), text.clone())
        }
        Event::Cancelled(cmd) => Event::Cancelled(cmd.clone()),
    };
}

/// The copy of one error code ([`owned_event`] cannot move out of a
/// reference; `proto`'s frames carry no `Clone`, but the codes are plain
/// words).
fn owned_reason(reason: &ErrorReason) -> ErrorReason {
    return match reason {
        ErrorReason::UnknownCommand => ErrorReason::UnknownCommand,
        ErrorReason::PluginFailed => ErrorReason::PluginFailed,
        ErrorReason::ConverterMissing => ErrorReason::ConverterMissing,
        ErrorReason::Io => ErrorReason::Io,
        ErrorReason::Busy => ErrorReason::Busy,
        ErrorReason::Other(text) => ErrorReason::Other(text.clone()),
    };
}

fn main() {
    // The startup words, the program name excluded; ONLY the two global flags
    // of D2 are allowed here (D11) — the shell itself takes the verbs.
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let (data_dir, core_executable) = match startup(&argv) {
        Err(()) => {
            eprintln!(
                "phin: the startup arguments name no flag but {DATA_DIR_FLAG} and {CORE_EXECUTABLE_FLAG}"
            );
            eprint!("{}", args::usage_text());
            std::process::exit(2);
        }
        Ok(held) => held,
    };
    let mut daemon = Daemon {
        data_dir: data_dir,
        core_executable: core_executable,
        command_tx: None,
        receiver: None,
        worker: None,
        in_flight: false,
    };
    // The TTY gate (T9, pinned): the real terminal UI needs a terminal on
    // BOTH streams; anything less (a pipe, a file, a redirect) runs the
    // legacy line REPL — the scripted real-process test's compatibility net.
    if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        std::process::exit(run_terminal(&mut daemon));
    }
    repl_loop(&mut daemon);
}

/// The LEGACY line REPL of 6.4 (the fallback of the TTY gate): the stdin
/// line loop VERBATIM from before T9 — an empty line does nothing; `exit` /
/// `quit` / EOF end with exit code 0 without `shutdown` (D9); every other
/// line is one command through the model, and each entry the model appended
/// is printed EXACTLY once (a multi-line entry is one `println!` carrying
/// its embedded newlines).
fn repl_loop(daemon: &mut Daemon) {
    let mut model = SessionModel { out: Vec::new() };
    let stdin = std::io::stdin();
    let mut printed: usize = 0;
    let mut lines = stdin.lock().lines();
    loop {
        let line = match lines.next() {
            None => {
                // Ctrl-D (EOF): a clean end of the REPL, no `shutdown` (D9).
                break;
            }
            Some(Err(reason)) => {
                // The input itself is gone, not the daemon: say so and leave
                // the session as the daemon sees it (the idle timeout does).
                eprintln!("phin: the input could not be read: {reason}");
                std::process::exit(1);
            }
            Some(Ok(text)) => text,
        };
        let alive = model.handle_line(line.as_str(), daemon);
        // Print what this line appended, and only that: the model keeps the
        // whole screen, the REPL shows each entry exactly once. A multi-line
        // entry (the analyze tables) is ONE `println!` carrying its newlines.
        let fresh = model.out[printed..].to_vec();
        printed = model.out.len();
        for entry in fresh.iter() {
            println!("{entry}");
        }
        if !alive {
            break;
        }
    }
    // EOF and the local `exit`/`quit` share this end: exit code 0 (the D3
    // codes belong to a COMMAND's outcome, which the model has shown; the REPL
    // itself leaves cleanly). The daemon is left running (D9).
    std::process::exit(0);
}

/// The real terminal UI (D27): ratatui over the crossterm backend, raw mode
/// plus alternate screen, one key event at a time through `tui::app`. The
/// EXIT PATHS (T9's review focus): `ratatui::try_init` installs a panic hook
/// that leaves raw mode / alternate screen BEFORE any panic unwinds, and
/// every return path of this function runs [`ratatui::try_restore`] — the
/// explicit leave of the raw mode and the alternate screen — before the exit
/// code reaches `main`. The whole loop is [`app_loop`], whose error paths
/// still land in this `restore`.
fn run_terminal(daemon: &mut Daemon) -> i32 {
    let mut terminal = match ratatui::try_init() {
        Err(reason) => {
            eprintln!("phin: the terminal UI could not be started: {reason}");
            return 1;
        }
        Ok(held) => held,
    };
    let code = app_loop(&mut terminal, daemon);
    match ratatui::try_restore() {
        Err(reason) => {
            eprintln!("phin: the terminal could not be restored: {reason}");
            if code == 0 {
                return 1;
            }
        }
        Ok(()) => {}
    }
    return code;
}

/// The TUI event loop (T4's poll-driven shape, D4-A): draw the two panes,
/// wait AT MOST [`INPUT_POLL_TIMEOUT_MS`] for the next key (`event::poll`
/// never blocks the loop for longer than that), translate the key into
/// [`KeyInfo`], and let `tui::app::TuiApp` decide what it changes (Enter
/// STARTS the input line through the SAME `SessionModel` and answers at
/// once — the command keeps running on the `Daemon`'s worker thread while
/// the screen lives on); a local quit answers [`Control::Break`], never a
/// `shutdown` — D9). AFTER every turn of the loop the worker's channel is
/// drained WITHOUT blocking, each piece through [`TuiApp::apply_activity`]
/// into the log — a command's progress therefore shows up as it arrives,
/// and the `working…` state turns its spinner on every activity and every
/// timeout. A redraw happens when a key was handled or any activity
/// arrived; a poll-timeout-only turn redraws only while a command runs (the
/// spinner). A resize only updates the page height; the redraw on the next
/// turn of the loop picks up the new size (ratatui's rule). A draw, poll or
/// read error ends the loop with code 1; a [`Control::Break`] ends it with
/// 0.
fn app_loop(terminal: &mut ratatui::DefaultTerminal, daemon: &mut Daemon) -> i32 {
    let mut model = SessionModel { out: Vec::new() };
    let mut app = TuiApp::new();
    match terminal.size() {
        Ok(size) => {
            app.page_height = (size.height as usize).saturating_sub(1);
        }
        Err(_reason) => {}
    }
    if let Err(reason) = terminal.draw(|frame| app.draw(frame)) {
        eprintln!("phin: the first frame could not be drawn: {reason}");
        return 1;
    }
    loop {
        let mut redraw = false;
        match event::poll(std::time::Duration::from_millis(INPUT_POLL_TIMEOUT_MS)) {
            Err(reason) => {
                eprintln!("phin: the input could not be waited for: {reason}");
                return 1;
            }
            Ok(true) => {
                let event = match event::read() {
                    Err(reason) => {
                        eprintln!("phin: the input could not be read: {reason}");
                        return 1;
                    }
                    Ok(held) => held,
                };
                match event {
                    event::Event::Key(key) if key.kind == KeyEventKind::Press => {
                        if app.handle_key(key_info_of(&key), &mut model, daemon) == Control::Break {
                            break;
                        }
                        redraw = true;
                    }
                    event::Event::Resize(_width, height) => {
                        app.page_height = (height as usize).saturating_sub(1);
                        redraw = true;
                    }
                    _other => {}
                }
            }
            Ok(false) => {
                // The timeout went by with no key: the spinner turns, and a
                // frame only changes while a command runs.
                app.note_tick();
                redraw = app.busy;
            }
        }
        // Drain the worker's channel, NEVER blocking (the review focus of
        // T4: the channel drain cannot stall the UI; at most ONE activity
        // piece per turn below is enough for a live-enough redraw, the rest
        // waits for the next turn).
        let mut activity_seen = false;
        while let Some(activity) = daemon.poll() {
            app.apply_activity(activity, &mut model, daemon);
            activity_seen = true;
        }
        if activity_seen {
            redraw = true;
        }
        if redraw {
            if let Err(reason) = terminal.draw(|frame| app.draw(frame)) {
                eprintln!("phin: the frame could not be drawn: {reason}");
                return 1;
            }
        }
    }
    return 0;
}

/// How long the TUI event loop waits for a key at most before checking the
/// worker's activity and turning the spinner (T4, pinned at 250 ms).
const INPUT_POLL_TIMEOUT_MS: u64 = 250;

/// One key event of the terminal crate translated into the app's OWN
/// vocabulary (the app imports nothing of the terminal crate — the purity
/// gate): the control chords first, so Ctrl-C / Ctrl-D never reach the
/// printable arm, and everything the app does not know becomes
/// [`KeyInfo::Other`].
fn key_info_of(key: &KeyEvent) -> KeyInfo {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        match key.code {
            KeyCode::Char('c') => return KeyInfo::CtrlC,
            KeyCode::Char('d') => return KeyInfo::CtrlD,
            _other => {}
        }
    }
    return match key.code {
        KeyCode::Char(ch) => KeyInfo::Char(ch),
        KeyCode::Enter => KeyInfo::Enter,
        KeyCode::Backspace => KeyInfo::Backspace,
        KeyCode::Delete => KeyInfo::Delete,
        KeyCode::Left => KeyInfo::Left,
        KeyCode::Right => KeyInfo::Right,
        KeyCode::Home => KeyInfo::Home,
        KeyCode::End => KeyInfo::End,
        KeyCode::Up => KeyInfo::Up,
        KeyCode::Down => KeyInfo::Down,
        KeyCode::PageUp => KeyInfo::PageUp,
        KeyCode::PageDown => KeyInfo::PageDown,
        KeyCode::Tab => KeyInfo::Tab,
        KeyCode::Esc => KeyInfo::Escape,
        _other => KeyInfo::Other,
    };
}

/// The global flag naming the data directory (D2), spelled `--data-dir=PATH`.
const DATA_DIR_FLAG: &str = "--data-dir";

/// The global flag naming the daemon executable (D2), spelled
/// `--core-executable=PATH`.
const CORE_EXECUTABLE_FLAG: &str = "--core-executable";

/// The two global startup flags (D2, hand-rolled for D11): their values, with
/// last-occurrence-wins, the `--flag=VALUE` spelling only, the empty value
/// refused, and the same defaults `cli::args::parse_invocation` documents
/// (current directory; the sibling `phin-core` of this program, else PATH
/// `phin-core`).
/// `Err(())` is anything the startup line is not: an unknown word or flag, or
/// an empty value — the caller shows the usage table and exits 2.
fn startup(argv: &[String]) -> Result<(PathBuf, String), ()> {
    let mut data_dir: Option<String> = None;
    let mut core_executable: Option<String> = None;
    for word in argv.iter() {
        let (flag, given) = match word.split_once('=') {
            None => {
                return Err(());
            }
            Some((flag_name, value)) => {
                if value.len() == 0 {
                    // The empty value is no directory and no executable, the
                    // same refusal `parse_invocation` gives the CLI.
                    return Err(());
                }
                (flag_name, value.to_string())
            }
        };
        if flag == DATA_DIR_FLAG {
            data_dir = Some(given);
        } else if flag == CORE_EXECUTABLE_FLAG {
            core_executable = Some(given);
        } else {
            return Err(());
        }
    }
    let data_dir = match data_dir {
        Some(held) => PathBuf::from(held),
        None => match std::env::current_dir() {
            Err(_reason) => {
                return Err(());
            }
            Ok(dir) => dir,
        },
    };
    let core_executable = match core_executable {
        Some(held) => held,
        None => own_default_core_executable(),
    };
    return Ok((data_dir, core_executable));
}

/// D2's daemon-executable default read from THIS program, mirroring
/// `cli::args`: the sibling `phin-core` of the executable named by the process'
/// `argv[0]` (or, if the OS hands out no argv, of its own executable path),
/// else the bare [`args::FALLBACK_CORE_EXECUTABLE`] so the OS searches PATH.
/// The private helper of `cli::args` cannot be reached from here, and D11 pins
/// that the TUI hand-rolls exactly these two defaults.
fn own_default_core_executable() -> String {
    let mut words = std::env::args_os();
    let own = match words.next() {
        None => match std::env::current_exe() {
            Err(_reason) => {
                return args::FALLBACK_CORE_EXECUTABLE.to_string();
            }
            Ok(held) => held,
        },
        Some(held) => PathBuf::from(held),
    };
    let sibling = match own.parent() {
        None => {
            return args::FALLBACK_CORE_EXECUTABLE.to_string();
        }
        Some(dir) => dir.join(args::FALLBACK_CORE_EXECUTABLE),
    };
    if sibling.exists() {
        return sibling.to_string_lossy().to_string();
    }
    return args::FALLBACK_CORE_EXECUTABLE.to_string();
}
