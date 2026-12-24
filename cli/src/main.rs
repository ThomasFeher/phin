//! The phin command-line client — plan item 6.1b, the runnable half of the
//! interface flow of `doc/architecture/architecture.md`, "Interface start-up
//! (connect or spawn)".
//!
//! `main` does what the three interface mains (this one, `tui`, `gui`) all do,
//! and nothing else: read the command line ([`cli::args::parse_invocation`],
//! the table of D1 and D2), open or reuse the daemon of the data directory
//! ([`cli::session::Client`]), send the ONE command, print every event
//! ([`cli::render::render_event`], shared with the TUI and the GUI by D4), and
//! choose the exit code of D3.
//!
//! The exit-code table (D3):
//!
//! * `0` — the terminal event was a `result` or a `cancelled`;
//! * `1` — the terminal event was an `error`, or the session was impossible or
//!   broke (no lock and no daemon reachable, a `--core-executable` that is not
//!   there, a connection that ended without answering);
//! * `2` — the command line is not a command at all (usage).
//!
//! Nothing here writes a store file: the client writes ONLY the socket, and
//! `state/core.lock` is left alone by every interface (D9) — exiting the client
//! never shuts the daemon down. The `shutdown` verb exists because the protocol
//! has it, and the user has to ask for it.

use std::io::Write;

use cli::args;
use cli::assign;
use cli::render;
use cli::session;

fn main() {
    // The words of the command line, the program name excluded: D2's default
    // core executable is the sibling of THIS program, which `parse_invocation`
    // reads from the process, not from these words.
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let invocation = match args::parse_invocation(&argv) {
        Err(reason) => {
            // 2: a usage error is the user's command line, so the whole verb
            // table goes to stderr with what exactly is wrong.
            eprintln!("phin: {}", reason.text());
            eprint!("{}", args::usage_text());
            std::process::exit(2);
        }
        Ok(held) => held,
    };
    let mut client =
        match session::Client::open(&invocation.data_dir, invocation.core_executable.as_str()) {
            Err(reason) => {
                // 1: the session never started, so NOTHING was printed on stdout —
                // the failure names the configured address, which is what the user
                // can act on (`architecture.md`, "Interface start-up (connect
                // or spawn)").
                eprintln!("phin: {reason}");
                std::process::exit(1);
            }
            Ok(held) => held,
        };
    match invocation.verb {
        // D20 (issue #16): the interactive prompt is CLIENT-SIDE — a loop over
        // plain listing, add and override commands — so it is dispatched here,
        // BEFORE the generic command send, and never becomes a frame. The
        // refresh commands are the two listings; either failing is the error
        // path of D3 (print, exit 1); the prompt loop's own command errors
        // were printed by `assign` and never abort it.
        args::Verb::AssignCategories => {
            match assign::assign_interactive(&mut client, &mut std::io::stdout()) {
                Err(reason) => {
                    eprintln!("phin: {reason}");
                    match std::io::stdout().flush() {
                        Err(_reason) => {}
                        Ok(_) => {}
                    }
                    std::process::exit(1);
                }
                Ok(summary) => {
                    println!(
                        "assign-categories: assigned {assigned}, skipped {skipped}, total {total}",
                        assigned = summary.assigned,
                        skipped = summary.skipped,
                        total = summary.total
                    );
                    match std::io::stdout().flush() {
                        Err(_reason) => {}
                        Ok(_) => {}
                    }
                    std::process::exit(0);
                }
            }
        }
        args::Verb::Command(command) => {
            let outcome = client.run(command, &mut |event| {
                println!("{}", render::render_event(event));
                // D9-A of the issue-#21 plan: the per-event flush is made
                // EXPLICIT even though Rust's `Stdout` is a `LineWriter` and
                // the pipe-buffering premise of the issue was REFUTED — the
                // live delivery of progress lines to a pipe is pinned by the
                // cli lifecycle test, and this is the statement of the spec
                // line "flushed per event (also when stdout is a pipe)". A
                // flush FAILURE is swallowed, NOT fatal: a closed pipe makes
                // the NEXT `println!` panic exactly as today's failure path
                // does, and the exit path below flushes once more.
                match std::io::stdout().flush() {
                    Err(_reason) => {}
                    Ok(_) => {}
                }
            });
            match &outcome {
                session::Outcome::Lost(reason) => {
                    // The events already printed stay on stdout; this says why the
                    // answer is not the whole answer.
                    eprintln!("phin: {reason}");
                }
                _ => {}
            }
            match std::io::stdout().flush() {
                Err(_reason) => {}
                Ok(_) => {}
            }
            std::process::exit(session::exit_code(&outcome));
        }
    }
}
