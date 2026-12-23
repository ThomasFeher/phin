//! The screen model of the plain-terminal REPL — plan item 6.4, the half that
//! is tested WITHOUT a terminal (`plan.md:298`: "test the renderer, not the
//! terminal").
//!
//! [`SessionModel`] holds exactly the lines the user has seen, oldest first,
//! and nothing else: no stdin, no stdout, no socket, no child process. One
//! [`SessionModel::handle_line`] call consumes one line of REPL input and
//! appends whatever the line produces to `out`:
//!
//! * `exit` / `quit` (the WHOLE input, exactly one word) end the REPL locally:
//!   [`SessionModel::handle_line`] answers `false` and NOTHING is appended and
//!   NOTHING is run. The end of the REPL never sends `shutdown` (D9: an
//!   interface leaving never ends the daemon; the idle timeout of
//!   `architecture.md` ("Daemon transport and discovery") does), and the
//!   `shutdown` VERB exists for the user
//!   who wants to end the daemon.
//! * an empty or whitespace-only line does nothing and answers `true`.
//! * every other line is the verb plus its arguments, parsed by
//!   [`cli::args::parse_verb`] — the exact verb table of D1 the CLI uses, and
//!   the only verb table that exists. A usage error appends what the user broke
//!   (`UsageError::text`) followed by the whole usage table of
//!   `args::usage_text`, one entry per line, and the REPL keeps running.
//! * a typed command runs through the [`CommandRunner`] seam: every event the
//!   daemon sent is rendered by `cli::render::render_event` (D4 — the TUI does
//!   NOT re-render events, it reuses the CLI renderer) and appended as ONE
//!   entry; then the end of the session appends the typed [`cli::session::Outcome`]:
//!   a terminal `result`/`cancelled` or an `error` needs no extra line (the
//!   `error` event was already rendered by the event half), a `shutdown`
//!   answered by the CLOSED stream appends the `ended:` line the plan's status
//!   list has no room for ([`cli::session::Outcome::Ended`] exists precisely
//!   because that command has no terminal event), and a lost connection
//!   appends `lost: <text>` (the REPL in `main` re-opens the session before the
//!   next command — `architecture.md`, "Risks and Technical Debts" ("the
//!   interface restarts a daemon transparently").
//!
//! The interface of this module is the seam AND the words: [`CommandRunner`]
//! takes the command by VALUE because `proto`'s frames are not `Clone` and
//! `cli::session::Client::run` consumes its command — the plan's
//! `&proto::Command` sketch cannot be met against the committed client.
//! The seam is SPLIT (T4, D4-A): [`CommandRunner::start`] accepts ONE command
//! and answers at once, [`CommandRunner::poll`] hands out the session's
//! activity as it arrived — each piece one [`Activity`] at a time, never
//! blocking a caller that asks whether anything is ready. [`SessionModel`]
//! consumes the whole activity of one command through
//! [`SessionModel::handle_line`] (start, then pump until the outcome), while
//! the live TUI flushes through [`SessionModel::start_line`] and applies
//! activity as it arrives — the de-blocking of the key handler is the
//! binary's, the worker thread lives ONLY in `main`, this seam is a plain
//! trait with no threads in it. Quoting is NOT supported: [`split_words`]
//! splits on whitespace, which is the documented limitation of a plain-terminal
//! REPL without a parser.

use cli::session::Outcome;
use proto::command::Command;
use proto::event::Event;

/// The seam between the screen model and the daemon: whoever runs the typed
/// command in the background and hands its activity out one piece at a time.
/// `main` implements this over [`cli::session::Client`] ON A WORKER THREAD
/// (D4-A — the client is MOVED to the thread, never shared, and re-opened
/// when the session was lost), and the tests script a whole session through
/// a fake that releases one scripted piece per poll.
///
/// The command is OWNED, exactly as `cli::session::Client::run` owns it:
/// `proto`'s frames carry no `Clone`, so a reference could not become a frame
/// anyway.
pub trait CommandRunner {
    /// Accept the ONE command; the answer returns at once and the session's
    /// activity arrives through [`CommandRunner::poll`]. TWO commands never
    /// overlap: a start while one is in flight is refused
    /// ([`TuiError`]) — the UI ignores new submits while working.
    fn start(&mut self, command: Command) -> Result<(), TuiError>;

    /// The NEXT piece of activity, [`None`] when nothing is ready right now
    /// (this never blocks). Every command ends with exactly one
    /// [`Activity::Outcome`], the same typed end [`cli::session`] reports.
    fn poll(&mut self) -> Option<Activity>;
}

/// One piece of a running command's activity: an event the daemon sent, or
/// the terminal outcome of the command (the outcome of every kind, the lost
/// and ended lines included, is the model's to show).
#[derive(Debug)]
pub enum Activity {
    /// One event of the session, in the order the daemon wrote it, the
    /// terminal event included.
    Event(Event),
    /// The end of the command: the same [`Outcome`] the blocking session
    /// client answers, and the LAST activity of that command.
    Outcome(Outcome),
}

/// Why a [`CommandRunner::start`] refused: the text says what the user (or
/// the screen) should know; the UI shows it as a `lost:` line exactly like a
/// lost session.
#[derive(Debug)]
pub struct TuiError {
    /// The reason, already in the interface's own words.
    pub text: String,
}

impl TuiError {
    /// The refusal with the given text.
    pub fn new(text: &str) -> TuiError {
        return TuiError {
            text: text.to_string(),
        };
    }
}

/// What [`SessionModel::start_line`] made of one input line, before any of
/// its activity arrived: the screen's busy state is the CALLER's to record
/// on [`LineDisposition::Started`] and to clear on the outcome.
#[derive(Debug, PartialEq, Eq)]
pub enum LineDisposition {
    /// Nothing runs: the line was empty, or a usage error was already
    /// appended to `out`.
    Handled,
    /// The runner accepted the command: its activity arrives through
    /// [`CommandRunner::poll`].
    Started,
    /// The local `exit` / `quit` (D9): the interface ends, nothing ran.
    Break,
}

/// The screen of the REPL: the lines shown to the user, oldest first.
///
/// One ENTRY per event, as [`cli::render::render_event`] produced it — the
/// analyze result is the one multi-line text and stays ONE entry then (the
/// REPL prints it with one `println!`, which carries the embedded newlines);
/// the scripted tests assert `out` entry by entry.
#[derive(Debug)]
pub struct SessionModel {
    /// Everything the user has been shown, one entry per printed chunk.
    pub out: Vec<String>,
}

impl SessionModel {
    /// Consume one line of REPL input. `true` keeps the REPL running, `false`
    /// ends it (the local `exit` / `quit`, and only those: no protocol frame
    /// goes out — D9). Over the SPLIT seam this is the BLOCKING shape of the
    /// REPL: [`SessionModel::start_line`] and then a pump that waits (with a
    /// bounded sleep between empty polls) until the command's
    /// [`Activity::Outcome`] — the REPL fallback prints each entry exactly
    /// once, so the whole command has to be over before the next line is
    /// read; the live TUI path uses the split halves instead and never
    /// blocks the screen.
    pub fn handle_line(&mut self, line: &str, runner: &mut dyn CommandRunner) -> bool {
        match self.start_line(line, runner) {
            LineDisposition::Break => false,
            LineDisposition::Handled => true,
            LineDisposition::Started => {
                self.pump_until_outcome(runner);
                true
            }
        }
    }

    /// The PARSE half of [`SessionModel::handle_line`]: the local rules and
    /// the verb table, and — for every real command — exactly one
    /// [`CommandRunner::start`]. Nothing is pumped: the caller either pumps
    /// to the end (the REPL) or applies activity as it arrives (the live
    /// TUI), recording the busy state on [`LineDisposition::Started`]. A
    /// refused start (a runner that could not take the command) appends the
    /// `lost:` line the REPL appends for a lost session and answers
    /// [`LineDisposition::Handled`].
    pub fn start_line(&mut self, line: &str, runner: &mut dyn CommandRunner) -> LineDisposition {
        let words = split_words(line);
        if words.is_empty() {
            // An empty line is no command and no complaint.
            return LineDisposition::Handled;
        }
        if words.len() == 1 && (words[0] == "exit" || words[0] == "quit") {
            // Local end of the REPL: NOTHING was run, NOTHING is appended, and
            // `shutdown` is NOT sent (D9). A bare word `exit`/`quit` with any
            // argument stays in the verb table's reach, which answers
            // "unknown command: exit" — the strict spelling pins that an
            // argument the model silently dropped was never intended.
            return LineDisposition::Break;
        }
        match cli::args::parse_verb(&words) {
            Err(reason) => {
                // The same reading the CLI gives a bad line (name what broke,
                // then the whole table), but the REPL lives on to read another
                // line instead of exiting 2.
                self.out.push(reason.text());
                for usage_line in cli::args::usage_text().lines() {
                    self.out.push(usage_line.to_string());
                }
                return LineDisposition::Handled;
            }
            Ok(command) => match runner.start(command) {
                Err(reason) => {
                    self.out.push(format!("lost: {}", reason.text));
                    return LineDisposition::Handled;
                }
                Ok(()) => return LineDisposition::Started,
            },
        }
    }

    /// The BLOCKING half of [`SessionModel::handle_line`]: apply activity from
    /// [`CommandRunner::poll`] — one event rendered per entry, the outcome
    /// appended after them — until the command's [`Activity::Outcome`]. An
    /// empty poll is the worker still reading the socket: the wait is a
    /// bounded sleep, never a spin.
    pub fn pump_until_outcome(&mut self, runner: &mut dyn CommandRunner) {
        loop {
            match runner.poll() {
                None => {
                    std::thread::sleep(std::time::Duration::from_millis(PUMP_POLL_SLEEP_MS));
                }
                Some(activity) => {
                    if self.apply_activity(activity) {
                        return;
                    }
                }
            }
        }
    }

    /// Apply ONE piece of activity to the screen model: an event renders
    /// through the CLI renderer as ONE entry (D4 — the TUI does NOT re-render
    /// events, it reuses the CLI renderer), the outcome appends the typed end
    /// line exactly once and answers `true` (the caller clears its busy state
    /// on that answer). `apply_activity` is the fold the live TUI drives with
    /// the SAME entries in the SAME order the blocking pump produces.
    pub fn apply_activity(&mut self, activity: Activity) -> bool {
        let out = &mut self.out;
        match activity {
            Activity::Event(event) => {
                out.push(cli::render::render_event(&event));
                return false;
            }
            Activity::Outcome(outcome) => {
                match outcome {
                    // The terminal event of a `result`/`cancelled` and an
                    // `error` event arrived as an activity already: the
                    // rendered line IS the status line.
                    Outcome::Done(_event) | Outcome::Error(_event) => {}
                    // `shutdown`: the closed stream was the answer, with no
                    // event to render (`core-protocol.md`, "Shutdown"); the
                    // plan's
                    // status list has no variant for it, so this line names it.
                    Outcome::Ended => {
                        out.push(String::from("ended: daemon shut down"));
                    }
                    // The REPL's `main` re-opens the session before the NEXT
                    // command (`architecture.md`, "Risks and Technical
                    // Debts"); this line only says what
                    // happened since the last one.
                    Outcome::Lost(reason) => {
                        out.push(format!("lost: {reason}"));
                    }
                }
                return true;
            }
        }
    }
}

/// The words of one input line: whitespace-separated, NO quoting and no escape
/// (the documented limitation of the plain-terminal REPL: a path with a space
/// in it is not writable here).
pub fn split_words(line: &str) -> Vec<String> {
    return line.split_whitespace().map(|one| one.to_string()).collect();
}

/// How long [`SessionModel::pump_until_outcome`] sleeps when a poll found
/// nothing ready: long enough to spare the CPU, short enough that the REPL
/// never notices the wait.
const PUMP_POLL_SLEEP_MS: u64 = 2;

/// A local screen command of the TUI (T10, D20): a token the shell answers by
/// CHANGING SCREEN instead of by sending a command — the twin of the
/// `quit`/`exit` local end, with the same interception point BEFORE
/// [`cli::args::parse_verb`]. `assign-categories` is the CLI's own verb (T8):
/// the wire command table has no row for it and `parse_verb` refuses it
/// (`UsageError::UnknownVerb`), so a TUI that let the line through the verb
/// table would only ever show "unknown command: assign-categories".
#[derive(Debug, PartialEq, Eq)]
pub enum ScreenCommand {
    /// Open the category-assignment screen (`app::Mode::Assign`): the caller
    /// ALWAYS fetches the two listing tables on OPEN (T10's stale rule) and
    /// enters the mode with them.
    Assign,
}

/// The word(s) of one flushed input line that name a [`ScreenCommand`]: the
/// WHOLE line must be exactly the token (one word, no arguments — the CLI's
/// own verb takes none either, T8), never a prefix or a longer line, or the
/// answer is `None` and the line belongs to the verb table.
pub fn local_screen_command(words: &[String]) -> Option<ScreenCommand> {
    if words.len() == 1 && words[0] == ASSIGN_CATEGORIES_TOKEN {
        return Some(ScreenCommand::Assign);
    }
    return None;
}

/// The token [`local_screen_command`] answers locally: the exact spelling of
/// the CLI's prompt verb (the private `cli::args::ASSIGN_CATEGORIES_VERB`;
/// same word, no alias, D1).
const ASSIGN_CATEGORIES_TOKEN: &str = "assign-categories";

// ----------------------------------------------------------------------------
// The model's OWN tests (the scripted-session pins live in `tui_lifecycle`);
// T10 adds the local screen token next to the local ends.
// ----------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t10_local_screen_command_answers_the_exact_token_only() {
        let words = |words: &[&str]| -> Vec<String> {
            return words.iter().map(|one| (*one).to_string()).collect();
        };
        assert_eq!(
            local_screen_command(&words(&["assign-categories"])),
            Some(ScreenCommand::Assign)
        );
        // No arguments, no longer lines: the verb table's reach starts where
        // the local token stops.
        assert_eq!(local_screen_command(&Vec::new()), None);
        assert_eq!(
            local_screen_command(&words(&["assign-categories", "--year=2024"])),
            None
        );
        assert_eq!(local_screen_command(&words(&["assign-category"])), None);
        assert_eq!(
            local_screen_command(&words(&["assign-categories-extra"])),
            None
        );
        assert_eq!(local_screen_command(&words(&["quit"])), None);
    }
}
