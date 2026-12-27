# Important files

* `doc/architecture/architecture.md`: architecture documentation
    * adhere to that at all time
    * if changes are necessary ask the user
    * keep up to date at all time
* `doc/architecture/core-protocol.md`, `doc/architecture/plugin-protocol.md`, `doc/architecture/data-files.md`: interface documentation (part of the architecture, source of truth for the protocols and the data files)

# Formatting

* All Rust in this workspace is formatted with `rustfmt` (default settings, edition 2024). Run `cargo fmt --all` before committing; `cargo fmt --all -- --check` must be clean.
* Keep reformatting in its own commit, separate from task changes.
* Run `cargo test --workspace` **serially** — never two cargo-test invocations at once: daemon lifecycle and plugin-contract tests race on shared daemon/scratch fixtures (observed false `plugin_contract` failures).

# Concurrency

* `cli::session::Client` is not `Send` (its `transport::Connection` holds an `Rc` clock). Any thread that uses a client must create/own it on itself and communicate via channels — see the tui/gui worker pattern (issue #21).

# Plan documents

* Commit `.agents/plans/` plan documents with the implementation.
