// ============================================================================
// Plan item 6.4 — THE TUI SCREEN MODEL, SCRIPTED (and, at the end, one real
// process of it).
//
// "Test the renderer, not the terminal" (plan.md:298): the acceptance of this
// task is the SCRIPTED session of `tui::model::SessionModel` against a FAKE
// `CommandRunner`: an import session whose events are decoded from the doc's
// own example lines (`doc/architecture/core-protocol.md`, exactly like the
// `cli` render tests read them) must yield the exact expected screen model in
// `SessionModel::out`. The fake feeds events to `on_event` the way
// `cli::session::Client::run` does — the terminal event INCLUDED — so the
// model is tested against the real event contract, not an invention.
//
// The local-quit rule (D9), the usage-and-stay-alive rule, the reopen-on-lost
// rule (the model half: the next command runs and shows after a `lost:` line;
// the session half is the `Daemon` runner in `main`, pinned end-to-end by the
// process test's shutdown) and the no-quoting word split are pinned here too.
//
// The process test at the end is the T2 harness pattern applied to the TUI
// binary: a scratch data dir below the MODULE-PRIVATE parent
// `test-scratch-tui-lifecycle` with a `p<pid>` process segment (GitHub issue
// #11), a `phin.toml` naming an OS-probed FREE port and a 30-second idle
// timeout as the backstop of a failed test, the READ-ONLY `testdata/` fixture
// directory only ever named as an absolute import path, and a `shutdown`
// through the REPL as the ONE way the test ends its daemon (D9: nothing else
// an interface does removes a lock).
// ============================================================================

use std::path::PathBuf;

use cli::session::Outcome;
use proto::codec::Message;
use proto::codec::decode_line;
use proto::command::Command;
use proto::event::Event;
use tui::model::CommandRunner;
use tui::model::SessionModel;
use tui::model::split_words;

// ----------------------------------------------------------------------------
// The fake runner: script the session the daemon would have had.
// ----------------------------------------------------------------------------

/// One scripted command: the events the daemon sent (doc example lines, the
/// LAST is the terminal one), or the closed stream of a `shutdown`.
enum Step {
    /// A terminal `result`: the event lines, the last decoded event IS the
    /// terminal event the outcome carries.
    Done(Vec<String>),
    /// A terminal `error` event, same shape.
    Error(Vec<String>),
    /// Events until the connection broke, then the lost text.
    Lost(String, Vec<String>),
    /// `shutdown`: the closed stream, with NO event at all
    /// (`core-protocol.md`, "Shutdown").
    Ended,
}

/// The scripted `CommandRunner`: hands every scripted event to `on_event`
/// exactly as `cli::session::Client::run` does (the terminal event included),
/// then answers the scripted outcome, one script entry per call.
struct FakeRunner {
    script: Vec<Step>,
    /// How many commands the model sent; the counters of every "nothing ran"
    /// assertion.
    calls: usize,
}

impl FakeRunner {
    fn new(script: Vec<Step>) -> FakeRunner {
        return FakeRunner {
            script: script,
            calls: 0,
        };
    }
}

impl CommandRunner for FakeRunner {
    fn run(&mut self, _command: Command, on_event: &mut dyn FnMut(&Event)) -> Outcome {
        if self.calls >= self.script.len() {
            return Outcome::Lost("the fake runner's script ran out".to_string());
        }
        let step = &self.script[self.calls];
        self.calls += 1;
        match step {
            Step::Done(lines) => {
                let terminal = feed(lines, on_event)
                    .expect("a scripted Done step needs at least the terminal event");
                return Outcome::Done(terminal);
            }
            Step::Error(lines) => {
                let terminal = feed(lines, on_event)
                    .expect("a scripted Error step needs at least the terminal event");
                return Outcome::Error(terminal);
            }
            Step::Lost(text, lines) => {
                feed(lines, on_event);
                return Outcome::Lost(text.to_string());
            }
            Step::Ended => {
                return Outcome::Ended;
            }
        }
    }
}

/// Decode every scripted line and hand it to `on_event` (all of them, the
/// terminal one included — the real client renders the terminal event too);
/// the last decoded event is returned as the `Some` for the outcome.
fn feed(lines: &[String], on_event: &mut dyn FnMut(&Event)) -> Option<Event> {
    let mut terminal: Option<Event> = None;
    for line in lines.iter() {
        let event = decode_event(line);
        on_event(&event);
        terminal = Some(event);
    }
    return terminal;
}

/// Decode one wire line into its OUTBOUND event: the doc examples are the
/// source, `proto::codec` is the reader, exactly like the `cli` render tests.
fn decode_event(line: &str) -> Event {
    match decode_line(line) {
        Err(reason) => {
            panic!(
                "the scripted line must decode: {line} — {}",
                proto::codec::error_text(&reason)
            );
        }
        Ok(Message::Inbound(command)) => {
            panic!("the scripted line is a command, not an event: {command:?}");
        }
        Ok(Message::Outbound(event)) => {
            return event;
        }
    }
}

// ----------------------------------------------------------------------------
// The doc reader: the pinned event lines come from the protocol doc, the test
// MIRRORS the doc reading of the `cli` render tests (its own copy, so no test
// depends on another package's file).
// ----------------------------------------------------------------------------

/// Read the core protocol doc from the `tui` package directory or the
/// workspace root, whichever the test binary was started from.
fn read_doc() -> String {
    match std::fs::read_to_string("../doc/architecture/core-protocol.md") {
        Ok(text) => {
            return text;
        }
        Err(_reason) => match std::fs::read_to_string("doc/architecture/core-protocol.md") {
            Ok(text) => {
                return text;
            }
            Err(_other) => {
                panic!(
                    "cannot open doc/architecture/core-protocol.md from the tui package directory or from the workspace root"
                );
            }
        },
    }
}

/// The JSON line of the fenced `test-example` block that the marker `id`
/// introduces.
fn doc_example(id: &str) -> String {
    let text = read_doc();
    let marker = format!("<!-- test-example id={id} -->");
    let mut seen_marker = false;
    let mut inside_fence = false;
    for line in text.lines() {
        if !seen_marker {
            if line.trim() == marker.as_str() {
                seen_marker = true;
            }
            continue;
        }
        if line.starts_with("```") {
            if inside_fence {
                break;
            }
            inside_fence = true;
            continue;
        }
        if inside_fence {
            return line.to_string();
        }
    }
    panic!("doc/architecture/core-protocol.md holds no fenced example for the marker id={id}");
}

/// The expected lines as owned strings.
fn owned(lines: &[&str]) -> Vec<String> {
    return lines.iter().map(|one| one.to_string()).collect();
}

// ----------------------------------------------------------------------------
// The scripted session: THE acceptance of 6.4 — the exact screen model.
// ----------------------------------------------------------------------------

#[test]
fn t5_scripted_import_session_yields_the_expected_screen_model() {
    // One `import` command, three doc-example events (progress, log, the
    // terminal result): the screen model is the rendered lines, in order, ONE
    // entry per event, and the outcome adds nothing after a `result`.
    let script = vec![Step::Done(
        [
            doc_example("core-event-progress"),
            doc_example("core-event-log"),
            doc_example("core-event-result-import"),
        ]
        .iter()
        .map(|one| one.to_string())
        .collect(),
    )];
    let mut runner = FakeRunner::new(script);
    let mut model = SessionModel { out: Vec::new() };
    if !model.handle_line("import /data/statements/2024/bank_a.pdf", &mut runner) {
        panic!("a `result` keeps the REPL running");
    }
    if runner.calls != 1 {
        panic!("the one verb must run exactly one command");
    }
    if model.out
        != owned(
            [
                "progress import 12/30 bank_a.pdf",
                "log info probe: bank_a importer supported",
                "import: added=12; annotations=3; linked=2",
            ]
            .as_slice(),
        )
    {
        panic!(
            "the expected screen model is not what the model shows: {:?}",
            model.out
        );
    }
}

#[test]
fn t5_analyze_result_is_one_entry_with_the_tables_inside_it() {
    // The out-line granularity decision: ONE entry per event, so the one
    // multi-line rendering of `render_event` (header plus table blocks) stays
    // a SINGLE entry the REPL prints once.
    let script = vec![Step::Done(
        [doc_example("core-event-result-analyze")]
            .iter()
            .map(|one| one.to_string())
            .collect(),
    )];
    let mut runner = FakeRunner::new(script);
    let mut model = SessionModel { out: Vec::new() };
    if !model.handle_line("analyze biggest-spendings --year=2024", &mut runner) {
        panic!("a `result` keeps the REPL running");
    }
    if model.out.len() != 1 {
        panic!(
            "one event is one entry, the analyze tables and all: {:?}",
            model.out
        );
    }
    if !model.out[0].contains("\n  | date | description | amount |") {
        panic!(
            "the analyze tables ride inside the one entry: {:?}",
            model.out[0]
        );
    }
}

#[test]
fn t5_error_event_needs_no_extra_status_line() {
    // The plan's status rule: an `error` outcome is already shown by the
    // rendered event; the model adds NO second line, and the REPL lives on.
    let script = vec![Step::Error(
        [doc_example("core-event-error")]
            .iter()
            .map(|one| one.to_string())
            .collect(),
    )];
    let mut runner = FakeRunner::new(script);
    let mut model = SessionModel { out: Vec::new() };
    if !model.handle_line("analyze no-such-analysis", &mut runner) {
        panic!("an `error` outcome keeps the REPL running");
    }
    if model.out != owned(["error [unknown-command] unknown command: frob"].as_slice()) {
        panic!(
            "the rendered error event is the whole status: {:?}",
            model.out
        );
    }
}

#[test]
fn t5_shutdown_shows_the_ended_line_and_the_repl_lives() {
    // `shutdown` is a VERB the user may type (the protocol has it); the closed
    // stream is its answer, the model's `ended:` line names that, and the
    // REPL keeps running (the next command opens a fresh daemon).
    let script = vec![Step::Ended];
    let mut runner = FakeRunner::new(script);
    let mut model = SessionModel { out: Vec::new() };
    if !model.handle_line("shutdown", &mut runner) {
        panic!("the shutdown VERB is not the local quit");
    }
    if model.out != owned(["ended: daemon shut down"].as_slice()) {
        panic!(
            "the ended status line is what the model shows: {:?}",
            model.out
        );
    }
}

// ----------------------------------------------------------------------------
// The local rules: quit/exit, empty lines, unknown verbs, the word split.
// ----------------------------------------------------------------------------

#[test]
fn quit_returns_false_and_nothing_runs() {
    // D9: the local end of the REPL sends NOTHING — no verb, no frame, no
    // `shutdown`. EOF (the loop in `main`) is the third local end, pinned by
    // the process test falling off the script.
    let mut runner = FakeRunner::new(Vec::<Step>::new());
    let mut model = SessionModel { out: Vec::new() };
    if model.handle_line("quit", &mut runner) {
        panic!("`quit` ends the REPL");
    }
    if model.handle_line("exit", &mut runner) {
        panic!("`exit` ends the REPL");
    }
    // Empty and whitespace-only lines do nothing and keep the REPL alive.
    if !model.handle_line("", &mut runner) {
        panic!("an empty line keeps the REPL alive");
    }
    if !model.handle_line("   \t  ", &mut runner) {
        panic!("a whitespace-only line keeps the REPL alive");
    }
    if runner.calls != 0 {
        panic!("the local ends run no command at all: {}", runner.calls);
    }
    if model.out.len() != 0 {
        panic!(
            "the local ends and the empty lines show nothing: {:?}",
            model.out
        );
    }
    // A local end with words around it is NO local end: the verb table answers.
    if !model.handle_line("exit now", &mut runner) {
        panic!("`exit now` is not a local end");
    }
    if runner.calls != 0 || model.out.is_empty() {
        panic!("the usage complaint ran no command and did show something");
    }
}

#[test]
fn unknown_verb_shows_usage_and_stays_alive() {
    let mut runner = FakeRunner::new(Vec::<Step>::new());
    let mut model = SessionModel { out: Vec::new() };
    if !model.handle_line("frobnicate x", &mut runner) {
        panic!("a usage error keeps the REPL alive");
    }
    if runner.calls != 0 {
        panic!("a usage error runs nothing");
    }
    if model.out[0] != "unknown command: frobnicate" {
        panic!("the complaint names what was broken: {:?}", model.out[0]);
    }
    // The whole table of D1 follows, one entry per line, and it names every
    // verb and both global flags (the same reuse the CLI shows).
    let shown: Vec<&str> = model.out[1..].iter().map(|one| one.as_str()).collect();
    if shown[0] != "usage: phin [GLOBAL FLAGS] COMMAND [ARGUMENTS]" {
        panic!("the usage table starts where the CLI's does: {:?}", shown);
    }
    for verb in [
        "import",
        "analyze",
        "report",
        "set-category",
        "confirm-annotation",
        "list-pending",
        "shutdown",
    ] {
        if !model.out.iter().any(|one| one.contains(verb)) {
            panic!("the table names {verb}");
        }
    }
    // The either-conflict of `confirm-annotation` is the same rule inside the
    // REPL, and the REPL STILL lives on.
    if !model.handle_line("confirm-annotation ann --id=1 --reject", &mut runner) {
        panic!("a broken either keeps the REPL alive");
    }
    if !model
        .out
        .iter()
        .any(|one| one.starts_with("the parameters --id and --reject are alternatives"))
    {
        panic!("the either-conflict reaches the user: {:?}", model.out);
    }
    if runner.calls != 0 {
        panic!("neither usage error ran a command");
    }
}

#[test]
fn split_words_splits_on_whitespace_never_on_quotes() {
    // The documented limitation: no quoting, no escaping — a path with a
    // space is not writable in this REPL.
    let words = split_words("  import \t\"a b\"  /x  ");
    if words != owned(["import", "\"a", "b\"", "/x"].as_slice()) {
        panic!("the words split on whitespace, quotes verbatim: {words:?}");
    }
    if split_words("   ") != Vec::<String>::new() {
        panic!("whitespace-only means no words");
    }
}

// ----------------------------------------------------------------------------
// The lost-session rule: the model shows `lost:` and the NEXT command runs
// (the reopen itself is the `Daemon` runner in `main`, pinned by the process
// test's fresh `Client::open` paths).
// ----------------------------------------------------------------------------

#[test]
fn lost_outcome_restarts_transparently() {
    // First command: events and then the connection breaks (the daemon's idle
    // timeout of `architecture.md` ("Daemon transport and discovery") between
    // two lines); second command: the
    // session the runner re-opened answers normally. The screen shows the
    // events of BOTH sessions with only a `lost:` line between them, and the
    // REPL never died.
    let script = vec![
        Step::Lost(
            "the connection ended without answering the command".to_string(),
            [doc_example("core-event-progress")]
                .iter()
                .map(|one| one.to_string())
                .collect(),
        ),
        Step::Done(
            [doc_example("core-event-result-import")]
                .iter()
                .map(|one| one.to_string())
                .collect(),
        ),
    ];
    let mut runner = FakeRunner::new(script);
    let mut model = SessionModel { out: Vec::new() };
    if !model.handle_line("import /data/statement.pdf", &mut runner) {
        panic!("a lost session does not end the REPL");
    }
    if !model.handle_line("import /data/statement.pdf", &mut runner) {
        panic!("the command after a loss runs anyway");
    }
    if runner.calls != 2 {
        panic!("the lost session ran one command, the next one another");
    }
    if model.out
        != owned(
            [
                "progress import 12/30 bank_a.pdf",
                "lost: the connection ended without answering the command",
                "import: added=12; annotations=3; linked=2",
            ]
            .as_slice(),
        )
    {
        panic!(
            "the lost line sits between the old session and the new one: {:?}",
            model.out
        );
    }
}

// ============================================================================
// THE PROCESS TEST: the TUI binary against a real daemon, stdin piped from a
// script file. Keep it only while it runs in seconds; the scripted model tests
// above stay the gate.
// ============================================================================

/// The MODULE-PRIVATE scratch parent of this suite, below the package
/// directory; the PROCESS segment under it keeps two concurrent runs of this
/// suite apart (GitHub issue #11).
const SCRATCH_PARENT: &str = "test-scratch-tui-lifecycle";

/// The scratch root of THIS test process: `test-scratch-tui-lifecycle/p<pid>`.
fn scratch_root() -> PathBuf {
    return PathBuf::from(SCRATCH_PARENT).join(format!("p{}", std::process::id()));
}

/// How many times [`create_scratch_dir`] tries to build its directory, and how
/// many milliseconds it waits between two attempts (the machinery is this
/// suite's OWN copy, per the convention of every scratch-using module).
const SCRATCH_CREATE_ATTEMPTS: u64 = 5;

/// Milliseconds [`create_scratch_dir`] waits before it retries.
const SCRATCH_CREATE_SLEEP_MS: u64 = 20;

/// Sweep this module's scratch PARENT down to the `p<pid>` segments of
/// processes that are GONE (GitHub issue #11, cycle-2 review): crash residue
/// only, never a live process's segment (liveness re-read from `/proc`
/// immediately before the removal; no `/proc`, no sweep).
fn sweep_dead_scratch_segments() {
    match std::fs::metadata("/proc") {
        Err(_) => return,
        Ok(_) => {}
    }
    let siblings: Vec<PathBuf> = match std::fs::read_dir(PathBuf::from(SCRATCH_PARENT)) {
        Err(_) => return,
        Ok(entries) => {
            let mut paths = Vec::<PathBuf>::new();
            for entry in entries {
                match entry {
                    Err(_) => {}
                    Ok(one) => paths.push(one.path()),
                }
            }
            paths
        }
    };
    for path in siblings.into_iter() {
        let name = match path.file_name() {
            None => continue,
            Some(given) => given.to_string_lossy().to_string(),
        };
        let digits = match name.strip_prefix("p") {
            None => continue,
            Some(rest) => rest,
        };
        if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let pid = match digits.parse::<u32>() {
            Err(_) => continue,
            Ok(number) => number,
        };
        if pid == std::process::id() {
            continue;
        }
        match std::fs::metadata(format!("/proc/{pid}")) {
            Ok(_) => continue,
            Err(_) => {}
        }
        match std::fs::remove_dir_all(&path) {
            Err(_) => {}
            Ok(_) => {}
        }
    }
}

/// Create `dir` together with every missing segment above it, VERIFY the leaf
/// after every attempt, retry BOUNDED, FAIL LOUD if it never appears (the
/// flake fix of GitHub issue #11, this suite's own copy).
fn create_scratch_dir(dir: &std::path::Path) {
    sweep_dead_scratch_segments();
    let mut tries: u64 = 0;
    while tries < SCRATCH_CREATE_ATTEMPTS {
        match std::fs::create_dir_all(dir) {
            Err(_) => {}
            Ok(_) => {}
        }
        if dir.is_dir() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(SCRATCH_CREATE_SLEEP_MS));
        tries += 1;
    }
    panic!(
        "cannot create the scratch directory of a tui lifecycle test after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
        dir.display()
    );
}

/// A scratch data directory below this process's root, ABSOLUTE (the daemon
/// child and the import path are processes of their own).
fn scratch(name: &str) -> PathBuf {
    let dir = scratch_root().join(name);
    match std::fs::remove_dir_all(&dir) {
        Err(_reason) => {}
        Ok(_) => {}
    }
    create_scratch_dir(&dir);
    match std::fs::canonicalize(&dir) {
        Err(reason) => {
            panic!("cannot make the scratch data dir absolute: {reason}");
        }
        Ok(held) => {
            return held;
        }
    }
}

/// Remove a scratch data directory, then this process's segment and the parent
/// once the last test of this suite is done (best effort).
fn cleanup(dir: &PathBuf) {
    match std::fs::remove_dir_all(dir) {
        Err(_reason) => {}
        Ok(_) => {}
    }
    match std::fs::remove_dir(scratch_root()) {
        Err(_reason) => {}
        Ok(_) => {}
    }
    match std::fs::remove_dir(PathBuf::from(SCRATCH_PARENT)) {
        Err(_reason) => {}
        Ok(_) => {}
    }
}

/// A port NO listener holds, asked of the OS (the OS-assigned probe of the
/// T9 convention; bounded against the default-port clash).
fn free_port() -> i64 {
    let mut tries: i64 = 0;
    let mut last: i64 = 0;
    while tries < 20 {
        match std::net::TcpListener::bind(("127.0.0.1", 0)) {
            Err(reason) => {
                panic!("cannot learn a free port from the OS: {reason}");
            }
            Ok(listener) => match listener.local_addr() {
                Err(reason) => {
                    panic!("cannot read back the free port: {reason}");
                }
                Ok(address) => {
                    last = address.port() as i64;
                    if last != core::technical::transport_cfg::DEFAULT_PORT {
                        return last;
                    }
                }
            },
        }
        tries += 1;
    }
    eprintln!("note: the free-port probe kept naming {last}");
    return last;
}

/// The scratch data dir's config: an endpoint to itself bind and the SHORT
/// idle timeout (the daemon-backstop, not the documented 15 minutes).
fn write_data_config(dir: &PathBuf, port: i64) {
    let text = format!(
        "core.address = \"127.0.0.1:{at}\"\ncore.idle_timeout = 30\n",
        at = port.to_string()
    );
    match std::fs::write(&dir.join("phin.toml"), text.as_bytes()) {
        Err(reason) => {
            panic!("cannot write the scratch phin.toml: {reason}");
        }
        Ok(_) => {}
    }
}

/// The `testdata/` fixture directory, absolute, found by walking up (the
/// daemon child and the REPL both read it through their own process).
fn fixture_dir() -> PathBuf {
    let mut dir = match std::env::current_dir() {
        Err(reason) => {
            panic!("cannot read the current directory: {reason}");
        }
        Ok(held) => held,
    };
    loop {
        let candidate = dir.join("testdata");
        if candidate.is_dir() {
            match std::fs::canonicalize(&candidate) {
                Err(_reason) => {
                    return candidate;
                }
                Ok(held) => {
                    return held;
                }
            }
        }
        match dir.parent() {
            None => {
                panic!(
                    "the read-only testdata/ fixture directory was not findable from the tui package directory"
                );
            }
            Some(parent) => {
                dir = parent.to_path_buf();
            }
        }
    }
}

/// The `phin-tui` executable of this build.
fn tui_executable() -> String {
    return env!("CARGO_BIN_EXE_phin-tui").to_string();
}

/// The `phin-core` daemon executable: the `phin-core` sibling of the `phin-tui`
/// executable, the D2 default location both binaries of the workspace land in
/// (the pattern of the `cli` lifecycle suite; the variable is checked first and
/// honoured if a toolchain ever sets it).
fn core_executable() -> String {
    match option_env!("CARGO_BIN_EXE_phin-core") {
        Some(held) => {
            return held.to_string();
        }
        None => {}
    }
    let own = PathBuf::from(tui_executable());
    let sibling = match own.parent() {
        None => {
            panic!("the tui executable has no directory: {own:?}");
        }
        Some(dir) => dir.join("phin-core"),
    };
    if !sibling.is_file() {
        panic!(
            "no core daemon next to the phin-tui executable: {sibling:?} — `cargo test` AT THE WORKSPACE ROOT builds both"
        );
    }
    return sibling.to_string_lossy().to_string();
}

/// What one REPL process left behind: the exit code and the two streams.
struct Run {
    pub code: i32,
    pub out: String,
    pub err: String,
}

/// Run the TUI as a PROCESS: the REPL script file is its stdin, the streams
/// land in FILES of the test's scratch dir (the cli suite's reason: a spawned
/// daemon outlives the client, pipes must not be waited to EOF).
fn run_repl(dir: &PathBuf, script: &PathBuf) -> Run {
    let out_path = dir.join("tui-stdout.log");
    let err_path = dir.join("tui-stderr.log");
    let out_file = match std::fs::File::create(&out_path) {
        Err(reason) => {
            panic!("cannot open the stdout file of a tui run: {reason}");
        }
        Ok(held) => held,
    };
    let err_file = match std::fs::File::create(&err_path) {
        Err(reason) => {
            panic!("cannot open the stderr file of a tui run: {reason}");
        }
        Ok(held) => held,
    };
    let script_file = match std::fs::File::open(script) {
        Err(reason) => {
            panic!("cannot open the REPL script {script:?}: {reason}");
        }
        Ok(held) => held,
    };
    let mut child = match std::process::Command::new(tui_executable())
        .args(
            [
                format!("--data-dir={dir}", dir = dir.to_string_lossy()),
                format!("--core-executable={at}", at = core_executable()),
            ]
            .to_vec(),
        )
        .stdin(script_file)
        .stdout(std::process::Stdio::from(out_file))
        .stderr(std::process::Stdio::from(err_file))
        .spawn()
    {
        Err(reason) => {
            panic!("the tui executable could not be started: {reason}");
        }
        Ok(held) => held,
    };
    let status = match child.wait() {
        Err(reason) => {
            panic!("the tui process could not be waited for: {reason}");
        }
        Ok(held) => held,
    };
    let code = match status.code() {
        None => {
            panic!("the tui was killed by a signal ({status})");
        }
        Some(held) => held,
    };
    return Run {
        code: code,
        out: read_of(&out_path),
        err: read_of(&err_path),
    };
}

/// Read back one of the files a REPL run wrote to.
fn read_of(path: &PathBuf) -> String {
    match std::fs::read_to_string(path) {
        Err(reason) => {
            panic!("cannot read back the tui's own output at {path:?}: {reason}");
        }
        Ok(held) => {
            return held;
        }
    }
}

/// Write a REPL script file (the lines, fed to stdin exactly as typed).
fn script_file(dir: &PathBuf, name: &str, lines: &[String]) -> PathBuf {
    let path = dir.join(name);
    let text = format!("{}\n", lines.join("\n"));
    match std::fs::write(&path, text.as_bytes()) {
        Err(reason) => {
            panic!("cannot write the REPL script {path:?}: {reason}");
        }
        Ok(_) => {}
    }
    return path;
}

/// Whether `state/core.lock` is there.
fn lock_is_present(dir: &PathBuf) -> bool {
    return dir.join("state").join("core.lock").is_file();
}

#[test]
fn t5_process_repl_imports_and_ends_the_daemon() {
    // One REPL process: `import <testdata>` then `exit` (the local end, D9 —
    // the daemon survives the client), then a SECOND REPL run ending the daemon
    // through the `shutdown` VERB (and its `ended:` line), then the lock is
    // gone. The handshake is consumed INSIDE the client, so the screen never
    // shows a `hello` line.
    let dir = scratch("repl");
    let port = free_port();
    write_data_config(&dir, port);
    let fixtures = fixture_dir();
    let mut complaints = Vec::<String>::new();

    let script = script_file(
        &dir,
        "import-exit.txt",
        &[
            format!("import {}", fixtures.to_string_lossy()),
            String::from("exit"),
        ]
        .to_vec(),
    );
    let first = run_repl(&dir, &script);
    if first.code != 0 {
        complaints.push(format!(
            "the `exit` end of the REPL is clean, got {}: stderr [{}]",
            first.code, first.err
        ));
    }
    if !first.out.contains("added=14") {
        complaints.push(format!(
            "the three fixture statements add 14 transactions through the REPL: {}",
            first.out
        ));
    }
    if !first.out.lines().any(|line| line.starts_with("import:")) {
        complaints.push(format!(
            "the import result line is on the screen: {}",
            first.out
        ));
    }
    if first.out.contains("hello") {
        complaints.push(format!(
            "the handshake is the client's own, never the screen's: {}",
            first.out
        ));
    }
    if first.err.len() != 0 {
        complaints.push(format!(
            "a clean run writes its events on stdout, never stderr: [{}]",
            first.err
        ));
    }
    if !lock_is_present(&dir) {
        complaints.push(
            "`exit` ends the REPL without ending the daemon (D9): the lock is still there"
                .to_string(),
        );
    }

    // The `shutdown` VERB through the REPL: the `ended:` status line, exit 0,
    // and the lock goes with the daemon. EOF (no `exit` line) is the end too.
    let script2 = script_file(&dir, "shutdown.txt", &["shutdown".to_string()].to_vec());
    let second = run_repl(&dir, &script2);
    if second.code != 0 {
        complaints.push(format!(
            "the shutdown run ends cleanly, got {}: stderr [{}]",
            second.code, second.err
        ));
    }
    if !second.out.contains("ended: daemon shut down") {
        complaints.push(format!(
            "the ended status line follows the closed stream of the shutdown: {}",
            second.out
        ));
    }
    if lock_is_present(&dir) {
        complaints.push("the shutdown ended the daemon and its lock file".to_string());
    }

    cleanup(&dir);
    if complaints.len() != 0 {
        panic!("{}", complaints.join("\n"));
    }
}
