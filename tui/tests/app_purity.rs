// ============================================================================
// T9 — the headless gate of the TUI app module, the MIRROR of the GUI's
// `model_headless` toolkit gate (`gui/tests/model_headless.rs`): the source
// of `tui/src/app.rs` itself is the fact this test pins. The app state and
// its render function are testable without a terminal because the module
// reaches for NO terminal-event crate and NO I/O of its own — the key-event
// translation and the streams live in `main` alone.
// ============================================================================

#[test]
fn app_module_imports_no_terminal_crate_and_no_streams() {
    // The forbidden substrings are checked against the WHOLE source, comments
    // included: the module may not even DOCUMENT a terminal-crate import, the
    // contract is that the word never appears because the dependency never
    // enters. `stdin` / `stdout` are the streams of the BINARY (`main`),
    // never this module's.
    let source = match std::fs::read_to_string("src/app.rs") {
        Ok(text) => text,
        Err(_reason) => match std::fs::read_to_string("tui/src/app.rs") {
            Ok(text) => text,
            Err(_other) => {
                panic!("cannot read tui/src/app.rs to check its hygiene");
            }
        },
    };
    for forbidden in ["crossterm", "stdin", "stdout"] {
        assert!(
            !source.contains(forbidden),
            "the app module must not reach for {forbidden}: the headless gate of T9"
        );
    }
}
