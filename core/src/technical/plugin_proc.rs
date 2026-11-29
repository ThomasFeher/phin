//! The plugin-process plumbing of phin's plugin hosts: the one bounded
//! child-process pump that every plugin host shares.
//!
//! This module was extracted VERBATIM from [`crate::technical::importer_host`]
//! (planning decision 31, task T7) so that the import host and the analysis
//! host of plan item 5.5 run ONE implementation of the
//! `doc/architecture/plugin-protocol.md` process lifecycle ("started and
//! stopped on demand by the core", `architecture.md`) instead of two copies
//! of it. The extraction changed no behaviour: the kill→wait→bounded-join→
//! stderr-drain order of [`ProcessHandle::finish`], every wait bound, and
//! [`REAPER_GRACE_SECS`] are exactly what the importer host ran before.
//!
//! Two defects are KNOWN to live in this pump, and the NEXT task (T8) fixes
//! both, each commit naming its issue: *stderr is drained only after the
//! child is reaped* (issue #3 — a plugin that dies while its error pipe is
//! mid-write can lose exactly the explanation the failure wants to carry)
//! and *every read gets its own timeout* (issue #4 — a plugin that dribbles
//! out one line per window never trips the overall deadline the
//! `timeout_secs` window promises). Until then the behaviour stays what
//! Phase 4 shipped, tests pinned unchanged.
//!
//! Everything a host needs from a child process lives here:
//! [`start`] spawns it with the three plugin pipes wired
//! (`plugin-protocol.md`: "The core writes requests to the plugin's stdin,
//! reads responses from its stdout, one JSON object per line. ... a plugin
//! process writes diagnostics to its stderr"), [`ProcessHandle::send`]
//! writes one request line, [`ProcessHandle::read_line`] reads one answer
//! line under a deadline, and [`ProcessHandle::finish`] ends the run: kill,
//! reap, bounded join, stderr drain. Nothing else about a child is
//! visible — the framing, the JSON, and the mapping of a failure onto a
//! host's own error type stay in the host.

use std::io::BufRead;
use std::io::Read;
use std::io::Write;
use std::process::Child;
use std::process::ChildStderr;
use std::process::ChildStdin;
use std::process::ChildStdout;
use std::process::ExitStatus;
use std::process::Stdio;
use std::sync::mpsc::channel;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::Duration;

/// How long [`ProcessHandle::finish`] is willing to wait for the two helper
/// threads of a child that is already dead — the stdout reader thread and the
/// stderr drain — before giving up on them (detaching both). A plugin that
/// hands its stdout/stderr to a GRANDCHILD keeps those pipes open, so neither
/// the reader nor the drain ever sees EOF; the grace window is what keeps the
/// reaping, and with it the whole run, bounded. It is a courtesy window for a
/// well-behaved plugin (EOF on a closed pipe is immediate), not a timeout for
/// the plugin itself, which is the timeout window the host hands to
/// [`ProcessHandle::read_line`] (for plugin importers the configured
/// `timeout_secs` of `plugin-protocol.md`, default 60 s).
pub const REAPER_GRACE_SECS: u64 = 2;

/// A live plugin child process: started by [`start`] and spoken to with
/// [`ProcessHandle::send`] and [`ProcessHandle::read_line`]; one host owns
/// one handle for one run (planning decision 15: "ONE child process per
/// file-run"), and every exit path ends it — explicitly through
/// [`ProcessHandle::finish`], or through the handle's [`Drop`] as the
/// backstop for a run that was abandoned without one.
///
/// The fields are private on purpose: the OS child, the pipes, and the
/// reader thread are the bounded plumbing this module owns; a host cannot
/// reach past them into the child. The `reported` text is the host's book
/// keeping the handle has to carry across the request/response pairs (for
/// the importer it is the `kind` the plugin reported in its `probe` answer,
/// which the `extract` request must reuse; `plugin-protocol.md` fixes that
/// "`kind` on the extract request is taken from the `kind` the plugin
/// reported in its `probe` response").
pub struct ProcessHandle {
    /// The OS child; [`ProcessHandle::finish`] kills it (a no-op when it
    /// already exited) and waits it, so no plugin outlives the run and no
    /// zombie stays. `take`n by `finish`, which makes a second `finish` a
    /// no-op — the importer never calls it twice, and the handle's [`Drop`]
    /// still reaps a child `finish` never took.
    child: Option<Child>,
    /// The core→plugin request pipe, open from the start until the child is
    /// gone (`plugin-protocol.md`: "The core writes requests to the plugin's
    /// stdin").
    stdin: ChildStdin,
    /// The plugin's stdout as complete lines over a channel, pushed by the
    /// detached reader thread ([`spawn_line_reader`]); every read of it is
    /// bounded by the window handed to [`ProcessHandle::read_line`].
    lines: Receiver<Result<String, std::io::Error>>,
    /// The reader thread, `take`n by `finish` to join AFTER the child died
    /// (the closing write side ends its read then) — and ONLY when the
    /// completion channel below answers, because that join is otherwise
    /// unbounded.
    reader: Option<JoinHandle<()>>,
    /// The reader thread's completion signal: it sends one value on EVERY
    /// exit path ([`spawn_line_reader`]), and `finish` waits for it no longer
    /// than [`REAPER_GRACE_SECS`]. No answer means the plugin kept the write
    /// side open through a grandchild: the reader is then detached, never
    /// joined.
    reader_done: Receiver<()>,
    /// The plugin's stderr, drained AFTER the child is reaped so the plugin's
    /// own explanation can ride the typed failure — drained only once the
    /// write side is certainly closed, never while the child runs, and even
    /// then on a throw-away thread bounded by [`REAPER_GRACE_SECS`]
    /// ([`drain_stderr_bounded`]). KNOWN DEFECT (issue #3, fixed in the next
    /// task): the drain only ever starts after the reaping.
    stderr: Option<ChildStderr>,
    /// The host bookkeeping that outlives a single request: for the
    /// importer the `kind` to send on the NEXT request (see
    /// [`ProcessHandle::set_reported`] and [`ProcessHandle::take_reported`]);
    /// empty until the host says otherwise.
    reported: String,
    /// The configured name the host started this child under
    /// ([`start`]'s `name`); carried for the host's own failures, which
    /// always name the plugin.
    name: String,
    /// The configured overall timeout window in seconds ([`start`]'s
    /// `timeout_secs`); carried so the next task's overall-deadline fix
    /// (issue #4) finds it where the child does. Unused until then.
    timeout_secs: u64,
}

/// Why [`start`] could not produce a child at all.
#[derive(Debug, Eq, PartialEq)]
pub enum StartError {
    /// `argv` was empty: there is no `argv[0]` to execute.
    EmptyArgv,
    /// The OS refused the spawn; the string is the OS's own message.
    Spawn(String),
}

/// Why one [`ProcessHandle`] request or read of a live child failed.
#[derive(Debug, Eq, PartialEq)]
pub enum RunError {
    /// The pipe itself failed; the string is the OS's own message.
    Io(String),
    /// The handle's side of the pipe is already gone (the child was ended
    /// by an earlier call): the run is over, there is nothing to write to.
    Closed,
}

/// Where one bounded [`ProcessHandle::read_line`] came out.
#[derive(Debug, Eq, PartialEq)]
pub enum LineRead {
    /// One complete line (the trailing newline stripped).
    Text(String),
    /// The child closed its stdout (or exited): the channel's sender is gone
    /// — for a plugin, "closed its output" (`plugin-protocol.md`: a plugin
    /// that "crashes or leaves its stdout early").
    Closed,
    /// The window expired before a line landed.
    TimedOut,
    /// The pipe itself failed; the string is the OS's own message.
    Io(String),
}

/// What ending a child collected: the exit status when the OS had one, and
/// the plugin's own stderr text (empty when it said nothing). The host turns
/// this into its own typed failure — the mapping NEVER lives here.
pub struct Summary {
    /// The plugin's stderr, trimmed, drained after the reaping.
    pub stderr_text: String,
    /// The child's exit status, when the OS had one.
    pub status: Option<ExitStatus>,
}

/// Start a plugin process: `argv` as configured with stdin, stdout and
/// stderr piped by the core (`plugin-protocol.md`: "The core writes requests
/// to the plugin's stdin, reads responses from its stdout" — and "a plugin
/// process writes diagnostics to its stderr"), so the plugin's own
/// explanation can name the typed failure later.
///
/// `name` is the configured identity the host uses to refer to this plugin
/// (kept on the handle for the host's reuse) and `timeout_secs` the overall
/// window the host runs this child under (kept for the next task's
/// overall-deadline fix, issue #4). Neither is enforced here: every read is
/// bounded by the window the host hands to [`ProcessHandle::read_line`].
///
/// A spawn failure is the typed [`StartError`]; NOTHING is ever started
/// twice, and no half-wired child is ever handed back.
pub fn start(argv: &[String], name: &str, timeout_secs: u64) -> Result::<ProcessHandle, StartError> {
    let program = match argv.first() {
        None => { return Err(StartError::EmptyArgv); }
        Some(program) => { program }
    };
    let mut command = std::process::Command::new(program);
    for argument in argv.iter().skip(1) {
        command.arg(argument);
    }
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Err(reason) => { return Err(StartError::Spawn(reason.to_string())); }
        Ok(child) => { child }
    };
    let stdin = match child.stdin.take() {
        None => { return Err(StartError::Spawn("the plugin child has no stdin pipe".to_string())); }
        Some(stdin) => { stdin }
    };
    let stdout = match child.stdout.take() {
        None => { return Err(StartError::Spawn("the plugin child has no stdout pipe".to_string())); }
        Some(stdout) => { stdout }
    };
    let stderr = child.stderr.take();
    let (lines, reader, reader_done) = spawn_line_reader(stdout);
    return Ok(ProcessHandle {
        child: Some(child),
        stdin,
        lines,
        reader: Some(reader),
        reader_done,
        stderr,
        reported: String::new(),
        name: name.to_string(),
        timeout_secs,
    });
}

impl ProcessHandle {
    /// Write one request line to the plugin's stdin and flush it so the line
    /// lands NOW (JSON-Lines: one object per line). The caller owns the
    /// framing; this writes the line through exactly as given.
    pub fn send(&mut self, line: &str) -> Result::<(), RunError> {
        // Edition 2024: the pipe is written THROUGH a borrow (`Write for
        // &mut ChildStdin`), not by value.
        let sink: &mut ChildStdin = &mut self.stdin;
        let wrote = match sink.write_all(line.as_bytes()) {
            Err(reason) => { Err(reason) }
            Ok(_) => {
                match sink.write_all(b"\n") {
                    Err(reason) => { Err(reason) }
                    Ok(_) => { sink.flush() }
                }
            }
        };
        match wrote {
            Err(reason) => { return Err(RunError::Io(reason.to_string())); }
            Ok(_) => { return Ok(()); }
        }
    }

    /// The host bookkeeping for the NEXT request: for the importer host the
    /// `kind` this plugin reported in its `probe` answer — or the resolved
    /// dialect when it named none, never an empty string
    /// ([`ProcessHandle::take_reported`] reads it back).
    pub fn set_reported(&mut self, kind: &str) {
        self.reported = kind.to_string();
    }

    /// The `reported` text, taken out for the host's next request (empty
    /// when the host never set one).
    pub fn take_reported(&mut self) -> String {
        return std::mem::take(&mut self.reported);
    }

    /// The configured identity this child was started under ([`start`]'s
    /// `name`).
    pub fn name(&self) -> String {
        return self.name.clone();
    }

    /// The overall window in seconds the host started this child under
    /// ([`start`]'s `timeout_secs`); carried, not yet enforced — the next
    /// task's overall-deadline fix (issue #4) enforces it.
    pub fn timeout_secs(&self) -> u64 {
        return self.timeout_secs;
    }

    /// Read exactly ONE plugin line, bounded by `timeout_secs` seconds: the
    /// reader thread decouples the blocking pipe read from this call and
    /// `Receiver::recv_timeout` is the only wait here (the review focus "no
    /// infinite waits anywhere").
    ///
    /// KNOWN DEFECT (issue #4, fixed in the next task): the window starts
    /// per call, so a plugin that answers — slowly — forever is never cut
    /// off by the overall deadline.
    pub fn read_line(&mut self, timeout_secs: u64) -> LineRead {
        match self.lines.recv_timeout(Duration::from_secs(timeout_secs)) {
            Ok(Ok(line)) => { return LineRead::Text(line); }
            Ok(Err(reason)) => { return LineRead::Io(reason.to_string()); }
            Err(RecvTimeoutError::Timeout) => { return LineRead::TimedOut; }
            Err(RecvTimeoutError::Disconnected) => { return LineRead::Closed; }
        }
    }

    /// End the run: kill the child (a no-op when it exited on its own), reap
    /// it, join the reader thread — bounded by [`REAPER_GRACE_SECS`] — and
    /// drain stderr on a bounded drain thread: the ONE exit path of every
    /// child, and the only place stderr is read, which is why it cannot
    /// deadlock on a running child.
    ///
    /// EVERY wait here is bounded, deliberately: a plugin that hands its
    /// stdout (or stderr) to a grandchild keeps the pipe's write side open
    /// even after its own death, so the reader thread would never see EOF
    /// and an unbounded `JoinHandle::join` would hang the run — and through
    /// it the whole work behind it — forever. The reader therefore announces
    /// its own completion ([`spawn_line_reader`]) and `finish` waits for
    /// that signal at most [`REAPER_GRACE_SECS`]: on an answer the join is
    /// immediate, on a missing one the thread is DETACHED (the `JoinHandle`
    /// simply dropped) and the still-locked pipe is left to the process'
    /// lifetime. Same for stderr ([`drain_stderr_bounded`]). A lost tail of
    /// the plugin's own output is a worse outcome than a stalled run, and
    /// the typed failure already names the plugin and its exit status.
    ///
    /// `&mut self` keeps the handle usable afterwards; a SECOND `finish` is
    /// a harmless no-op (the child was already taken), but a host ends each
    /// run exactly once — the importer host never calls this twice.
    pub fn finish(&mut self) -> Summary {
        let mut child = match self.child.take() {
            // The run was already ended (or never started): nothing left to
            // collect, an empty Summary. This is the idempotence backstop,
            // not a path any host takes.
            None => { return Summary { stderr_text: String::new(), status: None }; }
            Some(child) => { child }
        };
        let _ = child.kill();
        let status = match child.wait() {
            Err(_) => { None }
            Ok(status) => { Some(status) }
        };
        let reader_finished = match self.reader_done.recv_timeout(Duration::from_secs(REAPER_GRACE_SECS)) {
            // No completion signal: the reader is still blocked in a read the
            // grandchild's open pipe never ends. Detach it.
            Err(RecvTimeoutError::Timeout) => { false }
            // `Ok(())` = the reader ended; a DISCONNECTED channel means its
            // sender went out of scope with the thread (a panicking reader),
            // so joining it cannot block either.
            Ok(_) | Err(RecvTimeoutError::Disconnected) => { true }
        };
        if reader_finished {
            match self.reader.take() {
                None => { }
                Some(reader) => {
                    match reader.join() {
                        Ok(_) => { }
                        Err(_) => { }
                    }
                }
            }
        }
        let stderr_text = match self.stderr.take() {
            None => { String::new() }
            Some(pipe) => { drain_stderr_bounded(pipe) }
        };
        return Summary { stderr_text: stderr_text.trim().to_string(), status };
    }
}

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // The backstop for any path that ABANDONS a run without an explicit
        // `finish`: the child still dies — kill, then wait so the process is
        // reaped, never a zombie and never a plugin outliving its host. A
        // child `finish` already took stays taken.
        match self.child.as_mut() {
            None => { }
            Some(child) => {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

/// Turn the blocking stdout pipe into a channel of complete lines: the
/// bounded-read mechanism of the review focus — the core NEVER blocks on the
/// pipe, it asks this channel with a deadline. The thread ends with the
/// child: the closed write side makes the read return 0 and the thread
/// finish, which turns the core's next read into [`LineRead::Closed`].
///
/// The third value it hands back is the reader's COMPLETION channel: the
/// thread sends one value on every exit path, which is what lets
/// [`ProcessHandle::finish`] bound even the join of a child whose stdout a
/// grandchild keeps open (otherwise the join below would be the last
/// unbounded wait of the run).
fn spawn_line_reader(stdout: ChildStdout) -> (Receiver<Result<String, std::io::Error>>, JoinHandle<()>, Receiver<()>) {
    let (sender, receiver) = channel::<Result<String, std::io::Error>>();
    let (done_sender, done) = channel::<()>();
    let reader = std::thread::spawn(move || {
        read_plugin_lines(stdout, sender);
        // Reaching this line means the read ended for any reason (EOF, a pipe
        // error, or the core stopping listening), so `finish` may join without
        // waiting further.
        let _signal = done_sender.send(());
    });
    return (receiver, reader, done);
}

/// Pump one plugin stdout pipe into the line channel until it ends: the body
/// of the [`spawn_line_reader`] thread, split out so that the thread's every
/// exit path — including a returning pump — passes the completion signal.
fn read_plugin_lines(stdout: ChildStdout, sender: Sender<Result<String, std::io::Error>>) {
    // Edition 2024: `Read for &mut ChildStdout` — the BufReader reads the
    // stdout handle through a mutable borrow, the handle itself owned
    // inside this thread.
    let mut handle = stdout;
    let mut pipe = std::io::BufReader::new(&mut handle);
    let mut line = String::new();
    loop {
        line.clear();
        match pipe.read_line(&mut line) {
            Ok(0) => { return; }
            Ok(_) => {
                let cut = match line.strip_suffix('\n') {
                    None => { line.as_str() }
                    Some(cut) => { cut }
                };
                if sender.send(Ok(cut.to_string())).is_err() {
                    // The core stopped listening; end the run's plugin.
                    return;
                }
            }
            Err(reason) => {
                let _ = sender.send(Err(reason));
                return;
            }
        }
    }
}

/// Collect the plugin's stderr, bounded like everything else around a child:
/// the blocking `read_to_string` runs on a THROW-AWAY thread whose result
/// this waits for at most [`REAPER_GRACE_SECS`]. A plugin that handed its
/// stderr to a grandchild keeps that pipe open past its own exit, and
/// reading it here directly would be an unbounded wait of the run. On expiry
/// the drain is detached and the plugin simply says nothing on the typed
/// failure — which still names the plugin and its exit status.
fn drain_stderr_bounded(stderr: ChildStderr) -> String {
    let (sender, receiver) = channel::<String>();
    let drainer = std::thread::spawn(move || {
        let mut held = stderr;
        let mut text = String::new();
        match held.read_to_string(&mut text) {
            Ok(_) => { }
            Err(_) => { }
        }
        let _result = sender.send(text);
    });
    match receiver.recv_timeout(Duration::from_secs(REAPER_GRACE_SECS)) {
        Ok(text) => {
            // The drain is over, so collecting its thread costs nothing.
            match drainer.join() {
                Ok(_) => { }
                Err(_) => { }
            }
            return text;
        }
        // Timeout: drop the `JoinHandle`, which detaches the still-blocked
        // drain. Disconnected: the drain thread went away without answering.
        Err(_) => { return String::new(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_with_an_empty_argv_is_typed() {
        // The `argv[0]` that is not there cannot be guessed around: typed,
        // never a panic, never a half-spawned child.
        match start(&Vec::<String>::new(), "empty-argv", 5) {
            Err(StartError::EmptyArgv) => { }
            _ => { assert!(false, "an empty argv must be the typed EmptyArgv, never anything else"); }
        }
    }

    #[test]
    fn start_of_a_missing_program_is_a_typed_spawn_failure() {
        // Same program name the importer host's own spawn test uses: the OS
        // refuses, the refusal stays typed, and nothing panics.
        match start(&["definitely-not-a-plugin-xyz".to_string()], "missing-plugin", 5) {
            Err(StartError::Spawn(reason)) => { assert!(reason.len() > 0, "the OS names the refusal: [{reason}]"); }
            Err(other) => { assert!(false, "a missing program is the typed Spawn failure, got {other:?}"); }
            Ok(_) => { assert!(false, "a program that cannot exist must not start"); }
        }
    }

    #[test]
    fn reading_a_closed_child_reports_closed() {
        // A plugin that exits at once without printing: the reader thread
        // sees EOF, the line channel disconnects, and the read answers
        // `Closed` — then the exit status rides the Summary.
        let mut handle = match start(&["python3".to_string(), "-c".to_string(), "pass".to_string()], "silent-exit", 10) {
            Err(reason) => { assert!(false, "python3 -c pass must start, got {reason:?}"); return; }
            Ok(handle) => { handle }
        };
        let first = handle.read_line(10);
        assert!(first == LineRead::Closed, "a child that exits without printing is Closed, got {first:?}");
        let summary = handle.finish();
        assert!(summary.stderr_text == "", "the silent child wrote nothing on stderr: [{text}]", text = summary.stderr_text);
        match summary.status {
            None => { assert!(false, "the child exited, so the OS has a status"); }
            Some(status) => { assert!(status.success(), "python3 -c pass exits 0, got {status}"); }
        }
        // The idempotence backstop: a second `finish` collects nothing more
        // (no host takes it; the handle must simply stay harmless).
        let again = handle.finish();
        assert!(again.status.is_none(), "a second finish must report no exit status");
        assert!(again.stderr_text == "", "the drained stderr was already taken");
    }
}
