//! The plain-terminal UI of phin — plan item 6.4: a REPL whose model is the
//! screen, testable without a terminal (`plan.md:296-298`: "the TUI reuses the
//! CLI event renderer; scripted session yields expected screen model (test the
//! renderer, not the terminal)").
//!
//! The split follows `doc/architecture/architecture.md`, "White Box User
//! Interface" ("terminal UI, same"): the model maps typed commands to the
//! daemon and events to the lines
//! the user sees, and `main` is the thin REPL over stdin and stdout.
//! [`model::SessionModel`] knows NOTHING about stdin, stdout, sockets or
//! processes: it consumes a line of input through a [`model::CommandRunner`]
//! seam and appends text to its `out`, which is what lets
//! `tests/tui_lifecycle.rs` script a whole session against a fake runner and
//! assert the exact screen model.
//!
//! What the TUI is NOT: it is no second interface implementation. Every piece
//! of knowledge it uses is inherited (D4, and `architecture.md` ("User
//! Interface (black box)")): the verbs are `cli::args`, the event texts
//! are `cli::render`, the session is
//! `cli::session`, the frames are `proto`. The TUI owns no financial logic and
//! no protocol of its own — only the REPL loop and the two global startup
//! flags of D11.

pub mod model;
