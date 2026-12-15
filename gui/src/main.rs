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
//! The startup command line holds ONLY the two global flags of D2 —
//! `--data-dir=PATH` and `--core-executable=PATH`, hand-rolled here and
//! nowhere else (D11), with the same defaults `cli::args::parse_invocation`
//! documents: the data directory falls back to the current directory, the
//! daemon executable to the sibling `phin-core` of this program, else the bare
//! `phin-core` from PATH. Anything else on the startup line is a usage error: the
//! whole table on stderr, exit code 2 (the 2 of D3).

use std::path::PathBuf;

use cli::args;
use cli::session;
use gui::model;
use gui::model::Inputs;
use gui::model::UiModel;
use gui::view;
use proto::command::Command;

/// The toolkit state of the window: the model, the widgets' frame state, and
/// the ONE session of the process with the two D2 values it opens with.
struct Gui {
    /// The resolved `--data-dir` (D2: the current directory when absent).
    data_dir: PathBuf,
    /// The resolved `--core-executable` (D2: the sibling `phin-core`, else PATH
    /// `phin-core`).
    core_executable: String,
    /// The session connection, [`None`] between "there is no session" and the
    /// next submit's re-open (mirrors the TUI's `Daemon`).
    client: Option<session::Client>,
    /// The whole state of the window, headless and testable on its own.
    model: UiModel,
    /// The text fields and the clicked buttons of the frame being drawn.
    inputs: Inputs,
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
    /// blocking round-trip through `run_command`, no retry loop and no
    /// timer): the list is asked for ONLY while the window starts, so a
    /// failed fetch (daemon unreachable) leaves `analyses` empty — the
    /// drop-down shows "no analyses listed" — until the NEXT app start asks
    /// again; a stale list surviving a later `lost` session is acceptable
    /// for the same reason (it is the same static set of names).
    fn fetch_analyses(&mut self) {
        self.run_command(Command::ListAnalyses);
    }

    /// Run the ONE command over the ONE session, folding every event into the
    /// model as it arrives. The session is opened on demand first, exactly as
    /// the TUI's `Daemon` does (the transparent re-open after a lost session,
    /// `architecture.md`, "Risks and Technical Debts").
    fn run_command(&mut self, command: Command) {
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
        match outcome {
            // The terminal event was rendered into the log by `apply_event`
            // already; the status only says where the session stands.
            session::Outcome::Done(_event) => {
                self.model.status = "done".to_string();
            }
            session::Outcome::Error(_event) => {
                self.model.status = "error".to_string();
            }
            session::Outcome::Ended => {
                // Reachable only if this window ever sends `shutdown`, which
                // it does NOT (D9): the closed stream of a `shutdown` is the
                // end of THAT daemon, so the next submit re-opens one.
                self.client = None;
                self.model.status = "ended: daemon shut down".to_string();
            }
            session::Outcome::Lost(reason) => {
                // Status shows the loss, the session is dropped, and the
                // NEXT submit re-opens it (mirror of the T5 behavior).
                self.client = None;
                self.model.status = format!("lost: {reason}");
            }
        }
    }
}

impl eframe::App for Gui {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // The thin draw first: it fills `inputs` with this frame's fields and
        // clicked buttons. Then the model's one reading of them, and every
        // command asked for runs over the ONE session.
        view::draw(
            ui,
            &self.model,
            &mut self.inputs,
            self.data_dir.to_str().unwrap_or("."),
        );
        let commands = model::dispatch_requests(&self.inputs);
        if commands.len() > 0 {
            for command in commands.into_iter() {
                self.run_command(command);
            }
            // The commands arrived after the draw: ask for the frame that
            // shows what they put into the model.
            ui.ctx().request_repaint();
        }
    }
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
