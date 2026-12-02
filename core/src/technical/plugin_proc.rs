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
//! Issue #3 (`stderr drained only after the child is reaped`: a plugin that
//! wrote more than the OS pipe buffer of stderr mid-run filled the pipe,
//! blocked on its next write, and was reported as `timed out`) is FIXED here:
//! stderr is pumped CONTINUOUSLY from [`start`] on (bounded buffer,
//! [`STDERR_CAP_BYTES`]), and the request pipe is written by a DEDICATED
//! writer thread ([`ProcessHandle::send`]) — the analysis request of plan
//! item 5.5 is a single JSON line LARGER than the pipe buffer, and a plugin
//! answering a large table plus diagnostics on stderr must stay a normal run.
//! Issue #4 (`every read gets its own timeout`: a plugin that dribbled out
//! one line per window never tripped the overall deadline) is FIXED here too:
//! [`start`] records a single DEADLINE from the configured `timeout_secs`, and
//! every [`ProcessHandle::read_line`] gets only the window LEFT on it
//! ([`ProcessHandle::remaining`]).
//!
//! The whole plugin conversation is bounded by one window, and neither pipe
//! can fill up while the other is busy.

use std::io::BufRead;
use std::io::Read;
use std::io::Write;
use std::process::Child;
use std::process::ChildStderr;
use std::process::ChildStdin;
use std::process::ChildStdout;
use std::process::ExitStatus;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::sync::mpsc::SyncSender;
use std::sync::mpsc::channel;
use std::sync::mpsc::sync_channel;
use std::thread::JoinHandle;
use std::time::Duration;
use std::time::Instant;

/// How long [`ProcessHandle::finish`] is willing to wait for the helper
/// threads of a child that is already dead — the stdout reader thread and
/// the stderr pump — before giving up on them (detaching them). A plugin
/// that hands its stdout/stderr to a GRANDCHILD keeps those pipes open, so
/// neither the reader nor the pump ever sees EOF; the grace window is what
/// keeps the reaping, and with it the whole run, bounded. It is a courtesy
/// window for a well-behaved plugin (EOF on a closed pipe is immediate), not
/// a timeout for the plugin itself, which is the ONE window [`start`] puts on
/// the child (for plugin importers the configured `timeout_secs` of
/// `plugin-protocol.md`, default 60 s).
pub const REAPER_GRACE_SECS: u64 = 2;

/// How much of the plugin's stderr the pump keeps, at most: the buffer always
/// holds the NEWEST [`STDERR_CAP_BYTES`] bytes, dropping from the FRONT when
/// the plugin says more, and [`StderrBuffer::text`] then names the loss
/// (`"\u{2026} {} bytes of stderr dropped", n`). The cap exists because the
/// child may say more over its lifetime than the run may hold: the pump never
/// blocks the child, so memory stays bounded while the plugin rambles. A
/// well-behaved plugin's diagnostics fit in 8 KiB with room to spare.
pub const STDERR_CAP_BYTES: usize = 8 * 1024;

/// The largest overall window [`start`] can put on a child without the
/// `Instant` arithmetic overflowing (and panicking): 3.6e9 s is ~114 years,
/// comfortably inside what a monotonic clock represents, and FAR past any
/// plugin timeout any host configures. A `timeout_secs` beyond it is clamped
/// to it, never turned into an arithmetic panic.
const MAX_WINDOW_SECS: u64 = 3_600_000_000;

/// A live plugin child process: started by [`start`] and spoken to with
/// [`ProcessHandle::send`] and [`ProcessHandle::read_line`]; one host owns
/// one handle for one run (planning decision 15: "ONE child process per
/// file-run"), and every exit path ends it — explicitly through
/// [`ProcessHandle::finish`], or through the handle's [`Drop`] as the
/// backstop for a run that was abandoned without one.
///
/// The fields are private on purpose: the OS child, the pumps, and the
/// threads are the bounded plumbing this module owns; a host cannot reach
/// past them into the child. The `reported` text is the host's book keeping
/// the handle has to carry across the request/response pairs (for the
/// importer it is the `kind` the plugin reported in its `probe` answer, which
/// the `extract` request must reuse; `plugin-protocol.md` fixes that "`kind`
/// on the extract request is taken from the `kind` the plugin reported in its
/// `probe` response").
pub struct ProcessHandle {
    /// The OS child; [`ProcessHandle::finish`] kills it (a no-op when it
    /// already exited) and waits it, so no plugin outlives the run and no
    /// zombie stays. `take`n by `finish`, which makes a second `finish` a
    /// no-op — the importer never calls it twice, and the handle's [`Drop`]
    /// still reaps a child `finish` never took.
    child: Option<Child>,
    /// The hand-OFF to the request writer thread ([`write_plugin_stdin`]),
    /// which owns the core→plugin stdin pipe from the start until the child
    /// is gone (`plugin-protocol.md`: "The core writes requests to the
    /// plugin's stdin"). `send` hands one line over; `None` once `finish`
    /// ended the run (a later `send` is [`RunError::Closed`]).
    stdin_tx: Option<SyncSender<String>>,
    /// The plugin's stderr as the bounded buffer of the pump thread
    /// ([`spawn_stderr_pump`]), read from the moment [`start`] spawned the
    /// child until the child — or, after a grandchild kept the pipe open,
    /// [`REAPER_GRACE_SECS`] — is done with it. [`ProcessHandle::stderr_text`]
    /// reads it live; `finish` reads it the last time.
    stderr_buffer: Arc<Mutex<StderrBuffer>>,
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
    /// `timeout_secs`); carried because the host's failure text names THAT
    /// number — the configured window — and never a measured remainder.
    timeout_secs: u64,
    /// The ONE deadline of this child, recorded by [`start`] from the
    /// configured `timeout_secs`: every [`ProcessHandle::read_line`] gets the
    /// window left on it, so the whole conversation is bounded by that one
    /// window instead of one window per read (issue #4).
    deadline: Instant,
    /// The plugin's stdout as complete lines over a channel, pushed by the
    /// detached reader thread ([`spawn_line_reader`]).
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
    /// The stderr pump thread, `take`n by `finish` to join — on the SAME
    /// bounded signal pattern as the stdout reader above — and the pump's
    /// completion channel.
    stderr_pump: Option<JoinHandle<()>>,
    stderr_done: Receiver<()>,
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
/// the plugin's own stderr text (empty when it said nothing, capped and
/// named-by-a-marker when it said more than [`STDERR_CAP_BYTES`]). The host
/// turns this into its own typed failure — the mapping NEVER lives here.
pub struct Summary {
    /// The plugin's stderr, trimmed, taken from the pump that ran from the
    /// child's first second on.
    pub stderr_text: String,
    /// The child's exit status, when the OS had one.
    pub status: Option<ExitStatus>,
}

/// Start a plugin process: `argv` as configured with stdin, stdout and
/// stderr piped by the core (`plugin-protocol.md`: "The core writes requests
/// to the plugin's stdin, reads responses from its stdout" — and "a plugin
/// process writes diagnostics to its stderr"), so the plugin's own
/// explanation can name the typed failure later. ALL THREE pipes are pumped
/// from this moment: stdout on the line-reader thread, stderr on the bounded
/// pump, stdin through the writer thread — which is what keeps any one pipe
/// from filling up while the others are busy (issue #3).
///
/// `name` is the configured identity the host uses to refer to this plugin
/// (kept on the handle for the host's reuse) and `timeout_secs` the ONE
/// overall window this child gets: [`start`] records it as the deadline
/// ([`ProcessHandle::read_line`] and [`ProcessHandle::remaining`] read the
/// window left on it), so the whole conversation — probe, extract, every
/// answer in between — is bounded by it rather than every read on its own
/// (issue #4). The number a host formats into its own failure text stays the
/// CONFIGURED one, never the remainder.
///
/// A spawn failure is the typed [`StartError`]; NOTHING is ever started
/// twice, and no half-wired child is ever handed back.
pub fn start(argv: &[String], name: &str, timeout_secs: u64) -> Result<ProcessHandle, StartError> {
    let program = match argv.first() {
        None => {
            return Err(StartError::EmptyArgv);
        }
        Some(program) => program,
    };
    let mut command = std::process::Command::new(program);
    for argument in argv.iter().skip(1) {
        command.arg(argument);
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Err(reason) => {
            return Err(StartError::Spawn(reason.to_string()));
        }
        Ok(child) => child,
    };
    let stdin = match child.stdin.take() {
        None => {
            return Err(StartError::Spawn(
                "the plugin child has no stdin pipe".to_string(),
            ));
        }
        Some(stdin) => stdin,
    };
    let stdout = match child.stdout.take() {
        None => {
            return Err(StartError::Spawn(
                "the plugin child has no stdout pipe".to_string(),
            ));
        }
        Some(stdout) => stdout,
    };
    let stderr = match child.stderr.take() {
        None => {
            return Err(StartError::Spawn(
                "the plugin child has no stderr pipe".to_string(),
            ));
        }
        Some(stderr) => stderr,
    };
    // The ONE window of the whole conversation, measured from the spawn. A
    // `timeout_secs` past `MAX_WINDOW_SECS` (an absurd window — the configured
    // default is 60 s) is CLAMPED, so the `Instant` arithmetic below cannot
    // overflow and panic: 3.6e9 s stays far inside what a monotonic clock in
    // nanoseconds represents (~9.2e9 s).
    let window = Duration::from_secs(std::cmp::min(timeout_secs, MAX_WINDOW_SECS));
    let deadline = Instant::now() + window;
    let (lines, reader, reader_done) = spawn_line_reader(stdout);
    let (stderr_buffer, stderr_pump, stderr_done) = spawn_stderr_pump(stderr);
    // The request pipe is written by a DEDICATED thread off a one-deep hand-
    // off ([`ProcessHandle::send`] hands the line over): a direct blocking
    // write of a larger request could wait on a child that is itself waiting
    // on the core (issue #3), see [`write_plugin_stdin`].
    let (stdin_tx, stdin_requests) = sync_channel::<String>(1);
    std::thread::spawn(move || {
        write_plugin_stdin(stdin, stdin_requests);
    });
    return Ok(ProcessHandle {
        child: Some(child),
        stdin_tx: Some(stdin_tx),
        stderr_buffer,
        reported: String::new(),
        name: name.to_string(),
        timeout_secs,
        deadline,
        lines,
        reader: Some(reader),
        reader_done,
        stderr_pump: Some(stderr_pump),
        stderr_done,
    });
}

impl ProcessHandle {
    /// Hand one request line to the plugin's request writer thread, which
    /// writes it to the child's stdin and flushes it (JSON-Lines: one object
    /// per line). The caller owns the framing; the line is written through
    /// exactly as given.
    ///
    /// This CANNOT deadlock the run (issue #3), and the mechanism is pinned
    /// deliberately: `stdin` is written from a dedicated writer thread
    /// ([`write_plugin_stdin`]) fed by a one-deep `sync_channel`, and `send`
    /// simply hands the line over. WHY that is needed: the analysis request
    /// of plan item 5.5 is a single JSON line LARGER than the OS pipe buffer,
    /// and a plugin busy writing its large table answer never reads that
    /// line to completion — a direct blocking `write_all` here would wait on
    /// the child while the core, still holding the request, would not yet be
    /// reading the child's stdout/stderr: the deadlock in both directions.
    /// With stdout ([`spawn_line_reader`]) and stderr ([`spawn_stderr_pump`])
    /// pumped continuously, the child can never block on its output pipes,
    /// so the writer's write eventually completes or the child itself ends —
    /// and `send` reports [`RunError::Io`] when the writer thread died or the
    /// pipe is otherwise gone. The hand-off itself is bounded by the window
    /// LEFT on the deadline: `try_send` is retried only until the deadline,
    /// so even a plugin that neither reads stdin nor exits cannot pin the
    /// caller past the conversation's total budget — the hand-off runs out
    /// of window and `send` reports `Io` instead. (`SyncSender::send_timeout`
    /// is not available on this toolchain, hence the bounded `try_send`
    /// retry loop against the existing deadline.)
    pub fn send(&mut self, line: &str) -> Result<(), RunError> {
        let handed = match self.stdin_tx.as_ref() {
            None => {
                return Err(RunError::Closed);
            }
            Some(sender) => {
                loop {
                    match sender.try_send(line.to_string()) {
                        Ok(()) => {
                            break Ok(());
                        }
                        Err(std::sync::mpsc::TrySendError::Full(_refused)) => {
                            // One-deep queue is busy: wait only inside the
                            // conversation's own window, never past it.
                            if Instant::now() >= self.deadline {
                                break Err(());
                            }
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Err(std::sync::mpsc::TrySendError::Disconnected(_refused)) => {
                            break Err(());
                        }
                    }
                }
            }
        };
        match handed {
            Ok(()) => {
                return Ok(());
            }
            Err(()) => {
                if Instant::now() >= self.deadline {
                    // The queue stayed full for the whole remaining window:
                    // the writer is still busy and the child is done for, so
                    // this conversation ends here. The sender stays put — the
                    // writer thread is alive.
                    return Err(RunError::Io(
                        "the plugin's request window expired before the request was taken"
                            .to_string(),
                    ));
                }
                // The writer thread is gone: an earlier write to this child
                // failed (the child died), so the request pipe has no reader
                // side to hand over to any more.
                self.stdin_tx = None;
                return Err(RunError::Io(
                    "the plugin's request pipe is gone (its writer ended)".to_string(),
                ));
            }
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
    /// ([`start`]'s `timeout_secs`). It is ENFORCED, as one deadline for the
    /// whole conversation; a host formats exactly this configured number into
    /// its timeout failure text, which is why the remainder ([`Self::remaining`]
    /// — what is left of it) never becomes the text.
    pub fn timeout_secs(&self) -> u64 {
        return self.timeout_secs;
    }

    /// How much of the [`start`] deadline is LEFT, in duration: zero once the
    /// deadline passed. That is the whole window a
    /// [`ProcessHandle::read_line`] may wait on — a zero remainder means the
    /// conversation is over and the read answers [`LineRead::TimedOut`] at
    /// once, without ever waiting on a zero-length window.
    pub fn remaining(&self) -> Duration {
        return self.deadline.saturating_duration_since(Instant::now());
    }

    /// What the stderr pump has collected of the child's stderr SO FAR,
    /// trimmed of nothing: available BEFORE [`ProcessHandle::finish`] so a
    /// host can log (or fail on) a LIVE plugin, not just a reaped one. When
    /// the plugin said more than [`STDERR_CAP_BYTES`] the marker line
    /// (`"\u{2026} {n} bytes of stderr dropped"`) names what the bounded
    /// buffer gave up.
    pub fn stderr_text(&self) -> String {
        return match self.stderr_buffer.lock() {
            Ok(held) => held.text(),
            Err(poisoned) => poisoned.into_inner().text(),
        };
    }

    /// Read exactly ONE plugin line, bounded by the window LEFT on the
    /// [`start`] deadline: the reader thread decouples the blocking pipe read
    /// from this call and `Receiver::recv_timeout` is the only wait here (the
    /// review focus "no infinite waits anywhere"). The window is NOT per call
    /// (issue #4): a plugin that answers one line per just-under-the-window
    /// is cut off by the overall deadline like any other.
    ///
    /// A deadline already passed means the read never waits at all: it answers
    /// [`LineRead::TimedOut`] straight away rather than blocking on a
    /// zero-length window.
    pub fn read_line(&mut self) -> LineRead {
        let window = self.remaining();
        if window.is_zero() {
            return LineRead::TimedOut;
        }
        match self.lines.recv_timeout(window) {
            Ok(Ok(line)) => {
                return LineRead::Text(line);
            }
            Ok(Err(reason)) => {
                return LineRead::Io(reason.to_string());
            }
            Err(RecvTimeoutError::Timeout) => {
                return LineRead::TimedOut;
            }
            Err(RecvTimeoutError::Disconnected) => {
                return LineRead::Closed;
            }
        }
    }

    /// End the run: kill the child (a no-op when it exited on its own), reap
    /// it, join the reader thread and take the stderr buffer — the joins
    /// BOUNDED by [`REAPER_GRACE_SECS`] — and stop feeding the request
    /// writer. The ONE exit path of every child.
    ///
    /// The stderr text comes from the PUMP that has been draining the child
    /// since [`start`], NOT from a post-reaping `read_to_string` any more
    /// (issue #3): a plugin that died with its error pipe mid-write still
    /// rode the explanation to the typed failure, and no unbounded read
    /// follows the reaping.
    ///
    /// EVERY wait here is bounded, deliberately: a plugin that hands its
    /// stdout (or stderr) to a grandchild keeps the pipe's write side open
    /// even after its own death, so the reader (or pump) thread would never
    /// see EOF and an unbounded `JoinHandle::join` would hang the run — and
    /// through it the whole work behind it — forever. Every helper thread
    /// therefore announces its own completion, and `finish` waits for those
    /// signals at most [`REAPER_GRACE_SECS`]: on an answer the join is
    /// immediate, on a missing one the thread is DETACHED (the `JoinHandle`
    /// simply dropped) and the still-locked pipe is left to the process'
    /// lifetime. A lost tail of the plugin's own output is a worse outcome
    /// than a stalled run, and the typed failure already names the plugin and
    /// its exit status.
    ///
    /// `&mut self` keeps the handle usable afterwards; a SECOND `finish` is
    /// a harmless no-op (the child was already taken), but a host ends each
    /// run exactly once — the importer host never calls this twice.
    pub fn finish(&mut self) -> Summary {
        // Stop feeding the child: dropping the hand-off sender ends the
        // writer thread once its queue drains, which closes the child's
        // stdin; a pending write fails with the child's death below.
        self.stdin_tx = None;
        let mut child = match self.child.take() {
            // The run was already ended (or never started): nothing left to
            // collect, an empty Summary. This is the idempotence backstop,
            // not a path any host takes.
            None => {
                return Summary {
                    stderr_text: String::new(),
                    status: None,
                };
            }
            Some(child) => child,
        };
        let _ = child.kill();
        let status = match child.wait() {
            Err(_) => None,
            Ok(status) => Some(status),
        };
        let reader_finished = match self
            .reader_done
            .recv_timeout(Duration::from_secs(REAPER_GRACE_SECS))
        {
            // No completion signal: the reader is still blocked in a read the
            // grandchild's open pipe never ends. Detach it.
            Err(RecvTimeoutError::Timeout) => false,
            // `Ok(())` = the reader ended; a DISCONNECTED channel means its
            // sender went out of scope with the thread (a panicking reader),
            // so joining it cannot block either.
            Ok(_) | Err(RecvTimeoutError::Disconnected) => true,
        };
        if reader_finished {
            match self.reader.take() {
                None => {}
                Some(reader) => match reader.join() {
                    Ok(_) => {}
                    Err(_) => {}
                },
            }
        }
        // Same bounded pattern for the stderr pump: after the reaping its
        // read returns (the dead child's write side closed), and the only
        // case that never ends is a grandchild holding stderr open — then
        // the pump is detached with the buffer already in hand.
        let pump_finished = match self
            .stderr_done
            .recv_timeout(Duration::from_secs(REAPER_GRACE_SECS))
        {
            Err(RecvTimeoutError::Timeout) => false,
            Ok(_) | Err(RecvTimeoutError::Disconnected) => true,
        };
        if pump_finished {
            match self.stderr_pump.take() {
                None => {}
                Some(pump) => match pump.join() {
                    Ok(_) => {}
                    Err(_) => {}
                },
            }
        }
        let stderr_text = match self.stderr_buffer.lock() {
            Ok(held) => held.text(),
            Err(poisoned) => poisoned.into_inner().text(),
        };
        return Summary {
            stderr_text: stderr_text.trim().to_string(),
            status,
        };
    }
}

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // The backstop for any path that ABANDONS a run without an explicit
        // `finish`: the child still dies — kill, then wait so the process is
        // reaped, never a zombie and never a plugin outliving its host. A
        // child `finish` already took stays taken. The request writer thread
        // ends with the dropped sender (its stdin write fails once the child
        // dies), the stdout reader and stderr pump with the child's pipes.
        match self.child.as_mut() {
            None => {}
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
fn spawn_line_reader(
    stdout: ChildStdout,
) -> (
    Receiver<Result<String, std::io::Error>>,
    JoinHandle<()>,
    Receiver<()>,
) {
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
            Ok(0) => {
                return;
            }
            Ok(_) => {
                let cut = match line.strip_suffix('\n') {
                    None => line.as_str(),
                    Some(cut) => cut,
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

/// What the plugin's stderr costs the run: it cannot be allowed to block the
/// child (issue #3), so the pump keeps the newest [`STDERR_CAP_BYTES`] bytes
/// and NAMES the loss when the plugin said more. `text` renders that marker
/// line ahead of whatever tail survived, so a host's typed failure says
/// exactly what the plugin said and what this buffer gave up.
struct StderrBuffer {
    /// The newest bytes read off the child's stderr, at most
    /// [`STDERR_CAP_BYTES`] of them.
    kept: Vec<u8>,
    /// How many bytes were dropped from the FRONT in total (0 while nothing
    /// overflowed).
    dropped: usize,
}

impl StderrBuffer {
    /// Append read bytes, dropping from the front as needed to stay within
    /// [`STDERR_CAP_BYTES`]. Never blocks, never fails.
    fn append(&mut self, bytes: &[u8]) {
        self.kept.extend_from_slice(bytes);
        let total = self.kept.len();
        if total > STDERR_CAP_BYTES {
            let excess = total - STDERR_CAP_BYTES;
            self.kept.drain(..excess);
            self.dropped += excess;
        }
    }

    /// The buffered stderr text, with the drop marker (`"\u{2026} {n} bytes
    /// of stderr dropped"`) in front when bytes were dropped. A cut inside a
    /// multi-byte character at the front is rendered with the replacement
    /// character, never a panic.
    fn text(&self) -> String {
        let kept = String::from_utf8_lossy(&self.kept).into_owned();
        if self.dropped == 0 {
            return kept;
        }
        return format!(
            "\u{2026} {} bytes of stderr dropped\n{}",
            self.dropped, kept
        );
    }
}

/// Pump one plugin stderr pipe into the bounded buffer until it ends: the
/// body of the [`spawn_stderr_pump`] thread. Reading in chunks and never
/// blocking the core, it keeps the child from ever blocking on its stderr —
/// that block is exactly issue #3 — and it never reads the pipe after the
/// run either, which the old post-reaping drain (deleted with this pump,
/// issue #3) did.
fn pump_stderr(mut stderr: ChildStderr, buffer: Arc<Mutex<StderrBuffer>>) {
    let mut chunk = [0u8; 4096];
    loop {
        let read = match stderr.read(&mut chunk) {
            Ok(0) => {
                return;
            }
            Ok(read) => read,
            Err(_reason) => {
                return;
            }
        };
        let mut held = match buffer.lock() {
            Ok(held) => held,
            Err(poisoned) => poisoned.into_inner(),
        };
        held.append(&chunk[..read]);
    }
}

/// The stderr pump of the child: one thread draining the pipe into the
/// bounded buffer from [`start`] on, plus the pump's COMPLETION channel —
/// the same bounded-join pattern [`spawn_line_reader`], so a grandchild
/// that keeps stderr open can never make `finish` wait on an unbounded
/// join.
fn spawn_stderr_pump(
    stderr: ChildStderr,
) -> (Arc<Mutex<StderrBuffer>>, JoinHandle<()>, Receiver<()>) {
    let buffer = Arc::new(Mutex::new(StderrBuffer {
        kept: Vec::new(),
        dropped: 0,
    }));
    let (done_sender, done) = channel::<()>();
    let shared = buffer.clone();
    let pump = std::thread::spawn(move || {
        pump_stderr(stderr, shared);
        // Every exit path of the pump signals completion, exactly like the
        // stdout reader's.
        let _signal = done_sender.send(());
    });
    return (buffer, pump, done);
}

/// Own the child's stdin pipe and write every handed-off request line
/// through, in order, until the run ends: the body of the dedicated writer
/// thread [`start`] spawns off the one-deep `sync_channel` [`ProcessHandle::send`]
/// hands over.
///
/// This thread is what makes `send` unable to deadlock the run (issue #3):
/// the core may hand over a request LARGER than the OS pipe buffer (the
/// analysis request of plan item 5.5 is exactly that, a single JSON line),
/// and the child may be busy writing its answer instead of reading. Because
/// stdout and stderr are pumped continuously, the child can never block on
/// its output pipes, so this write always EVENTUALLY completes (the child
/// reads the rest) or the child itself ends (the write fails, below). When a
/// write fails the thread ENDS — dropping the pipe, which closes the child's
/// stdin — and the next `send` reports the loss; when the hand-off channel
/// disconnects (`finish`, or the handle's `Drop`) the thread ends likewise.
fn write_plugin_stdin(mut stdin: ChildStdin, requests: Receiver<String>) {
    loop {
        let line = match requests.recv() {
            Err(_disconnected) => {
                return;
            }
            Ok(line) => line,
        };
        // Edition 2024: the pipe is written THROUGH a borrow (`Write for
        // &mut ChildStdin`), not by value.
        let sink: &mut ChildStdin = &mut stdin;
        let wrote = match sink.write_all(line.as_bytes()) {
            Err(reason) => Err(reason),
            Ok(_) => match sink.write_all(b"\n") {
                Err(reason) => Err(reason),
                Ok(_) => sink.flush(),
            },
        };
        match wrote {
            Ok(_) => {}
            Err(_reason) => {
                return;
            }
        }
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
            Err(StartError::EmptyArgv) => {}
            _ => {
                assert!(
                    false,
                    "an empty argv must be the typed EmptyArgv, never anything else"
                );
            }
        }
    }

    #[test]
    fn start_of_a_missing_program_is_a_typed_spawn_failure() {
        // Same program name the importer host's own spawn test uses: the OS
        // refuses, the refusal stays typed, and nothing panics.
        match start(
            &["definitely-not-a-plugin-xyz".to_string()],
            "missing-plugin",
            5,
        ) {
            Err(StartError::Spawn(reason)) => {
                assert!(reason.len() > 0, "the OS names the refusal: [{reason}]");
            }
            Err(other) => {
                assert!(
                    false,
                    "a missing program is the typed Spawn failure, got {other:?}"
                );
            }
            Ok(_) => {
                assert!(false, "a program that cannot exist must not start");
            }
        }
    }

    #[test]
    fn reading_a_closed_child_reports_closed() {
        // A plugin that exits at once without printing: the reader thread
        // sees EOF, the line channel disconnects, and the read answers
        // `Closed` — then the exit status rides the Summary.
        let mut handle = match start(
            &["python3".to_string(), "-c".to_string(), "pass".to_string()],
            "silent-exit",
            10,
        ) {
            Err(reason) => {
                assert!(false, "python3 -c pass must start, got {reason:?}");
                return;
            }
            Ok(handle) => handle,
        };
        let first = handle.read_line();
        assert!(
            first == LineRead::Closed,
            "a child that exits without printing is Closed, got {first:?}"
        );
        let summary = handle.finish();
        assert!(
            summary.stderr_text == "",
            "the silent child wrote nothing on stderr: [{text}]",
            text = summary.stderr_text
        );
        match summary.status {
            None => {
                assert!(false, "the child exited, so the OS has a status");
            }
            Some(status) => {
                assert!(status.success(), "python3 -c pass exits 0, got {status}");
            }
        }
        // The idempotence backstop: a second `finish` collects nothing more
        // (no host takes it; the handle must simply stay harmless).
        let again = handle.finish();
        assert!(
            again.status.is_none(),
            "a second finish must report no exit status"
        );
        assert!(
            again.stderr_text == "",
            "the drained stderr was already taken"
        );
    }

    #[test]
    fn an_expired_window_never_waits() {
        // Issue #4's boundary: with the window already spent there is no
        // per-read window to start — the read answers `TimedOut` at once and
        // `remaining` says zero, so no read can lengthen a dead conversation.
        let mut handle = match start(
            &[
                "python3".to_string(),
                "-c".to_string(),
                "import time; time.sleep(30)".to_string(),
            ],
            "zero-window",
            0,
        ) {
            Err(reason) => {
                assert!(false, "python3 must start, got {reason:?}");
                return;
            }
            Ok(handle) => handle,
        };
        assert!(
            handle.remaining().is_zero(),
            "a spent window shows no remainder"
        );
        let started = Instant::now();
        let first = handle.read_line();
        let elapsed = started.elapsed();
        assert!(
            first == LineRead::TimedOut,
            "an expired window means TimedOut, got {first:?}"
        );
        assert!(
            elapsed.as_millis() < 1000,
            "the read did not wait on a zero-length window, it took {milli} ms",
            milli = elapsed.as_millis().to_string()
        );
        // The child still dies: `finish` is the one exit path of every child.
        let summary = handle.finish();
        assert!(summary.status.is_some(), "the slept-at child is reaped");
    }

    #[test]
    fn stdin_write_of_a_large_request_does_not_deadlock() {
        // Issue #3 acceptance at the pipe level (pinned by the T8 brief): a
        // request line LARGER than the OS pipe buffer, sent to a plugin that
        // never reads its stdin, may not hang the run. The fake plugin reads
        // nothing and dies 2 s later; the core's `send` merely hands the line
        // to the writer thread, and the write failing THERE is what `send`
        // reports — while the core stays free to pump the other pipes.
        let argv = fake_plugin_argv("never-reads-stdin", &Vec::new());
        let mut handle = match start(&argv, "never-reads-stdin-plugin", 30) {
            Err(reason) => {
                assert!(false, "the fake plugin must start, got {reason:?}");
                return;
            }
            Ok(handle) => handle,
        };
        let big = "x".repeat(1024 * 1024);
        match handle.send(&big) {
            // Handed over (or already lost to a fast-exiting child): either
            // way the call returns, never blocked on the child's reading.
            Ok(_) => {}
            Err(RunError::Io(_)) => {}
            Err(RunError::Closed) => {
                assert!(false, "a live handle's request pipe is not Closed yet");
            }
        }
        // The child never consumes the request, so the blocked write fails
        // when the child dies and the writer thread ends with it. The core
        // must NOT be stuck: hand off further requests until one is refused,
        // bounded both in attempts and in wall time (the ONE-deep hand-off
        // fills up, then the next hand-off waits for the writer thread's
        // death and reports it).
        let started = Instant::now();
        let mut refused: Option<RunError> = None;
        let mut attempts = 0usize;
        while attempts < 64 && refused.is_none() {
            attempts += 1;
            match handle.send("small") {
                Ok(_) => {}
                Err(reason) => {
                    refused = Some(reason);
                }
            }
            assert!(
                started.elapsed().as_secs() < 20,
                "the hand-off never hung the core, it took {seconds} s",
                seconds = started.elapsed().as_secs_f64().to_string()
            );
        }
        match refused {
            None => {
                assert!(
                    false,
                    "{attempts} hand-offs to a child that never reads its stdin stayed accepted, so the loss of that writer is never reported"
                );
            }
            Some(RunError::Io(reason)) => {
                assert!(reason.len() > 0, "the loss is named: [{reason}]");
            }
            Some(RunError::Closed) => {
                assert!(
                    false,
                    "the host has not ended the run, so Closed is the wrong report"
                );
            }
        }
        // And the child is reaped, however far its unread request got.
        let summary = handle.finish();
        match summary.status {
            None => {
                assert!(
                    false,
                    "the fake plugin exits on its own, so the OS has a status"
                );
            }
            Some(status) => {
                assert!(
                    status.success(),
                    "the fake plugin exits 0 after 2 s, got {status}"
                );
            }
        }
    }

    /// The directory of the test fixtures (`core/tests/fixtures`), found the
    /// same way the importer host's fake-plugin tests find theirs.
    fn fake_plugin_dir() -> std::path::PathBuf {
        let start = std::env::current_dir().unwrap_or(std::path::PathBuf::new());
        let mut dir = start;
        loop {
            let candidate = dir.join("tests").join("fixtures");
            if candidate.is_dir() {
                return candidate;
            }
            match dir.parent() {
                None => {
                    panic!(
                        "plugin_proc tests cannot find tests/fixtures relative to the test's working directory"
                    );
                }
                Some(parent) => {
                    dir = parent.to_path_buf();
                }
            }
        }
    }

    /// The argv of the fake plugin fixture in one behavior mode: `python3
    /// core/tests/fixtures/fake_importer.py <mode> [extra…]`.
    fn fake_plugin_argv(mode: &str, extra: &Vec<String>) -> Vec<String> {
        let mut argv: Vec<String> = Vec::new();
        argv.push("python3".to_string());
        argv.push(
            fake_plugin_dir()
                .join("fake_importer.py")
                .to_string_lossy()
                .to_string(),
        );
        argv.push(mode.to_string());
        for one in extra {
            argv.push(one.to_string());
        }
        return argv;
    }
}
