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
//! Quoting is NOT supported: [`split_words`] splits on whitespace, which is
//! the documented limitation of a plain-terminal REPL without a parser.

use cli::session::Outcome;
use proto::command::Command;
use proto::event::Event;

/// The seam between the screen model and the daemon: whoever runs the typed
/// command and reports how it ended. `main` implements this over
/// [`cli::session::Client`] (re-opening it when the session was lost), and the
/// tests script a whole session through a fake.
///
/// The command is OWNED, exactly as `cli::session::Client::run` owns it:
/// `proto`'s frames carry no `Clone`, so a reference could not become a frame
/// anyway.
pub trait CommandRunner {
    /// Send the ONE command, handing every event of the session to `on_event`
    /// in the order the daemon wrote it, and report the terminal outcome.
    fn run(&mut self, command: Command, on_event: &mut dyn FnMut(&Event)) -> Outcome;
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
    /// goes out — D9).
    pub fn handle_line(&mut self, line: &str, runner: &mut dyn CommandRunner) -> bool {
        let words = split_words(line);
        if words.is_empty() {
            // An empty line is no command and no complaint.
            return true;
        }
        if words.len() == 1 && (words[0] == "exit" || words[0] == "quit") {
            // Local end of the REPL: NOTHING was run, NOTHING is appended, and
            // `shutdown` is NOT sent (D9). A bare word `exit`/`quit` with any
            // argument stays in the verb table's reach, which answers
            // "unknown command: exit" — the strict spelling pins that an
            // argument the model silently dropped was never intended.
            return false;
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
                return true;
            }
            Ok(command) => {
                let out = &mut self.out;
                let outcome = runner.run(command, &mut |event| {
                    out.push(cli::render::render_event(event));
                });
                match outcome {
                    // The terminal event of a `result`/`cancelled` and an
                    // `error` event were handed to `on_event` already: the
                    // rendered line IS the status line.
                    Outcome::Done(_event) | Outcome::Error(_event) => {}
                    // `shutdown`: the closed stream was the answer, with no
                    // event to render (`core-protocol.md`, "Shutdown"); the
                    // plan's
                    // status list has no variant for it, so this line names it.
                    Outcome::Ended => {
                        self.out.push(String::from("ended: daemon shut down"));
                    }
                    // The REPL's `main` re-opens the session before the NEXT
                    // command (`architecture.md`, "Risks and Technical
                    // Debts"); this line only says what
                    // happened since the last one.
                    Outcome::Lost(reason) => {
                        self.out.push(format!("lost: {reason}"));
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
