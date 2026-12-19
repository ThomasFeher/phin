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

use cli::args;
use cli::session;
use crossterm::event;
use crossterm::event::KeyCode;
use crossterm::event::KeyEvent;
use crossterm::event::KeyEventKind;
use crossterm::event::KeyModifiers;
use proto::command::Command;
use proto::event::Event;
use tui::app::Control;
use tui::app::KeyInfo;
use tui::app::TuiApp;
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
        client: None,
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

/// The TUI event loop: draw the two panes, block on the next key event,
/// translate it into [`KeyInfo`], and let `tui::app::TuiApp` decide what it
/// changes (Enter flushes the input line through the SAME `SessionModel`;
/// a local quit answers [`Control::Break`], never a `shutdown` — D9). A
/// resize only updates the page height; the redraw on the next turn of the
/// loop picks up the new size (ratatui's rule). A draw or read error ends
/// the loop with code 1; a [`Control::Break`] ends it with 0.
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
            }
            event::Event::Resize(_width, height) => {
                app.page_height = (height as usize).saturating_sub(1);
            }
            _other => {}
        }
        if let Err(reason) = terminal.draw(|frame| app.draw(frame)) {
            eprintln!("phin: the frame could not be drawn: {reason}");
            return 1;
        }
    }
    return 0;
}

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
