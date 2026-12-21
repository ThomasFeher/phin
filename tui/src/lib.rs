//! The plain terminal UI of phin — plan item 6.4 and task T9 (D27): the
//! interface is a REAL terminal UI (a ratatui two-pane shell: the log plus
//! the `phin>` command line), and its pieces are testable without a
//! terminal (`plan.md:296-298`: "the TUI reuses the CLI event renderer;
//! scripted session yields expected screen model (test the renderer, not
//! the terminal)").
//!
//! The split follows `doc/architecture/architecture.md`, "White Box User
//! Interface" ("terminal UI, same"): the model maps typed commands to the
//! daemon and events to the lines
//! the user sees, and `main` is the thin shell over the terminal crate and
//! the two panes.
//! [`model::SessionModel`] knows NOTHING about stdin, stdout, sockets or
//! processes: it consumes a line of input through a [`model::CommandRunner`]
//! seam and appends text to its `out`, which is what lets
//! `tests/tui_lifecycle.rs` script a whole session against a fake runner and
//! assert the exact screen model. [`app::TuiApp`] is the same trick for the
//! screen state: pure state plus a pure render function asserted against
//! ratatui's `TestBackend` (`tui/tests/app_purity.rs` gates its
//! headlessness the way the GUI's `model_headless` gates its model).
//!
//! The TTY gate (T9's pinned compatibility story): the binary starts the
//! real TUI only when BOTH its standard input and its standard output are
//! terminals; a piped or scripted stdin (and any non-terminal stdout) keeps
//! the LEGACY line REPL of 6.4 — one line in, printed entries out — so the
//! scripted real-process test of `tui_lifecycle.rs` remains the
//! compatibility net of the fallback, unchanged.
//!
//! What the TUI is NOT: it is no second interface implementation. Every
//! piece of knowledge it uses is inherited (D4, and `architecture.md` ("User
//! Interface (black box)")): the verbs are `cli::args`, the event texts
//! are `cli::render`, the session is
//! `cli::session`, the frames are `proto`. The TUI owns no financial logic
//! and no protocol of its own — only the REPL loop, the two-pane shell, and
//! the two global startup flags of D11.

pub mod app;
pub mod model;
