//! phin graphical UI — plan item 6.5, the model/view split that makes the
//! window testable WITHOUT a window (plan.md:300): [`model`] is the headless
//! half (no window toolkit, no I/O — pinned by `tests/model_headless.rs`),
//! [`view`] is the thin draw over it, and `src/main.rs` is the thin toolkit
//! entry that owns the ONE [`cli::session::Client`] of the process.

pub mod browser;
pub mod graph;
pub mod model;
pub mod view;
