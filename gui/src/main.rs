//! phin graphical UI — plan item 6.5, the thin toolkit entry of the process
//! (`architecture.md`, the recorded decision "GUI toolkit: egui").
//!
//! The window shows [`gui::model`] and nothing else; the ONE session
//! [`cli::session::Client`] of the process reuses T2's connection handling
//! exactly as the TUI's `Daemon` does: open on demand (a failed startup open
//! lands in the status label, the window still opens), dropped on
//! [`cli::session::Outcome::Lost`] and re-OPENED before the next submit
//! (`architecture.md`, "Risks and Technical Debts": "the interface restarts
//! a daemon transparently").
//! Closing the window does NOT send `shutdown` (D9) — the idle timeout of
//! `architecture.md` ("Daemon transport and discovery") ends the daemon,
//! nothing here does.
//!
//! T5 (issue #21, D5-A) moves the session OFF the draw thread: the
//! [`cli::session::Client`] is NOT `Send` (it holds transport's `Rc` clock),
//! so it can NEVER cross a thread boundary — instead ONE persistent worker
//! thread OPENS, owns and drops the client ON ITSELF, fed by a
//! `std::sync::mpsc` command channel and reporting back on an event/outcome
//! channel of OWNED [`proto`] frames (the T4 shape, mirrored not copied).
//! [`eframe::App::ui`] forwards what this frame dispatches and DRAINS the
//! report channel without ever blocking: the model owns the live
//! `working:`/progress status and the busy flag
//! ([`gui::model::UiModel::apply_event`],
//! [`gui::model::UiModel::apply_outcome`]), and while busy the frame asks to
//! repaint again in 250 ms so the line moves even between sparse events. The
//! startup open and the ONE analysis fetch (the pinned blocking round-trip)
//! still happen on the MAIN thread BEFORE the window exists; that startup
//! connection is CLOSED before the worker is born, because the daemon serves
//! one connection at a time (`transport::serve_daemon` — accept, serve, then
//! accept again) and an idle second connection would park the worker's
//! session.
//!
//! The startup command line holds ONLY the two global flags of D2 —
//! `--data-dir=PATH` and `--core-executable=PATH`, hand-rolled here and
//! nowhere else (D11), with the same defaults `cli::args::parse_invocation`
//! documents: the data directory falls back to the current directory, the
//! daemon executable to the sibling `phin-core` of this program, else the bare
//! `phin-core` from PATH. Anything else on the startup line is a usage error: the
//! whole table on stderr, exit code 2 (the 2 of D3).

use std::path::PathBuf;
use std::sync::mpsc;

use cli::args;
use cli::session;
use gui::model::Inputs;
use gui::model::UiModel;
use gui::view;
use proto::command::Command;
use proto::event::ErrorReason;
use proto::event::Event;

/// The toolkit state of the window: the model, the widgets' frame state, and
/// the session plumbing of the process — the startup client of the pinned
/// blocking phase, and the worker thread that owns the ONE session client
/// while the window lives.
struct Gui {
    /// The resolved `--data-dir` (D2: the current directory when absent).
    data_dir: PathBuf,
    /// The resolved `--core-executable` (D2: the sibling `phin-core`, else PATH
    /// `phin-core`).
    core_executable: String,
    /// The session client of the STARTUP phase only (the pinned blocking
    /// round-trip of `open_at_startup` and `fetch_analyses`): CLOSED before
    /// the window exists, so the worker's own connection is the only one
    /// standing while the window lives (the daemon accepts ONE connection at
    /// a time, and close-then-re-open is the existing convention).
    client: Option<session::Client>,
    /// The main-thread end of the worker's command channel, [`None`] while
    /// the worker is gone (its own panic is the only way there — see
    /// [`Gui::drain_events`]).
    command_tx: Option<mpsc::Sender<Command>>,
    /// The main-thread end of the worker's report channel, [`None`] while the
    /// worker is gone.
    receiver: Option<mpsc::Receiver<WorkerMessage>>,
    /// THE session worker thread, born after the startup phase and re-born
    /// only if its own panic ended it: it owns the client on itself, and a
    /// window closed while a command runs simply leaves it blocked in its
    /// `recv` out the process (process-exit-safe, the same rationale as the
    /// TUI's worker of T4).
    worker: Option<std::thread::JoinHandle<()>>,
    /// The commands forwarded to the worker whose outcome has NOT been read
    /// yet: one dispatch can forward a batch (the `assign` window asks for
    /// two or three at once), and only the LAST outcome of the batch ends
    /// the live state — while any stand, `busy` stands and the live line
    /// keeps moving.
    outcomes_pending: usize,
    /// The whole state of the window, headless and testable on its own.
    model: UiModel,
    /// The text fields and the clicked buttons of the frame being drawn.
    inputs: Inputs,
}

/// One piece of the worker's report: an event it read, or the end of a
/// command. (The client itself is NEVER reported — it stays on the worker
/// thread, `Send`-free by construction.)
enum WorkerMessage {
    /// One event of the session, copied out of the client's read loop by
    /// [`owned_event`] (the frames are not `Clone` and the read loop hands
    /// the closure a reference).
    Event(Event),
    /// The terminal outcome of one forwarded command.
    Done(session::Outcome),
}

impl Gui {
    /// The startup session open (the plan's edge case): a failure lands in
    /// the status label and leaves `None` in place — the window opens anyway,
    /// and the next submit tries the D2 discovery rule again.
    fn open_at_startup(&mut self) {
        match session::Client::open(&self.data_dir, self.core_executable.as_str()) {
            Err(reason) => {
                self.model.status = format!("lost: {reason}");
            }
            Ok(opened) => {
                self.client = Some(opened);
            }
        }
    }

    /// The ONE startup fetch of the analysis names (pinned decision: one
    /// blocking round-trip through `run_startup_command`, no retry loop and
    /// no timer): the list is asked for ONLY while the window starts, so a
    /// failed fetch (daemon unreachable) leaves `analyses` empty — the
    /// drop-down shows "no analyses listed" — until the NEXT app start asks
    /// again; a stale list surviving a later `lost` session is acceptable
    /// for the same reason (it is the same static set of names).
    fn fetch_analyses(&mut self) {
        self.run_startup_command(Command::ListAnalyses);
    }

    /// Run ONE command of the STARTUP phase over the startup client, folding
    /// every event into the model as it arrives — the pinned blocking
    /// round-trip, BEFORE the window exists, the ONLY use of the main-thread
    /// client. (While the window lives, commands run on the worker thread;
    /// see [`Gui::forward_commands`].)
    fn run_startup_command(&mut self, command: Command) {
        if self.client.is_none() {
            self.open_at_startup();
            if self.client.is_none() {
                // The open failed and said why in the status label; this
                // submit is over, the next one tries again.
                return;
            }
        }
        let client = match self.client.as_mut() {
            None => {
                // Unreachable: the `None` branch above either opened or returned.
                return;
            }
            Some(held) => held,
        };
        let outcome = client.run(command, &mut |event| {
            self.model.apply_event(event);
        });
        match &outcome {
            session::Outcome::Ended | session::Outcome::Lost(_) => {
                // The startup session is not trustable after these (D9 makes
                // `Ended` unreachable for this window anyway): drop it, and
                // the worker's own open follows the same discovery rule.
                self.client = None;
            }
            _other => {}
        }
        self.model.apply_outcome(&outcome);
    }

    /// The worker is born HERE, on the main thread, for the whole life of the
    /// window: the client is opened, used and dropped ON the worker and NEVER
    /// crosses the boundary (`cli::session::Client` is NOT `Send` — it holds
    /// transport's `Rc` clock), exactly the T4 shape; only OWNED copies of
    /// the plain `proto` frames ([`owned_event`]) travel the report channel.
    /// One command at a time reaches the worker (the model ignores submits
    /// while busy), and the client survives BETWEEN the worker's commands —
    /// one connection, one `hello`, many commands — with the transparent
    /// re-open, ON THE WORKER, after a `Lost`/`Ended`.
    fn start_worker(&mut self) {
        let (command_tx, commands) = mpsc::channel();
        let (report_tx, reports) = mpsc::channel();
        self.command_tx = Some(command_tx);
        self.receiver = Some(reports);
        let data_dir = self.data_dir.clone();
        let core_executable = self.core_executable.clone();
        self.worker = Some(std::thread::spawn(move || {
            let mut client = Option::<session::Client>::None;
            while let Ok(command) = commands.recv() {
                // The transparent re-open, ON THE WORKER: `Client::open`
                // follows the whole D2 discovery rule (connect through a
                // readable lock, else spawn), and its failure text already
                // names the configured address. A failed open leaves no
                // client behind, so the NEXT command tries again — the
                // window never dies on one unreachable daemon.
                let mut held = match client.take() {
                    Some(old) => old,
                    None => match session::Client::open(&data_dir, core_executable.as_str()) {
                        Err(reason) => {
                            let _ =
                                report_tx.send(WorkerMessage::Done(session::Outcome::Lost(reason)));
                            continue;
                        }
                        Ok(opened) => opened,
                    },
                };
                let outcome = held.run(command, &mut |event| {
                    let _ = report_tx.send(WorkerMessage::Event(owned_event(event)));
                });
                match &outcome {
                    // A lost session is not trustable for a next command,
                    // and the closed stream of a `shutdown` is the end of
                    // THAT daemon: in both cases the client is DROPPED and
                    // the next command re-opens one.
                    session::Outcome::Lost(_) | session::Outcome::Ended => {}
                    _other => {
                        client = Some(held);
                    }
                }
                // The outcome send is NEVER skipped: the worker cannot leave
                // a forwarded command without a terminal report, and a
                // worker PANIC ends the channel itself — which the drain
                // answers as a `Lost` (see [`Gui::drain_events`]).
                let _ = report_tx.send(WorkerMessage::Done(outcome));
            }
        }));
    }

    /// Forward this frame's dispatched commands to the worker, opening the
    /// live state at once (the pinned start: `busy` and the `working:`
    /// status line, set the frame the commands are forwarded on). The
    /// working line NAMES the first command of the batch; the live progress
    /// lines of every command of it rewrite the status as they arrive.
    fn forward_commands(&mut self, commands: Vec<Command>) {
        if commands.len() == 0 {
            return;
        }
        if self.worker.is_none() {
            // Only reachable after the worker's own panic (the drain dropped
            // the pair): the next submit re-builds the whole pair, exactly
            // as the TUI's seam does.
            self.start_worker();
        }
        let verb = verb_name(&commands[0]);
        let sender = match self.command_tx.clone() {
            None => return,
            Some(held) => held,
        };
        let mut forwarded: usize = 0;
        for command in commands.into_iter() {
            match sender.send(command) {
                Ok(()) => forwarded += 1,
                Err(_gone) => break,
            }
        }
        if forwarded == 0 {
            // The worker is gone (its panic is the only way here): the
            // whole batch never started — the same `lost:` line a failed
            // open gives, and the next submit re-builds the pair.
            self.worker = None;
            self.command_tx = None;
            self.receiver = None;
            self.model.apply_outcome(&session::Outcome::Lost(
                "the session worker was gone".to_string(),
            ));
            return;
        }
        self.outcomes_pending += forwarded;
        self.model.busy = true;
        self.model.status = format!("working: {verb}…");
    }

    /// Drain the worker's report channel WITHOUT blocking (the frame never
    /// waits on the socket): every event folds through the model (the live
    /// status rules of [`gui::model::UiModel::apply_event`]), and every
    /// outcome ENDS a forwarded command — but only the LAST outcome of a
    /// forwarded batch ends the live state (`apply_outcome` clears `busy`
    /// and sets the status); a mid-batch outcome only shrinks the batch,
    /// the live line standing on. A DISCONNECTED channel (the worker's own
    /// panic is the only way) answers as the typed `Lost`: NO path leaves
    /// `busy` standing.
    fn drain_events(&mut self) {
        let receiver = match self.receiver.take() {
            None => return,
            Some(held) => held,
        };
        loop {
            match receiver.try_recv() {
                Ok(WorkerMessage::Event(event)) => {
                    self.model.apply_event(&event);
                }
                Ok(WorkerMessage::Done(outcome)) => {
                    self.outcomes_pending = self.outcomes_pending.saturating_sub(1);
                    if self.outcomes_pending == 0 {
                        self.model.apply_outcome(&outcome);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.worker = None;
                    self.command_tx = None;
                    self.receiver = None;
                    if self.outcomes_pending > 0 {
                        self.outcomes_pending = 0;
                        self.model.apply_outcome(&session::Outcome::Lost(
                            "the session worker ended without an outcome".to_string(),
                        ));
                    }
                    return;
                }
            }
        }
        self.receiver = Some(receiver);
    }
}

impl eframe::App for Gui {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // The thin draw first: it fills `inputs` with this frame's fields and
        // clicked buttons. Then the NON-blocking drain of everything the
        // worker reported since the last frame (T5: the outcomes of finished
        // commands land HERE, clearing `busy` before this frame's buttons
        // are read). Then the model's one reading of the inputs — while busy
        // it asks for NOTHING (the pinned ignore) — and what it does ask for
        // goes to the worker's channel, never onto this thread.
        view::draw(
            ui,
            &self.model,
            &mut self.inputs,
            self.data_dir.to_str().unwrap_or("."),
        );
        self.drain_events();
        let commands = self.model.dispatch_requests(&mut self.inputs);
        if commands.len() > 0 {
            self.forward_commands(commands);
            // The commands arrived after the draw: ask for the frame that
            // shows the working line they just set.
            ui.ctx().request_repaint();
        }
        if self.model.busy {
            // The live state: at least two frames a second, so the status
            // line moves (progress and the spinner-free working line alike)
            // even when events come sparse and the socket reads long.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(REPAINT_WHEN_BUSY_MILLIS));
        }
    }
}

/// The repaint interval of a busy window, in milliseconds (T5): the frame
/// asks for the next one through [`egui::Context::request_repaint_after`],
/// so progress lines and the working line animate without event spam.
const REPAINT_WHEN_BUSY_MILLIS: u64 = 250;

/// The verb a forwarded command names in the `working: <verb>…` status line:
/// the wire name of the command, the same word the shared renderer writes in
/// its event lines (the protocol table's name, `core-protocol.md`).
fn verb_name(command: &Command) -> &'static str {
    return match command {
        Command::Version(_nonce) => "version",
        Command::Import(_path) => "import",
        Command::Report(_format, _year) => "report",
        Command::Analyze(_name, _year) => "analyze",
        Command::SetCategory(_id, _category, _reason) => "set-category",
        Command::ConfirmAnnotation(_annotation, _target) => "confirm-annotation",
        Command::ListPending => "list-pending",
        Command::Cancel => "cancel",
        Command::Shutdown => "shutdown",
        Command::ListAnalyses => "list-analyses",
        Command::ListCategories => "list-categories",
        Command::ListUnclassified(_year) => "list-unclassified",
        Command::AddCategory(_name, _parent) => "add-category",
    };
}

/// Copy an event out of the worker's read loop (the frames are not `Clone`
/// and `session::Client::run` hands its closure a reference; the channel
/// carries OWNED frames, so the copy happens HERE, on the worker's side,
/// never on the shared socket — the T4 helper, mirrored not copied).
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

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // The startup words, the program name excluded; ONLY the two global flags
    // of D2 are allowed here (D11) — everything else the user says, the
    // window's fields say.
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
    let mut app = Gui {
        data_dir: data_dir,
        core_executable: core_executable,
        client: None,
        command_tx: None,
        receiver: None,
        worker: None,
        outcomes_pending: 0,
        model: UiModel::new(),
        inputs: Inputs::default(),
    };
    // The startup open BEFORE the window exists: its failure is the status
    // label the first frame shows, and the window still opens.
    app.open_at_startup();
    // The analysis names for the drop-down, fetched once BEFORE the window
    // exists: blocking here costs exactly one command round-trip over the
    // session the startup open just made (or re-opens on demand).
    app.fetch_analyses();
    // The startup connection CLOSES here, before the window and before the
    // worker: the daemon serves ONE connection at a time, so an idle second
    // connection would park the worker's session — and close-then-re-open is
    // the existing convention of a lost session anyway.
    app.client = None;
    // ONE persistent worker thread for the window's whole life (D5-A), born
    // AFTER the pinned startup phase: it owns the session client on itself
    // (`Client` is not `Send`) and never touches the model — the channels
    // are the only bridge, and the headless gate of the model holds.
    app.start_worker();
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([860.0, 640.0]),
        ..Default::default()
    };
    // Closing the window ends the run and NOTHING else: no `shutdown` is
    // sent (D9), the daemon and its lock are left to the idle timeout.
    eframe::run_native(
        "phin",
        native_options,
        Box::new(move |_cc| Ok(Box::new(app))),
    )?;
    return Ok(());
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
/// Copied from the TUI's `startup` verbatim but for the doc above (D11 pins
/// that each interface hand-rolls exactly these two).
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

#[cfg(test)]
mod tests {
    /// The compile-level test of the BIN target: reaching this test at all
    /// means `main` (the eframe entry, the eframe API it speaks) compiled.
    /// The 6.5 acceptance itself is the headless suite `tests/model_headless.rs`
    /// — this package spawns no window process.
    #[test]
    fn gui_package_compiles() {}
}
