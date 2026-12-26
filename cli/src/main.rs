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

use std::io::IsTerminal;
use std::io::Write;

use cli::args;
use cli::assign;
use cli::render;
use cli::session;
use indicatif::ProgressBar;
use indicatif::ProgressStyle;
use proto::event::Event;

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
            // The display gate (T4, D7-A): the stderr bar is shown ONLY
            // when BOTH streams are real terminals AND TERM is usable. A
            // pipe, a file, a redirect, or TERM unset/empty/`dumb` keeps
            // today's progress LINES — the piped contract stays
            // byte-identical, and a terminal that cannot redraw a bar is
            // never left with neither bar nor lines. The assign prompt
            // above never reaches here (D7=A: its rendering is untouched).
            let display = progress_display(
                std::io::stdout().is_terminal(),
                std::io::stderr().is_terminal(),
                term_is_usable(std::env::var("TERM").ok().as_deref()),
            );
            // The bar itself: created LAZILY on the first usable Progress
            // frame, so a command that never sends one never shows a bar —
            // the CLI has no indeterminate spinner (the pinned difference
            // from the GUI).
            let mut cli_bar: Option<ProgressBar> = None;
            let outcome = client.run(command, &mut |event| {
                match event {
                    Event::Progress(cmd, done, total, file, unit) => {
                        match display {
                            ProgressDisplay::Bar => {
                                // In Bar mode a progress event NEVER prints
                                // a line: the bar IS the progress. A frame
                                // with no total (total <= 0) carries no
                                // fraction and is dropped — no bar is
                                // created or moved for it.
                                if *total > 0 {
                                    let (pos, len) = bar_position(*done, *total);
                                    let label =
                                        render::render_progress(cmd, *done, *total, file, unit);
                                    if cli_bar.is_none() {
                                        let bar = ProgressBar::new(len);
                                        bar.set_style(
                                            ProgressStyle::with_template(CLI_BAR_TEMPLATE)
                                                .expect("constant template"),
                                        );
                                        cli_bar = Some(bar);
                                    }
                                    if let Some(bar) = cli_bar.as_ref() {
                                        // Every frame resets length AND
                                        // position: a phase is independent
                                        // of every other phase (download ->
                                        // scoring), so no monotonicity is
                                        // assumed.
                                        bar.set_length(len);
                                        bar.set_message(label);
                                        bar.set_position(pos);
                                    }
                                }
                            }
                            ProgressDisplay::Lines => {
                                println!("{}", render::render_event(event));
                                // D9-A of the issue-#21 plan: the per-event
                                // flush is made EXPLICIT even though Rust's
                                // `Stdout` is a `LineWriter` and the
                                // pipe-buffering premise of the issue was
                                // REFUTED — the live delivery of progress
                                // lines to a pipe is pinned by the cli
                                // lifecycle test, and this is the statement
                                // of the spec line "flushed per event (also
                                // when stdout is a pipe)". A flush FAILURE
                                // is swallowed, NOT fatal: a closed pipe
                                // makes the NEXT `println!` panic exactly as
                                // today's failure path does, and the exit
                                // path below flushes once more.
                                match std::io::stdout().flush() {
                                    Err(_reason) => {}
                                    Ok(_) => {}
                                }
                            }
                        }
                    }
                    Event::Result(..) | Event::Cancelled(..) | Event::Error(..) => {
                        // The terminal event: the bar is TAKEN and cleared
                        // FIRST (finish_and_clear), then the event prints
                        // exactly as it does today — the cleared bar never
                        // sits under the result line.
                        if let Some(bar) = cli_bar.take() {
                            bar.finish_and_clear();
                        }
                        println!("{}", render::render_event(event));
                        // The same per-event flush as above (D9-A), unchanged.
                        match std::io::stdout().flush() {
                            Err(_reason) => {}
                            Ok(_) => {}
                        }
                    }
                    _other => {
                        // Every other event (hello, log): with a bar on
                        // screen the line is printed through `suspend`,
                        // which hides the bar, prints, and redraws it; the
                        // `Lines` mode never creates a bar, so its path is
                        // today's, verbatim.
                        match cli_bar.as_ref() {
                            Some(bar) => {
                                bar.suspend(|| {
                                    println!("{}", render::render_event(event));
                                    match std::io::stdout().flush() {
                                        Err(_reason) => {}
                                        Ok(_) => {}
                                    }
                                });
                            }
                            None => {
                                println!("{}", render::render_event(event));
                                match std::io::stdout().flush() {
                                    Err(_reason) => {}
                                    Ok(_) => {}
                                }
                            }
                        }
                    }
                }
            });
            // `Lost` and `Ended` carry NO terminal event, so the closure
            // above never sees one for them: this is the ONLY clear path
            // for those two outcomes, and it runs BEFORE the Lost reason
            // prints.
            if let Some(bar) = cli_bar.take() {
                bar.finish_and_clear();
            }
            let _ = std::io::stderr().flush();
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

/// The one display a progress event can take (T4, D7-A): the interactive
/// stderr BAR, or today's LINES.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProgressDisplay {
    /// The indicatif bar on stderr: progress frames feed the bar and never
    /// print a line.
    Bar,
    /// Progress prints one line per event, exactly as every interface did
    /// before the bar existed.
    Lines,
}

/// The display gate of D7-A: the bar is shown ONLY when stdout AND stderr
/// are BOTH real terminals AND TERM is usable. Anything less — a pipe, a
/// file, a redirect, TERM unset/empty/`dumb` — is [`ProgressDisplay::Lines`].
fn progress_display(stdout_tty: bool, stderr_tty: bool, term_ok: bool) -> ProgressDisplay {
    if stdout_tty && stderr_tty && term_ok {
        return ProgressDisplay::Bar;
    }
    return ProgressDisplay::Lines;
}

/// Whether a TERM value is worth a bar: unset or empty means the terminal's
/// capabilities are unknown, and `dumb` is a terminal that cannot redraw —
/// indicatif would hide the bar on both, and the gate must not strand the
/// user with neither bar nor lines.
fn term_is_usable(term: Option<&str>) -> bool {
    match term {
        Some(value) => {
            return !value.is_empty() && value != "dumb";
        }
        None => {
            return false;
        }
    }
}

/// The (position, length) of one Progress frame for the bar: a frame with
/// no total (total <= 0) carries no fraction and gets (0, 0) — no bar is
/// created for it — and `done` is clamped into 0..=total, so a phase that
/// overshoots shows 100% and a negative counter shows 0, never a panic.
fn bar_position(done: i64, total: i64) -> (u64, u64) {
    if total <= 0 {
        return (0, 0);
    }
    let clamped = if done < 0 {
        0
    } else if done > total {
        total
    } else {
        done
    };
    return (clamped as u64, total as u64);
}

/// The bar's template (D3-A): the percentage, then the pinned
/// [`cli::render::render_progress`] line as the message, then the bar.
const CLI_BAR_TEMPLATE: &str = "{percent}% {msg} {wide_bar}";

// ============================================================================
// Tests — T4
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_display_truth_table() {
        // D7-A: the bar needs ALL THREE — both streams and a usable TERM;
        // every single missing one falls back to today's lines.
        assert_eq!(progress_display(true, true, true), ProgressDisplay::Bar);
        assert_eq!(progress_display(true, true, false), ProgressDisplay::Lines);
        assert_eq!(progress_display(true, false, true), ProgressDisplay::Lines);
        assert_eq!(progress_display(false, true, true), ProgressDisplay::Lines);
        assert_eq!(
            progress_display(false, false, false),
            ProgressDisplay::Lines
        );
    }

    #[test]
    fn term_is_usable_cases() {
        assert!(!term_is_usable(None));
        assert!(!term_is_usable(Some("")));
        assert!(!term_is_usable(Some("dumb")));
        assert!(term_is_usable(Some("xterm-256color")));
    }

    #[test]
    fn bar_position_cases() {
        assert_eq!(bar_position(12, 30), (12, 30));
        assert_eq!(bar_position(30, 30), (30, 30));
        assert_eq!(bar_position(35, 30), (30, 30));
        assert_eq!(bar_position(-1, 30), (0, 30));
        assert_eq!(bar_position(5, 0), (0, 0));
        assert_eq!(bar_position(5, -2), (0, 0));
    }
}
