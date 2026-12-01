//! The reusable half of the phin command-line client — plan item 6.1a: the
//! argument table and the event renderer that the CLI `main` (6.1b), the TUI
//! (6.4) and the GUI (6.5) share.
//!
//! This library opens no socket, spawns no process, and writes no file: the
//! only environment it reads is the current directory and the location of its
//! own executable, which is what the [`args`] defaults of D2 for `--data-dir`
//! and `--core-executable` need, and it reads no clock. [`args`] turns the
//! words of a command line into a typed [`proto::command::Command`]
//! plus the two global flags every interface accepts; [`render`] turns a typed
//! [`proto::event::Event`] into the text a human reads. The I/O — connecting to
//! or spawning the daemon, writing the frames, choosing the exit code — is the
//! `main` of the `cli` package and of `tui` and `gui`, which depend on this
//! package (planning decision D4: "the TUI reuses the CLI event renderer").
//!
//! The vocabulary is pinned by planning decision D1: the CLI verbs are exactly
//! the protocol command names of `doc/architecture/core-protocol.md` in
//! kebab-case, and no name is invented or aliased on top of them.

pub mod args;
pub mod render;
