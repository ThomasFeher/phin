//! The plain-terminal REPL of phin — plan item 6.4, the thin stdin/stdout half
//! of `doc/architecture/architecture.md`, "White Box User Interface"
//! ("terminal UI, same"): maps what
//! the user types to protocol commands and the daemon's events to the screen,
//! through the shared pieces of `cli` (D4) and nothing else.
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
//! The REPL itself is [`tui::model`]: an empty line does nothing; `exit` /
//! `quit` / Ctrl-D (EOF) end it with exit code 0 WITHOUT any `shutdown` (D9);
//! every other line is one protocol command through the ONE session
//! [`cli::session::Client`] of this process. A lost session (`Outcome::Lost`,
//! e.g. the daemon's idle timeout of
//! `architecture.md` ("Daemon transport and discovery") between two lines)
//! shows a `lost:` line and the session is RE-OPENED before the next command
//! (`architecture.md`, "Risks and Technical Debts": "the interface restarts a
//! daemon transparently"):
//! the next `Client::open` connects to a running daemon or spawns a fresh one,
//! which is exactly the discovery rule of D2 and needs no special restart path
//! of its own.

use std::io::BufRead;
use std::path::PathBuf;

use cli::args;
use cli::session;
use proto::command::Command;
use proto::event::Event;
use tui::model::CommandRunner;
use tui::model::SessionModel;

/// The ONE session of the REPL process: the client stays open across commands
/// (one connection, one `hello`, many commands — `core-protocol.md`,
/// "Transport": one connection per session), and a
/// session that ended (`lost` or the daemon's answer to `shutdown`) is DROPPED
/// so the next command opens a fresh one (`architecture.md`, "Risks and
/// Technical Debts").
struct Daemon {
    /// The resolved `--data-dir` (D2: the current directory when absent).
    data_dir: PathBuf,
    /// The resolved `--core-executable` (D2: the sibling `phin-core`, else PATH
    /// `phin-core`).
    core_executable: String,
    /// The session connection, [`None`] between "there is no session" and the
    /// next command's re-open (`None` at the very start too: the first command
    /// is what finds or spawns the daemon, exactly as it is for the CLI).
    client: Option<session::Client>,
}

impl CommandRunner for Daemon {
    fn run(&mut self, command: Command, on_event: &mut dyn FnMut(&Event)) -> session::Outcome {
        if self.client.is_none() {
            // The transparent re-open: `Client::open` follows the whole D2
            // discovery rule (connect through a readable lock, else spawn),
            // and its failure text already names the configured address
            // (`architecture.md`, "Interface start-up (connect or spawn)").
            // A failed open leaves `None` in place, so the NEXT line tries
            // again — the REPL never dies on one unreachable daemon.
            match session::Client::open(&self.data_dir, self.core_executable.as_str()) {
                Err(reason) => {
                    return session::Outcome::Lost(reason);
                }
                Ok(opened) => {
                    self.client = Some(opened);
                }
            }
        }
        let client = match self.client.as_mut() {
            None => {
                // Unreachable: the `None` above either opened or returned.
                return session::Outcome::Lost(
                    "no session is open and none could be opened".to_string(),
                );
            }
            Some(held) => held,
        };
        let outcome = client.run(command, on_event);
        match &outcome {
            // A lost session is not trustable for a next command (the protocol
            // says nothing can be trusted after a broken line, and an idle
            // timeout left no daemon at all), and the closed stream of a
            // `shutdown` is the end of THAT daemon: in both cases the session
            // is dropped and the next command re-opens one.
            session::Outcome::Lost(_) | session::Outcome::Ended => {
                self.client = None;
            }
            _other => {}
        }
        return outcome;
    }
}

fn main() {
    // The startup words, the program name excluded; ONLY the two global flags
    // of D2 are allowed here (D11) — the REPL itself takes the verbs.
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
        client: None,
    };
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
        let alive = model.handle_line(line.as_str(), &mut daemon);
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
